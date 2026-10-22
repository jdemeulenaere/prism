//! Drop, clone and equality glue (D9 and D10 of `runtime-strings-and-drops`, D12 to D14 of
//! `heap-boxes`).
//!
//! What dropping or cloning a value does depends only on its type. A type that owns no storage
//! (no `String`, `Heap<T>` or function value in it, through any field, payload or nullable) has
//! no glue: its drop runs no code and its clone is a bitwise copy. A `String` is dropped and
//! cloned by the runtime (`prism_rt_string_drop`, `prism_rt_string_clone`). Every box, and every
//! other struct, enum and nullable that owns storage, gets generated glue functions:
//!
//! - `<unit module>#drop(<type>)`, taking the value's address, which drops a struct's owning
//!   fields in declaration order, an enum's owning payloads of its current variant in order, or
//!   a nullable's payload when it is present; a box's drop glue drops its contents and then frees
//!   their allocation;
//! - `<unit module>#clone(<type>)`, taking the destination's and the source's addresses, which
//!   copies the value bitwise and then replaces each owning part, in the same order, by a clone
//!   of the source's; a box's clone glue allocates a new box and clones the contents into it.
//!
//! A function value's drop glue calls the drop entry of its descriptor with the value's
//! environment when the entry is not null, and does nothing otherwise (D9 of `closures`); every
//! function type's has the same code. Function types are neither `Copy` nor `Clone`, so they
//! have no clone glue.
//!
//! Comparing the contents of two boxes of a struct, an enum or a nullable of one, or a struct,
//! enum or nullable part beyond the inline budget of a comparison, calls the equality glue of
//! its type, `<unit module>#equals(<type>)`, which takes the two values' addresses and returns a
//! `Bool` ([`crate::equality`]).
//!
//! Every list type has glue too (D15 of `collections`): its drop glue drops each element in
//! index order with the element's glue, when the element owns storage, then frees the buffer;
//! its clone glue allocates a buffer of exactly the source's size and copies the elements
//! bitwise, or clones each owning element in order; its equality glue compares sizes and then
//! elements in order, stopping at the first difference; and its index-of glue,
//! `<unit module>#indexOf(<type>)`, taking the list's and an element's addresses, gives the
//! first index whose element equals the given one, or -1, for `contains` and `indexOf`.
//! Elements compare as `==` of their type does, through [`crate::equality`].
//!
//! Each part is handled by calling its own glue, so glue is a set of small functions, one per
//! type, recursive for a type that reaches itself through boxes. Each code unit generates the
//! glue of the types its bodies drop, clone and compare through boxes or beyond the inline
//! budget, and of the parts those reach, as functions local to the unit and called directly, never through the function table:
//! a unit's code depends only on its own MIR, and instances of generic types get glue where they
//! are used. Glue is queued when first asked for and lowered after the unit's bodies. It runs
//! user code only through hooks (D9 of `drop-and-clone-hooks`): the drop glue of a struct or
//! enum with a drop hook calls the hook first, with the value's address, then drops the parts;
//! the clone glue of one with a clone hook calls it with the destination's and the source's
//! addresses instead of cloning field by field. Hooks are called through the slots of their
//! symbols, as Prism functions are, so a hook's body is never part of the glue that calls it. A
//! type that owns no storage but reaches a hook through its fields, payloads or nullables has glue
//! too ([`needs_glue`]). Glue checks the stack on entry, as bodies do, raising "stack overflow" without a
//! location when a structure is deeper than the stack allows.

use crate::equality::Compared;
use crate::equality::Comparison;
use crate::error::BackendError;
use crate::layout::{FunctionField, Layout, ListField, Member, Shape};
use crate::representation::{representation, Representation};
use crate::symbols::environment_drop_symbol;
use crate::unit::{data_global, LoweredFunction, UnitContext};
use cranelift_codegen::ir::{
    self, condcodes::IntCC, types, AbiParam, Block, Function, InstBuilder, MemFlagsData, TrapCode,
    UserFuncName, Value,
};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch};
use cranelift_module::{FuncId, Linkage, Module};
use prism_mir::BodyId;
use prism_runtime::PanicKind;
use prism_typed_tree::{IntrinsicStruct, Type, TypeTable};
use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;

/// How deep [`owns_storage`] looks into nested structs and enums; only a broken type table, with
/// a type containing itself by value, reaches it.
const MAXIMUM_DEPTH: usize = 256;

/// Whether a value of `ty` owns storage that a drop must free: a `String`, a `Heap<T>` or a
/// function value, or a struct, enum or nullable holding one through its fields or payloads. A
/// reference owns nothing.
pub fn owns_storage(ty: &Type, types: &TypeTable) -> bool {
    owns_storage_at(ty, types, 0)
}

fn owns_storage_at(ty: &Type, types: &TypeTable, depth: usize) -> bool {
    if depth > MAXIMUM_DEPTH {
        return false;
    }
    match ty {
        // A list owns its buffer, or may come to: an empty list grows (D13 of `collections`).
        // A share owns one count of its allocation (D5 of `shared-references`).
        Type::String | Type::Heap(_) | Type::Rc(_) | Type::List(_) => true,
        // An attached function value is a handle, owning nothing (D12 of `shareable-handlers`).
        Type::Fn { attached, .. } => !attached,
        Type::Nullable(inner) => owns_storage_at(inner, types, depth + 1),
        // A state object retires its state (D1 of `owned-state`).
        Type::Struct { id, .. } if id.intrinsic().is_some_and(IntrinsicStruct::is_state_handle) => {
            true
        }
        Type::Struct { id, arguments } => types
            .instantiated_fields(id, arguments)
            .unwrap_or_default()
            .iter()
            .any(|(_, _, field)| owns_storage_at(field, types, depth + 1)),
        Type::Enum { id, arguments } => types
            .instantiated_variants(id, arguments)
            .unwrap_or_default()
            .iter()
            .flat_map(|(_, payloads)| payloads)
            .any(|payload| owns_storage_at(payload, types, depth + 1)),
        Type::Int
        | Type::Float
        | Type::Bool
        | Type::Char
        | Type::Unit
        | Type::Nothing
        | Type::Reference { .. }
        | Type::Parameter(_)
        | Type::Opaque(_)
        | Type::Error => false,
    }
}

/// Whether values of `ty` need glue of `kind`: drop glue when they own storage or reach a drop
/// hook, clone glue when they own storage or reach a clone hook (D9 of `drop-and-clone-hooks`),
/// and any other glue when they own storage. A type that needs no drop glue drops by running no
/// code, and one that needs no clone glue clones by a bitwise copy.
pub fn needs_glue(kind: GlueKind, ty: &Type, types: &TypeTable) -> bool {
    owns_storage(ty, types)
        || match kind {
            GlueKind::Drop => types.reaches_drop_hook(ty),
            GlueKind::Clone => types.reaches_clone_hook(ty),
            GlueKind::Equals | GlueKind::IndexOf | GlueKind::Identity => false,
        }
}

/// What glue does: drop a value, clone one, or compare two.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlueKind {
    Drop,
    Clone,
    Equals,
    /// The search of a list for an element (D15 of `collections`).
    IndexOf,
    /// The comparison of two kept identities of a borrowed argument, its address and version,
    /// word by word (D7 of `strong-skipping`): never the referents.
    Identity,
}

impl GlueKind {
    fn name(self) -> &'static str {
        match self {
            GlueKind::Drop => "drop",
            GlueKind::Clone => "clone",
            GlueKind::Equals => "equals",
            GlueKind::IndexOf => "indexOf",
            GlueKind::Identity => "identity",
        }
    }

    /// The runtime function that is the glue of a `String`, which has no index-of glue.
    fn string_function(self) -> Option<&'static str> {
        match self {
            GlueKind::Drop => Some("prism_rt_string_drop"),
            GlueKind::Clone => Some("prism_rt_string_clone"),
            GlueKind::Equals => Some("prism_rt_string_equals"),
            GlueKind::IndexOf | GlueKind::Identity => None,
        }
    }
}

/// The function that drops or clones a value of some type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Glue {
    /// A runtime function: the glue of a `String`.
    Runtime(&'static str),
    /// A glue function of the unit.
    Generated(FuncId),
}

/// The glue functions of one code unit, each declared once, and those still to lower.
#[derive(Default)]
pub struct GlueTable {
    declared: HashMap<(GlueKind, Type), FuncId>,
    queued: Vec<(GlueKind, Type, String, FuncId)>,
    /// The drop function of each closure's allocated environment (D8 of `escaping-closures`).
    environment_drops: HashMap<BodyId, FuncId>,
    queued_environment_drops: Vec<(BodyId, String, FuncId)>,
    /// The call-handler glue of each plain function type the unit lends attached values as,
    /// still to lower (D3 of `shareable-handlers`).
    queued_call_handlers: Vec<(Type, String, FuncId)>,
    /// The environment equality and duplicate functions of keepable closures (D9 of
    /// `compose-transform`), by closure and kind.
    environment_functions: HashMap<(BodyId, EnvironmentFunction), FuncId>,
    queued_environment_functions: Vec<(BodyId, EnvironmentFunction, String, FuncId)>,
}

impl GlueTable {
    /// Queues the call-handler glue `symbol`, declared as `id`, of the plain function type
    /// `ty`.
    pub fn queue_call_handler(&mut self, ty: Type, symbol: String, id: FuncId) {
        self.queued_call_handlers.push((ty, symbol, id));
    }
}

/// A function of a keepable closure's environment (D9 of `compose-transform`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EnvironmentFunction {
    /// `<closure>#equals-environment(environment word, environment word) -> Bool`.
    Equals,
    /// `<closure>#duplicate-environment(environment word) -> environment word`.
    Duplicate,
    /// `<closure>#identified-environment(environment) -> Bool`: none of a comparable
    /// closure's version captures is `0` (D7 of `comparable-borrowing-lambdas`).
    Identified,
    /// `<closure>#equals-kept-environment(kept environment, environment) -> Bool`: a kept
    /// lambda's environment holds the same captures as an environment of its closure.
    EqualsKept,
    /// `<closure>#keep-environment(kept environment, environment)`: fills a kept lambda's
    /// environment and copies from an environment of its closure.
    Keep,
}

/// The symbol of the glue of `kind` for `ty` in the unit named `module` (a file's module or an
/// instance's symbol): `<module>#drop(<type>)`,
/// `<module>#clone(<type>)` or `<module>#equals(<type>)`, the type written with every struct and enum qualified by its
/// module, so that two types never share a name.
pub fn glue_symbol(module: &str, kind: GlueKind, ty: &Type) -> String {
    format!("{}#{}({})", module, kind.name(), qualified_name(ty))
}

/// `ty` as written, with every struct and enum qualified by its module.
pub(crate) fn qualified_name(ty: &Type) -> String {
    match ty {
        Type::Struct { id, arguments } | Type::Enum { id, arguments } => {
            let mut name = format!("{}::{}", id.module, id.name);
            if !arguments.is_empty() {
                let arguments: Vec<String> = arguments.iter().map(qualified_name).collect();
                write!(name, "<{}>", arguments.join(", ")).unwrap();
            }
            name
        }
        Type::Nullable(inner) => match inner.as_ref() {
            Type::Reference { .. } | Type::Fn { .. } => format!("({})?", qualified_name(inner)),
            inner => format!("{}?", qualified_name(inner)),
        },
        Type::Reference { mutable, inner } => format!(
            "&{}{}",
            if *mutable { "mut " } else { "" },
            qualified_name(inner)
        ),
        Type::Heap(inner) => format!("Heap<{}>", qualified_name(inner)),
        Type::Rc(inner) => format!("Rc<{}>", qualified_name(inner)),
        Type::List(inner) => format!("List<{}>", qualified_name(inner)),
        // A receiver is written as in source (`main::Scope.() -> Unit`), so the glue of a type
        // with a receiver and of its plain form, distinct types, never share a name.
        Type::Fn {
            is_compose,
            receiver,
            attached,
            params,
            kinds,
            ret,
        } => {
            let mut receiver_name = String::new();
            let mut skipped = 0;
            if *receiver {
                if let Some(Type::Reference { mutable, inner }) = params.first() {
                    let prefix = if *mutable { "mut " } else { "" };
                    receiver_name = format!("{}{}.", prefix, qualified_name(inner));
                    skipped = 1;
                }
            }
            let params: Vec<String> = params
                .iter()
                .zip(kinds)
                .skip(skipped)
                .map(|(param, kind)| {
                    // A parameter's `attached` is its type's own.
                    if kind.is_attached() && param.is_attached_value() {
                        qualified_name(param)
                    } else {
                        format!("{}{}", kind, qualified_name(param))
                    }
                })
                .collect();
            format!(
                "{}{}{}({}) -> {}",
                if *attached { "attached " } else { "" },
                if *is_compose { "compose " } else { "" },
                receiver_name,
                params.join(", "),
                qualified_name(ret)
            )
        }
        other => other.to_string(),
    }
}

impl<M: Module> UnitContext<'_, M> {
    /// The glue of `kind` for `ty`, or `None` when `ty` needs none ([`needs_glue`]), so that its
    /// drop does nothing and its clone is a copy. A generated function is declared, and queued for
    /// lowering, the first time it is asked for.
    pub fn glue(&mut self, kind: GlueKind, ty: &Type) -> Result<Option<Glue>, BackendError> {
        if !needs_glue(kind, ty, &self.file.types) {
            return Ok(None);
        }
        if *ty == Type::String {
            if let Some(function) = kind.string_function() {
                return Ok(Some(Glue::Runtime(function)));
            }
        }
        Ok(Some(Glue::Generated(self.generated_glue(kind, ty)?)))
    }

    /// The index-of glue of the list type `ty`, declared and queued the first time it is asked
    /// for (D15 of `collections`).
    pub fn index_of_glue(&mut self, ty: &Type) -> Result<FuncId, BackendError> {
        self.generated_glue(GlueKind::IndexOf, ty)
    }

    /// The equality glue of `ty`, a struct, an enum or a nullable in memory, declared and queued
    /// the first time it is asked for (D13 of `heap-boxes`).
    pub fn equality_glue(&mut self, ty: &Type) -> Result<FuncId, BackendError> {
        self.generated_glue(GlueKind::Equals, ty)
    }

    /// The glue comparing two kept identities of reference type `ty`,
    /// `<unit module>#identity(<type>)`: equal when both their addresses and their versions are
    /// (D7 of `strong-skipping`).
    pub fn identity_glue(&mut self, ty: &Type) -> Result<FuncId, BackendError> {
        self.generated_glue(GlueKind::Identity, ty)
    }

    /// The generated glue function of `kind` for `ty`, declared and queued once.
    fn generated_glue(&mut self, kind: GlueKind, ty: &Type) -> Result<FuncId, BackendError> {
        let key = (kind, ty.clone());
        if let Some(id) = self.glue.declared.get(&key) {
            return Ok(*id);
        }
        let symbol = glue_symbol(&self.name, kind, ty);
        let signature = self.glue_signature(kind);
        let id = self
            .module
            .declare_function(&symbol, Linkage::Local, &signature)?;
        self.glue.declared.insert(key, id);
        self.glue.queued.push((kind, ty.clone(), symbol, id));
        Ok(id)
    }

    /// The drop function of the allocated environment of the closure `body`,
    /// `<closure symbol>#drop-environment`, declared and queued the first time it is asked for
    /// (D8 of `escaping-closures`): it takes the environment's address, like drop glue.
    pub fn environment_drop(&mut self, body: BodyId) -> Result<FuncId, BackendError> {
        if let Some(id) = self.glue.environment_drops.get(&body) {
            return Ok(*id);
        }
        let symbol = environment_drop_symbol(self.symbol(body));
        let signature = self.glue_signature(GlueKind::Drop);
        let id = self
            .module
            .declare_function(&symbol, Linkage::Local, &signature)?;
        self.glue.environment_drops.insert(body, id);
        self.glue.queued_environment_drops.push((body, symbol, id));
        Ok(id)
    }

    /// The environment function `function` of the keepable closure `body`, declared and queued
    /// the first time it is asked for (D9 of `compose-transform`).
    fn environment_function(
        &mut self,
        body: BodyId,
        function: EnvironmentFunction,
    ) -> Result<FuncId, BackendError> {
        if let Some(id) = self.glue.environment_functions.get(&(body, function)) {
            return Ok(*id);
        }
        let suffix = match function {
            EnvironmentFunction::Equals => "equals-environment",
            EnvironmentFunction::Duplicate => "duplicate-environment",
            EnvironmentFunction::Identified => "identified-environment",
            EnvironmentFunction::EqualsKept => "equals-kept-environment",
            EnvironmentFunction::Keep => "keep-environment",
        };
        let symbol = format!("{}#{}", self.symbol(body), suffix);
        let signature = self.environment_function_signature(function);
        let id = self
            .module
            .declare_function(&symbol, Linkage::Local, &signature)?;
        self.glue.environment_functions.insert((body, function), id);
        self.glue
            .queued_environment_functions
            .push((body, function, symbol, id));
        Ok(id)
    }

    /// `<closure>#equals-environment` of the keepable closure `body`.
    pub fn environment_equality(&mut self, body: BodyId) -> Result<FuncId, BackendError> {
        self.environment_function(body, EnvironmentFunction::Equals)
    }

    /// `<closure>#duplicate-environment` of the keepable closure `body`, whose environment is
    /// allocated.
    pub fn environment_duplicate(&mut self, body: BodyId) -> Result<FuncId, BackendError> {
        self.environment_function(body, EnvironmentFunction::Duplicate)
    }

    /// `<closure>#identified-environment` of the comparable closure `body`.
    pub fn environment_identified(&mut self, body: BodyId) -> Result<FuncId, BackendError> {
        self.environment_function(body, EnvironmentFunction::Identified)
    }

    /// `<closure>#equals-kept-environment` of the comparable closure `body`.
    pub fn kept_environment_equality(&mut self, body: BodyId) -> Result<FuncId, BackendError> {
        self.environment_function(body, EnvironmentFunction::EqualsKept)
    }

    /// `<closure>#keep-environment` of the comparable closure `body`.
    pub fn environment_keep(&mut self, body: BodyId) -> Result<FuncId, BackendError> {
        self.environment_function(body, EnvironmentFunction::Keep)
    }

    fn environment_function_signature(&self, function: EnvironmentFunction) -> ir::Signature {
        let mut signature = ir::Signature::new(self.call_conv);
        match function {
            EnvironmentFunction::Identified => {
                signature.params.push(AbiParam::new(self.pointer));
                signature.returns.push(AbiParam::new(types::I8));
            }
            EnvironmentFunction::Keep => {
                signature.params.push(AbiParam::new(self.pointer));
                signature.params.push(AbiParam::new(self.pointer));
            }
            EnvironmentFunction::Equals | EnvironmentFunction::EqualsKept => {
                signature.params.push(AbiParam::new(self.pointer));
                signature.params.push(AbiParam::new(self.pointer));
                signature.returns.push(AbiParam::new(types::I8));
            }
            EnvironmentFunction::Duplicate => {
                signature.params.push(AbiParam::new(self.pointer));
                signature.returns.push(AbiParam::new(self.pointer));
            }
        }
        signature
    }

    /// The signature of glue of `kind`: the value's address for a drop, the destination's and
    /// the source's for a clone, returning nothing; the two values' addresses for equality,
    /// returning a `Bool`; the list's and the element's addresses for index-of, returning an
    /// `Int`.
    fn glue_signature(&self, kind: GlueKind) -> ir::Signature {
        let mut signature = ir::Signature::new(self.call_conv);
        let parameters = match kind {
            GlueKind::Drop => 1,
            GlueKind::Clone | GlueKind::Equals | GlueKind::IndexOf | GlueKind::Identity => 2,
        };
        for _ in 0..parameters {
            signature.params.push(AbiParam::new(self.pointer));
        }
        match kind {
            GlueKind::Equals | GlueKind::Identity => {
                signature.returns.push(AbiParam::new(types::I8))
            }
            GlueKind::IndexOf => signature.returns.push(AbiParam::new(types::I64)),
            GlueKind::Drop | GlueKind::Clone => {}
        }
        signature
    }

    /// A reference to `glue` in `function`, called directly. A generated function is not
    /// colocated, like data: the JIT does not promise that two functions are within reach of a
    /// PC-relative call.
    pub fn glue_reference(
        &mut self,
        glue: Glue,
        function: &mut Function,
    ) -> Result<ir::FuncRef, BackendError> {
        let id = match glue {
            Glue::Runtime(name) => self.runtime_function(name)?,
            Glue::Generated(id) => id,
        };
        let reference = self.module.declare_func_in_func(id, function);
        function.dfg.ext_funcs[reference].colocated = false;
        Ok(reference)
    }

    /// Lowers every queued glue function, and those their parts queue in turn, in order of
    /// their symbols.
    pub fn lower_glue(
        &mut self,
        builder_context: &mut FunctionBuilderContext,
    ) -> Result<Vec<LoweredFunction>, BackendError> {
        let mut lowered = Vec::new();
        loop {
            if let Some((kind, ty, symbol, id)) = self.glue.queued.pop() {
                let signature = self.glue_signature(kind);
                let mut function =
                    Function::with_name_signature(UserFuncName::user(0, id.as_u32()), signature);
                GlueLowering::lower(self, kind, &ty, &mut function, builder_context)?;
                lowered.push(LoweredFunction {
                    symbol,
                    id,
                    function,
                    contract: None,
                });
            } else if let Some((body, function, symbol, id)) =
                self.glue.queued_environment_functions.pop()
            {
                let signature = self.environment_function_signature(function);
                let mut function_ir =
                    Function::with_name_signature(UserFuncName::user(0, id.as_u32()), signature);
                GlueLowering::lower_environment_function(
                    self,
                    body,
                    function,
                    &mut function_ir,
                    builder_context,
                )?;
                lowered.push(LoweredFunction {
                    symbol,
                    id,
                    function: function_ir,
                    contract: None,
                });
            } else if let Some((ty, symbol, id)) = self.glue.queued_call_handlers.pop() {
                let Type::Fn { params, ret, .. } = &ty else {
                    return Err(BackendError::new(format!("call-handler glue for {}", ty)));
                };
                let signature = crate::representation::function_value_signature(
                    params,
                    ret,
                    self.call_conv,
                    self.pointer,
                );
                let mut function =
                    Function::with_name_signature(UserFuncName::user(0, id.as_u32()), signature);
                GlueLowering::lower_call_handler(self, &ty, &mut function, builder_context)?;
                lowered.push(LoweredFunction {
                    symbol,
                    id,
                    function,
                    contract: None,
                });
            } else if let Some((body, symbol, id)) = self.glue.queued_environment_drops.pop() {
                let signature = self.glue_signature(GlueKind::Drop);
                let mut function =
                    Function::with_name_signature(UserFuncName::user(0, id.as_u32()), signature);
                GlueLowering::lower_environment_drop(self, body, &mut function, builder_context)?;
                lowered.push(LoweredFunction {
                    symbol,
                    id,
                    function,
                    contract: None,
                });
            } else {
                break;
            }
        }
        lowered.sort_by(|a, b| a.symbol.cmp(&b.symbol));
        Ok(lowered)
    }
}

/// The lowering of one glue function.
struct GlueLowering<'a, 'c, 'm, M: Module> {
    context: &'c mut UnitContext<'m, M>,
    builder: FunctionBuilder<'a>,
}

impl<'a, 'c, 'm, M: Module> GlueLowering<'a, 'c, 'm, M> {
    fn lower(
        context: &'c mut UnitContext<'m, M>,
        kind: GlueKind,
        ty: &Type,
        function: &'a mut Function,
        builder_context: &'a mut FunctionBuilderContext,
    ) -> Result<(), BackendError> {
        let builder = FunctionBuilder::new(function, builder_context);
        let mut lowering = GlueLowering { context, builder };
        let entry = lowering.builder.create_block();
        lowering
            .builder
            .append_block_params_for_function_params(entry);
        lowering.builder.switch_to_block(entry);
        let parameters = lowering.builder.block_params(entry).to_vec();
        lowering.check_stack()?;
        let layout = lowering.layout(ty)?;
        match (kind, ty) {
            (GlueKind::Identity, _) => {
                let flags = MemFlagsData::trusted();
                let mut equal = None;
                for offset in [0, 8] {
                    let left =
                        lowering
                            .builder
                            .ins()
                            .load(types::I64, flags, parameters[0], offset);
                    let right =
                        lowering
                            .builder
                            .ins()
                            .load(types::I64, flags, parameters[1], offset);
                    let same = lowering.builder.ins().icmp(IntCC::Equal, left, right);
                    equal = Some(match equal {
                        Some(previous) => lowering.builder.ins().band(previous, same),
                        None => same,
                    });
                }
                let equal = equal.expect("two words");
                lowering.builder.ins().return_(&[equal]);
            }
            (GlueKind::Drop, Type::List(element)) => lowering.drop_list(element, parameters[0])?,
            (GlueKind::Clone, Type::List(element)) => {
                lowering.clone_list(element, parameters[0], parameters[1])?
            }
            (GlueKind::Equals, Type::List(element)) => {
                let equal = lowering.list_equality(element, parameters[0], parameters[1])?;
                lowering.builder.ins().return_(&[equal]);
            }
            (GlueKind::IndexOf, Type::List(element)) => {
                let index = lowering.list_index_of(element, parameters[0], parameters[1])?;
                lowering.builder.ins().return_(&[index]);
            }
            (GlueKind::IndexOf, _) => {
                return Err(BackendError::new(format!(
                    "index-of glue for {}, which is not a list",
                    ty
                )))
            }
            (GlueKind::Drop, Type::Heap(contents)) => lowering.drop_box(contents, parameters[0])?,
            (GlueKind::Drop, Type::Rc(contents)) => lowering.drop_share(contents, parameters[0])?,
            (GlueKind::Clone, Type::Rc(_)) => lowering.clone_share(parameters[0], parameters[1]),
            (
                GlueKind::Drop,
                Type::Fn {
                    attached: false, ..
                },
            ) => lowering.drop_function_value(parameters[0])?,
            // Two function values are equal when they have one descriptor whose environment
            // equality entry finds their environments equal (D9 of `compose-transform`); two
            // attached values when their handles are (D10 of `shareable-handlers`), which the
            // comparison of their words gives below.
            (
                GlueKind::Equals,
                Type::Fn {
                    attached: false, ..
                },
            ) => lowering.function_equality(parameters[0], parameters[1])?,
            // A state object's drop retires its state (D7 of `owned-state`).
            (GlueKind::Drop, Type::Struct { id, .. })
                if id.intrinsic().is_some_and(IntrinsicStruct::is_state_handle) =>
            {
                let handle = lowering.builder.ins().load(
                    types::I64,
                    MemFlagsData::trusted(),
                    parameters[0],
                    0,
                );
                lowering.call_runtime("prism_compose_state_retire", &[handle])?;
            }
            // A scalar's equality glue, which slot type records name, loads both values.
            (GlueKind::Equals, _)
                if !matches!(
                    representation(ty, lowering.context.pointer),
                    Some(Representation::Memory)
                ) =>
            {
                let equal = match representation(ty, lowering.context.pointer) {
                    Some(Representation::Scalar(machine)) => {
                        let flags = MemFlagsData::trusted();
                        let left = lowering
                            .builder
                            .ins()
                            .load(machine, flags, parameters[0], 0);
                        let right = lowering
                            .builder
                            .ins()
                            .load(machine, flags, parameters[1], 0);
                        let mut functions = HashMap::new();
                        let mut comparison = Comparison::new(
                            &mut lowering.builder,
                            &mut *lowering.context,
                            &mut functions,
                        );
                        comparison.equality(ty, Compared::Scalar(left), Compared::Scalar(right))?
                    }
                    _ => lowering.builder.ins().iconst(types::I8, 1),
                };
                lowering.builder.ins().return_(&[equal]);
            }
            (GlueKind::Clone, Type::Fn { .. }) => {
                return Err(BackendError::new(format!(
                    "{} glue for the function type {}",
                    kind.name(),
                    ty
                )))
            }
            (GlueKind::Clone, Type::Heap(contents)) => {
                lowering.clone_box(contents, parameters[0], parameters[1])?
            }
            // A type's drop hook runs first, then its parts are dropped (D2 and D9 of
            // `drop-and-clone-hooks`).
            (GlueKind::Drop, Type::Struct { id, arguments } | Type::Enum { id, arguments })
                if lowering.context.file.types.has_drop_hook(id) =>
            {
                lowering.call_hook(id, arguments, "drop", &[parameters[0]])?;
                lowering.drop_parts(ty, &layout, parameters[0])?
            }
            // A type's clone hook builds the clone in place of a field-wise one (D6 and D9).
            (GlueKind::Clone, Type::Struct { id, arguments } | Type::Enum { id, arguments })
                if lowering.context.file.types.has_clone_hook(id) =>
            {
                lowering.call_hook(id, arguments, "clone", &[parameters[0], parameters[1]])?
            }
            (GlueKind::Drop, _) => lowering.drop_parts(ty, &layout, parameters[0])?,
            (GlueKind::Clone, _) => {
                let (destination, source) = (parameters[0], parameters[1]);
                // Every byte first, then each owning part replaced by a clone of its own.
                lowering.copy(destination, source, &layout);
                lowering.clone_parts(ty, &layout, destination, source)?;
            }
            (GlueKind::Equals, _) => {
                let mut functions = HashMap::new();
                let mut comparison = Comparison::new(
                    &mut lowering.builder,
                    &mut *lowering.context,
                    &mut functions,
                );
                let equal = comparison.glue_body(ty, parameters[0], parameters[1])?;
                lowering.builder.ins().return_(&[equal]);
            }
        }
        if matches!(kind, GlueKind::Drop | GlueKind::Clone) {
            lowering.builder.ins().return_(&[]);
        }
        let config = lowering.context.module.target_config();
        lowering.builder.seal_all_blocks();
        lowering.builder.finalize(config);
        Ok(())
    }

    /// The drop function of the allocated environment of the closure `body`, at the address it
    /// takes (D8 of `escaping-closures`): each owned capture needing a drop is dropped by its
    /// glue, in capture order, then the allocation is freed.
    /// The call-handler glue of the plain function type `ty` (D3 of `shareable-handlers`): the
    /// code of a plain view, which receives the handle as its environment word, gets the
    /// handler's function value from the compose runtime, raising `stale handler` without a
    /// location when it was released, and calls it with the result address and the arguments
    /// it received, giving its result.
    fn lower_call_handler(
        context: &'c mut UnitContext<'m, M>,
        ty: &Type,
        function: &'a mut Function,
        builder_context: &'a mut FunctionBuilderContext,
    ) -> Result<(), BackendError> {
        let Type::Fn { params, ret, .. } = ty else {
            return Err(BackendError::new(format!("call-handler glue for {}", ty)));
        };
        let pointer = context.pointer;
        let signature = crate::representation::function_value_signature(
            params,
            ret,
            context.call_conv,
            pointer,
        );
        let builder = FunctionBuilder::new(function, builder_context);
        let mut lowering = GlueLowering { context, builder };
        let entry = lowering.builder.create_block();
        lowering
            .builder
            .append_block_params_for_function_params(entry);
        lowering.builder.switch_to_block(entry);
        let mut arguments = lowering.builder.block_params(entry).to_vec();
        lowering.check_stack()?;
        // The environment word follows the result address, when there is one.
        let position = usize::from(representation(ret, pointer) == Some(Representation::Memory));
        let handle = arguments[position];
        let slot = lowering
            .builder
            .create_sized_stack_slot(ir::StackSlotData::new(
                ir::StackSlotKind::ExplicitSlot,
                2 * pointer.bytes(),
                pointer.bytes().trailing_zeros() as u8,
            ));
        let value = lowering.builder.ins().stack_addr(pointer, slot, 0);
        let id = lowering.context.runtime_function("prism_compose_handler")?;
        let handler = lowering
            .context
            .module
            .declare_func_in_func(id, lowering.builder.func);
        let call = lowering.builder.ins().call(handler, &[handle, value]);
        let found = lowering.builder.inst_results(call)[0];
        let stale = lowering.builder.create_block();
        let live = lowering.builder.create_block();
        lowering.builder.set_cold_block(stale);
        lowering.builder.ins().brif(found, live, &[], stale, &[]);
        lowering.builder.switch_to_block(stale);
        let id = lowering
            .context
            .runtime_function("prism_rt_panic_without_location")?;
        let panic = lowering
            .context
            .module
            .declare_func_in_func(id, lowering.builder.func);
        let kind = lowering
            .builder
            .ins()
            .iconst(types::I32, i64::from(PanicKind::StaleHandler as u32));
        lowering.builder.ins().call(panic, &[kind]);
        lowering.builder.ins().trap(UNREACHABLE);
        lowering.builder.switch_to_block(live);
        let flags = MemFlagsData::trusted();
        let descriptor = lowering.builder.ins().load(
            pointer,
            flags,
            value,
            FunctionField::Descriptor.offset(pointer) as i32,
        );
        let environment = lowering.builder.ins().load(
            pointer,
            flags,
            value,
            FunctionField::Environment.offset(pointer) as i32,
        );
        let slot = lowering.builder.ins().load(pointer, flags, descriptor, 0);
        let code = lowering.builder.ins().load(pointer, flags, slot, 0);
        arguments[position] = environment;
        let signature = lowering.builder.import_signature(signature);
        let call = lowering
            .builder
            .ins()
            .call_indirect(signature, code, &arguments);
        let results = lowering.builder.inst_results(call).to_vec();
        lowering.builder.ins().return_(&results);
        let config = lowering.context.module.target_config();
        lowering.builder.seal_all_blocks();
        lowering.builder.finalize(config);
        Ok(())
    }

    fn lower_environment_drop(
        context: &'c mut UnitContext<'m, M>,
        body: BodyId,
        function: &'a mut Function,
        builder_context: &'a mut FunctionBuilderContext,
    ) -> Result<(), BackendError> {
        let builder = FunctionBuilder::new(function, builder_context);
        let mut lowering = GlueLowering { context, builder };
        let entry = lowering.builder.create_block();
        lowering
            .builder
            .append_block_params_for_function_params(entry);
        lowering.builder.switch_to_block(entry);
        let mut environment = lowering.builder.block_params(entry)[0];
        lowering.check_stack()?;
        let file = lowering.context.file;
        let layout = lowering
            .context
            .layouts
            .environment_layout(&file.bodies[body])
            .map_err(|construct| {
                BackendError::new(format!(
                    "no layout for a closure's environment: {}",
                    construct.description()
                ))
            })?;
        // An inline environment arrives as the word itself, spilled to be dropped in place;
        // it has no allocation to free (D5 of `shared-references`).
        let inline = layout.kind == crate::layout::EnvironmentKind::Inline;
        if inline {
            let pointer = lowering.context.pointer;
            let slot = lowering
                .builder
                .create_sized_stack_slot(ir::StackSlotData::new(
                    ir::StackSlotKind::ExplicitSlot,
                    pointer.bytes(),
                    pointer.bytes().trailing_zeros() as u8,
                ));
            let address = lowering.builder.ins().stack_addr(pointer, slot, 0);
            lowering
                .builder
                .ins()
                .store(MemFlagsData::trusted(), environment, address, 0);
            environment = address;
        }
        for field in layout.captures.iter().filter(|field| field.owned) {
            let address = if field.offset == 0 {
                environment
            } else {
                lowering
                    .builder
                    .ins()
                    .iadd_imm_s(environment, i64::from(field.offset))
            };
            lowering.call_glue(GlueKind::Drop, &field.ty, &[address])?;
        }
        if !inline {
            let allocation = Layout {
                size: layout.size,
                align: layout.align,
                shape: Shape::Empty,
            };
            lowering.free(environment, &allocation)?;
        }
        lowering.builder.ins().return_(&[]);
        let config = lowering.context.module.target_config();
        lowering.builder.seal_all_blocks();
        lowering.builder.finalize(config);
        Ok(())
    }

    /// The equality glue of a function type, over the values at `left` and `right`: the same
    /// descriptor, a non-null environment equality entry, and that entry finding the two
    /// environments equal (D9 of `compose-transform`). Returns from every path.
    fn function_equality(&mut self, left: Value, right: Value) -> Result<(), BackendError> {
        let pointer = self.context.pointer;
        let flags = MemFlagsData::trusted();
        let descriptor = FunctionField::Descriptor.offset(pointer) as i32;
        let environment = FunctionField::Environment.offset(pointer) as i32;
        let left_descriptor = self.builder.ins().load(pointer, flags, left, descriptor);
        let right_descriptor = self.builder.ins().load(pointer, flags, right, descriptor);
        let same = self
            .builder
            .ins()
            .icmp(IntCC::Equal, left_descriptor, right_descriptor);
        let compare = self.builder.create_block();
        let call = self.builder.create_block();
        let unequal = self.builder.create_block();
        self.builder.ins().brif(same, compare, &[], unequal, &[]);
        self.builder.switch_to_block(compare);
        let entry =
            self.builder
                .ins()
                .load(pointer, flags, left_descriptor, 2 * pointer.bytes() as i32);
        self.builder.ins().brif(entry, call, &[], unequal, &[]);
        self.builder.switch_to_block(call);
        let left_environment = self.builder.ins().load(pointer, flags, left, environment);
        let right_environment = self.builder.ins().load(pointer, flags, right, environment);
        let mut signature = ir::Signature::new(self.context.call_conv);
        signature.params.push(AbiParam::new(pointer));
        signature.params.push(AbiParam::new(pointer));
        signature.returns.push(AbiParam::new(types::I8));
        let signature = self.builder.import_signature(signature);
        let result = self.builder.ins().call_indirect(
            signature,
            entry,
            &[left_environment, right_environment],
        );
        let equal = self.builder.inst_results(result)[0];
        self.builder.ins().return_(&[equal]);
        self.builder.switch_to_block(unequal);
        let no = self.builder.ins().iconst(types::I8, 0);
        self.builder.ins().return_(&[no]);
        Ok(())
    }

    /// The environment function `function` of the keepable closure `body` (D9 of
    /// `compose-transform`). Its captures are all owned and `Copy`: equality compares each with
    /// `==` of its type, in capture order, reading an inline environment from its word; a
    /// duplicate is a new allocation holding a copy of the captures.
    fn lower_environment_function(
        context: &'c mut UnitContext<'m, M>,
        body: BodyId,
        function: EnvironmentFunction,
        ir_function: &'a mut Function,
        builder_context: &'a mut FunctionBuilderContext,
    ) -> Result<(), BackendError> {
        let builder = FunctionBuilder::new(ir_function, builder_context);
        let mut lowering = GlueLowering { context, builder };
        let entry = lowering.builder.create_block();
        lowering
            .builder
            .append_block_params_for_function_params(entry);
        lowering.builder.switch_to_block(entry);
        let parameters = lowering.builder.block_params(entry).to_vec();
        let file = lowering.context.file;
        let layout = lowering
            .context
            .layouts
            .environment_layout(&file.bodies[body])
            .map_err(|construct| {
                BackendError::new(format!(
                    "no layout for a closure's environment: {}",
                    construct.description()
                ))
            })?;
        let pointer = lowering.context.pointer;
        let flags = MemFlagsData::trusted();
        match function {
            EnvironmentFunction::Identified
            | EnvironmentFunction::EqualsKept
            | EnvironmentFunction::Keep => {
                lowering.lower_kept_environment_function(body, function, &parameters)?;
            }
            EnvironmentFunction::Equals => {
                // An inline environment arrives as the word itself, spilled to be read.
                let addresses: Vec<Value> = parameters
                    .iter()
                    .map(|word| {
                        if layout.kind == crate::layout::EnvironmentKind::Inline {
                            let slot =
                                lowering
                                    .builder
                                    .create_sized_stack_slot(ir::StackSlotData::new(
                                        ir::StackSlotKind::ExplicitSlot,
                                        pointer.bytes(),
                                        pointer.bytes().trailing_zeros() as u8,
                                    ));
                            let address = lowering.builder.ins().stack_addr(pointer, slot, 0);
                            lowering.builder.ins().store(flags, *word, address, 0);
                            address
                        } else {
                            *word
                        }
                    })
                    .collect();
                let mut all = lowering.builder.ins().iconst(types::I8, 1);
                for field in &layout.captures {
                    let left = lowering.add(addresses[0], field.offset);
                    let right = lowering.add(addresses[1], field.offset);
                    let (left, right) = match representation(&field.ty, pointer) {
                        Some(Representation::Scalar(machine)) => (
                            Compared::Scalar(lowering.builder.ins().load(machine, flags, left, 0)),
                            Compared::Scalar(lowering.builder.ins().load(machine, flags, right, 0)),
                        ),
                        Some(Representation::Memory) => {
                            (Compared::Memory(left), Compared::Memory(right))
                        }
                        Some(Representation::Empty) | None => continue,
                    };
                    let mut functions = HashMap::new();
                    let mut comparison = Comparison::new(
                        &mut lowering.builder,
                        &mut *lowering.context,
                        &mut functions,
                    );
                    let equal = comparison.equality(&field.ty, left, right)?;
                    all = lowering.builder.ins().band(all, equal);
                }
                lowering.builder.ins().return_(&[all]);
            }
            EnvironmentFunction::Duplicate => {
                let allocation = Layout {
                    size: layout.size,
                    align: layout.align,
                    shape: Shape::Empty,
                };
                let copy = lowering.allocate(&allocation)?;
                lowering.copy(copy, parameters[0], &allocation);
                lowering.builder.ins().return_(&[copy]);
            }
        }
        let config = lowering.context.module.target_config();
        lowering.builder.seal_all_blocks();
        lowering.builder.finalize(config);
        Ok(())
    }

    /// The body of a kept-lambda entry of the comparable closure `body` (D4 and D7 of
    /// `comparable-borrowing-lambdas`). Every capture is borrowed, so the environment holds
    /// one pointer per capture. An address capture is its pointer; a value or version capture
    /// is the value it points at, which a kept environment holds as a copy in its block, its
    /// word pointing at that copy. Identified tests every version against `0`; equality
    /// compares addresses and references by word and other values with `==` of their type;
    /// keep copies addresses and values, then points each value's word at its copy. Linear in
    /// the captures.
    fn lower_kept_environment_function(
        &mut self,
        body: BodyId,
        function: EnvironmentFunction,
        parameters: &[Value],
    ) -> Result<(), BackendError> {
        use prism_mir::CaptureIdentity;
        let file = self.context.file;
        let closure = &file.bodies[body];
        let layout = self
            .context
            .layouts
            .kept_lambda_layout(closure)
            .map_err(|construct| {
                BackendError::new(format!(
                    "no layout for a kept lambda: {}",
                    construct.description()
                ))
            })?;
        let pointer = self.context.pointer;
        let flags = MemFlagsData::trusted();
        let mut all = self.builder.ins().iconst(types::I8, 1);
        for (index, identity) in closure.capture_identities.iter().enumerate() {
            let offset = layout.environment.captures[index].offset as i32;
            let local = prism_mir::LocalId((closure.argument_count + 1 + index) as u32);
            let ty = &closure.locals[local].ty;
            let copy = layout.copies[index];
            match (function, identity, copy) {
                (EnvironmentFunction::Identified, CaptureIdentity::Version, _) => {
                    let place = self
                        .builder
                        .ins()
                        .load(pointer, flags, parameters[0], offset);
                    let version = self.builder.ins().load(types::I64, flags, place, 0);
                    let present = self.builder.ins().icmp_imm_s(IntCC::NotEqual, version, 0);
                    all = self.builder.ins().band(all, present);
                }
                (EnvironmentFunction::Identified, _, _) => {}
                (EnvironmentFunction::EqualsKept, CaptureIdentity::Address, _) => {
                    let kept = self
                        .builder
                        .ins()
                        .load(pointer, flags, parameters[0], offset);
                    let live = self
                        .builder
                        .ins()
                        .load(pointer, flags, parameters[1], offset);
                    let equal = self.builder.ins().icmp(IntCC::Equal, kept, live);
                    all = self.builder.ins().band(all, equal);
                }
                (EnvironmentFunction::EqualsKept, _, Some(copy)) => {
                    let kept = self.add(parameters[0], copy);
                    let live = self
                        .builder
                        .ins()
                        .load(pointer, flags, parameters[1], offset);
                    let equal = if crate::representation::is_identity_type(ty) {
                        // A reference is identified by its address, never by its referent.
                        let kept = self.builder.ins().load(pointer, flags, kept, 0);
                        let live = self.builder.ins().load(pointer, flags, live, 0);
                        self.builder.ins().icmp(IntCC::Equal, kept, live)
                    } else {
                        let (left, right) = match representation(ty, pointer) {
                            Some(Representation::Scalar(machine)) => (
                                Compared::Scalar(self.builder.ins().load(machine, flags, kept, 0)),
                                Compared::Scalar(self.builder.ins().load(machine, flags, live, 0)),
                            ),
                            Some(Representation::Memory) => {
                                (Compared::Memory(kept), Compared::Memory(live))
                            }
                            Some(Representation::Empty) | None => continue,
                        };
                        let mut functions = HashMap::new();
                        let mut comparison =
                            Comparison::new(&mut self.builder, &mut *self.context, &mut functions);
                        comparison.equality(ty, left, right)?
                    };
                    all = self.builder.ins().band(all, equal);
                }
                (EnvironmentFunction::Keep, CaptureIdentity::Address, _) => {
                    let live = self
                        .builder
                        .ins()
                        .load(pointer, flags, parameters[1], offset);
                    self.builder.ins().store(flags, live, parameters[0], offset);
                }
                (EnvironmentFunction::Keep, _, Some(copy)) => {
                    let kept = self.add(parameters[0], copy);
                    let live = self
                        .builder
                        .ins()
                        .load(pointer, flags, parameters[1], offset);
                    let value_layout = self.layout(ty)?;
                    self.copy(kept, live, &value_layout);
                    self.builder.ins().store(flags, kept, parameters[0], offset);
                }
                _ => {
                    return Err(BackendError::new(format!(
                        "no kept-lambda entry {:?} for a {} capture",
                        function,
                        identity.name()
                    )))
                }
            }
        }
        match function {
            EnvironmentFunction::Keep => self.builder.ins().return_(&[]),
            _ => self.builder.ins().return_(&[all]),
        };
        Ok(())
    }

    fn layout(&self, ty: &Type) -> Result<Rc<Layout>, BackendError> {
        self.context.layouts.layout(ty).map_err(|construct| {
            BackendError::new(format!("no layout for {}: {}", ty, construct.description()))
        })
    }

    /// Raises "stack overflow", without a location, when the stack pointer is below the
    /// runtime's stack limit, as a body does on entry (D14 of `heap-boxes`).
    fn check_stack(&mut self) -> Result<(), BackendError> {
        let pointer = self.context.pointer;
        let limit = self.context.stack_limit()?;
        let global = data_global(self.builder.func, limit);
        let limit_address = self.builder.ins().symbol_value(pointer, global);
        let limit = self
            .builder
            .ins()
            .load(pointer, MemFlagsData::trusted(), limit_address, 0);
        let stack_pointer = self.builder.ins().get_stack_pointer(pointer);
        let below = self
            .builder
            .ins()
            .icmp(IntCC::UnsignedLessThan, stack_pointer, limit);
        let cold = self.builder.create_block();
        let failure = self.builder.create_block();
        let success = self.builder.create_block();
        self.builder.set_cold_block(cold);
        self.builder.set_cold_block(failure);
        self.builder.ins().brif(below, cold, &[], success, &[]);
        // The cold path asks the runtime first, which applies a pending reload when the limit
        // held the reload interrupt (D3 of `hot-reload`), so glue never reports a false overflow.
        self.builder.switch_to_block(cold);
        let failed = self
            .context
            .runtime_function("prism_rt_stack_check_failed")?;
        let failed = self
            .context
            .module
            .declare_func_in_func(failed, self.builder.func);
        let call = self.builder.ins().call(failed, &[stack_pointer]);
        let overflow = self.builder.inst_results(call)[0];
        self.builder
            .ins()
            .brif(overflow, failure, &[], success, &[]);
        self.builder.switch_to_block(failure);
        let id = self
            .context
            .runtime_function("prism_rt_panic_without_location")?;
        let function = self
            .context
            .module
            .declare_func_in_func(id, self.builder.func);
        let kind = self
            .builder
            .ins()
            .iconst(types::I32, i64::from(PanicKind::StackOverflow as u32));
        self.builder.ins().call(function, &[kind]);
        self.builder.ins().trap(UNREACHABLE);
        self.builder.switch_to_block(success);
        Ok(())
    }

    /// The address of a new allocation for the contents of a box, of `layout`: the runtime's,
    /// or the alignment itself, a non-null aligned address, for a zero-sized value, which
    /// allocates nothing (D3 of `heap-boxes`).
    fn allocate(&mut self, layout: &Layout) -> Result<Value, BackendError> {
        allocate_box(self.context, &mut self.builder, layout)
    }

    /// Frees the allocation of the contents of a box, of `layout`, at `address`.
    fn free(&mut self, address: Value, layout: &Layout) -> Result<(), BackendError> {
        free_box(self.context, &mut self.builder, address, layout)
    }

    /// The drop glue of a `Heap<contents>` at `address`: the contents are dropped, then their
    /// allocation is freed (D12 of `heap-boxes`).
    fn drop_box(&mut self, contents: &Type, address: Value) -> Result<(), BackendError> {
        let pointer = self.context.pointer;
        let boxed = self
            .builder
            .ins()
            .load(pointer, MemFlagsData::trusted(), address, 0);
        self.call_glue(GlueKind::Drop, contents, &[boxed])?;
        let layout = self.layout(contents)?;
        self.free(boxed, &layout)
    }

    /// The drop glue of an `Rc<contents>` at `address` (D5 of `shared-references`): the count
    /// before the contents is decremented, and when it reaches zero the contents are dropped,
    /// then their allocation is freed.
    fn drop_share(&mut self, contents: &Type, address: Value) -> Result<(), BackendError> {
        let pointer = self.context.pointer;
        let flags = MemFlagsData::trusted();
        let shared = self.builder.ins().load(pointer, flags, address, 0);
        let offset = -(pointer.bytes() as i32);
        let count = self.builder.ins().load(pointer, flags, shared, offset);
        let count = self.builder.ins().iadd_imm_s(count, -1);
        self.builder.ins().store(flags, count, shared, offset);
        let last = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.ins().brif(count, done, &[], last, &[]);
        self.builder.switch_to_block(last);
        if needs_glue(GlueKind::Drop, contents, &self.context.file.types) {
            self.call_glue(GlueKind::Drop, contents, &[shared])?;
        }
        let layout = self.layout(contents)?;
        free_share(self.context, &mut self.builder, shared, &layout)?;
        self.builder.ins().jump(done, &[]);
        self.builder.switch_to_block(done);
        Ok(())
    }

    /// The clone glue of an `Rc<T>`: one more share of the source's allocation, its count
    /// incremented (D5 of `shared-references`).
    fn clone_share(&mut self, destination: Value, source: Value) {
        let pointer = self.context.pointer;
        let flags = MemFlagsData::trusted();
        let shared = self.builder.ins().load(pointer, flags, source, 0);
        let offset = -(pointer.bytes() as i32);
        let count = self.builder.ins().load(pointer, flags, shared, offset);
        let count = self.builder.ins().iadd_imm_s(count, 1);
        self.builder.ins().store(flags, count, shared, offset);
        self.builder.ins().store(flags, shared, destination, 0);
    }

    /// The drop glue of a function value at `address` (D9 of `closures`): the drop entry of its
    /// descriptor, when not null, is called with the value's environment.
    fn drop_function_value(&mut self, address: Value) -> Result<(), BackendError> {
        let pointer = self.context.pointer;
        let flags = MemFlagsData::trusted();
        let descriptor = self.builder.ins().load(
            pointer,
            flags,
            address,
            FunctionField::Descriptor.offset(pointer) as i32,
        );
        let entry = self
            .builder
            .ins()
            .load(pointer, flags, descriptor, pointer.bytes() as i32);
        let present = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.ins().brif(entry, present, &[], done, &[]);
        self.builder.switch_to_block(present);
        let environment = self.builder.ins().load(
            pointer,
            flags,
            address,
            FunctionField::Environment.offset(pointer) as i32,
        );
        let mut signature = ir::Signature::new(self.context.call_conv);
        signature.params.push(AbiParam::new(pointer));
        let signature = self.builder.import_signature(signature);
        self.builder
            .ins()
            .call_indirect(signature, entry, &[environment]);
        self.builder.ins().jump(done, &[]);
        self.builder.switch_to_block(done);
        Ok(())
    }

    /// The clone glue of a `Heap<contents>`: a new allocation holding a clone of the source's
    /// contents, by their clone glue or bitwise, written to the destination.
    fn clone_box(
        &mut self,
        contents: &Type,
        destination: Value,
        source: Value,
    ) -> Result<(), BackendError> {
        let pointer = self.context.pointer;
        let flags = MemFlagsData::trusted();
        let original = self.builder.ins().load(pointer, flags, source, 0);
        let layout = self.layout(contents)?;
        let copy = self.allocate(&layout)?;
        if needs_glue(GlueKind::Clone, contents, &self.context.file.types) {
            self.call_glue(GlueKind::Clone, contents, &[copy, original])?;
        } else if layout.size > 0 {
            self.copy(copy, original, &layout);
        }
        self.builder.ins().store(flags, copy, destination, 0);
        Ok(())
    }

    /// The drop glue of a `List<element>` at `list`: each element in index order, then the
    /// buffer (D15 of `collections`).
    fn drop_list(&mut self, element: &Type, list: Value) -> Result<(), BackendError> {
        drop_list_elements(self.context, &mut self.builder, list, element)?;
        let layout = self.layout(element)?;
        let pointer = self.context.pointer;
        let stride = self.builder.ins().iconst(pointer, i64::from(layout.size));
        let align = self.builder.ins().iconst(pointer, i64::from(layout.align));
        self.call_runtime("prism_rt_list_free", &[list, stride, align])?;
        Ok(())
    }

    /// The clone glue of a `List<element>`: a buffer of exactly the source's size, holding a
    /// bitwise copy of the elements when they own nothing, or a clone of each in order.
    fn clone_list(
        &mut self,
        element: &Type,
        destination: Value,
        source: Value,
    ) -> Result<(), BackendError> {
        let pointer = self.context.pointer;
        let flags = MemFlagsData::trusted();
        let layout = self.layout(element)?;
        let size_offset = ListField::Size.offset(pointer) as i32;
        let size = self.builder.ins().load(pointer, flags, source, size_offset);
        let stride = self.builder.ins().iconst(pointer, i64::from(layout.size));
        let align = self.builder.ins().iconst(pointer, i64::from(layout.align));
        self.call_runtime(
            "prism_rt_list_with_capacity",
            &[destination, size, stride, align],
        )?;
        let pointer_offset = ListField::Pointer.offset(pointer) as i32;
        let target = self
            .builder
            .ins()
            .load(pointer, flags, destination, pointer_offset);
        if needs_glue(GlueKind::Clone, element, &self.context.file.types) {
            let each = begin_element_loop(&mut self.builder, pointer, source, layout.size);
            let offset = self
                .builder
                .ins()
                .imul_imm_s(each.index, i64::from(layout.size));
            let to = self.builder.ins().iadd(target, offset);
            self.call_glue(GlueKind::Clone, element, &[to, each.address])?;
            end_element_loop(&mut self.builder, each);
        } else if layout.size > 0 {
            let origin = self
                .builder
                .ins()
                .load(pointer, flags, source, pointer_offset);
            let bytes = self.builder.ins().imul(size, stride);
            let config = self.context.module.target_config();
            self.builder.call_memcpy(config, target, origin, bytes);
        }
        self.builder
            .ins()
            .store(flags, size, destination, size_offset);
        Ok(())
    }

    /// The equality glue of a `List<element>`: equal sizes, then equal elements in order,
    /// stopping at the first difference.
    fn list_equality(
        &mut self,
        element: &Type,
        left: Value,
        right: Value,
    ) -> Result<Value, BackendError> {
        let pointer = self.context.pointer;
        let flags = MemFlagsData::trusted();
        let layout = self.layout(element)?;
        let size_offset = ListField::Size.offset(pointer) as i32;
        let left_size = self.builder.ins().load(pointer, flags, left, size_offset);
        let right_size = self.builder.ins().load(pointer, flags, right, size_offset);
        let same = self.builder.ins().icmp(IntCC::Equal, left_size, right_size);
        let unequal = self.builder.create_block();
        let compare = self.builder.create_block();
        self.builder.ins().brif(same, compare, &[], unequal, &[]);
        self.builder.switch_to_block(compare);
        let pointer_offset = ListField::Pointer.offset(pointer) as i32;
        let right_base = self
            .builder
            .ins()
            .load(pointer, flags, right, pointer_offset);
        let each = begin_element_loop(&mut self.builder, pointer, left, layout.size);
        let offset = self
            .builder
            .ins()
            .imul_imm_s(each.index, i64::from(layout.size));
        let right_element = self.builder.ins().iadd(right_base, offset);
        let equal = self.compare_elements(element, each.address, right_element)?;
        let next = self.builder.create_block();
        self.builder.ins().brif(equal, next, &[], unequal, &[]);
        self.builder.switch_to_block(next);
        end_element_loop(&mut self.builder, each);
        let one = self.builder.ins().iconst(types::I8, 1);
        self.builder.ins().return_(&[one]);
        self.builder.switch_to_block(unequal);
        Ok(self.builder.ins().iconst(types::I8, 0))
    }

    /// The index-of glue of a `List<element>`: the first index whose element equals the one at
    /// `searched`, or -1.
    fn list_index_of(
        &mut self,
        element: &Type,
        list: Value,
        searched: Value,
    ) -> Result<Value, BackendError> {
        let pointer = self.context.pointer;
        let layout = self.layout(element)?;
        let each = begin_element_loop(&mut self.builder, pointer, list, layout.size);
        let equal = self.compare_elements(element, each.address, searched)?;
        let found = self.builder.create_block();
        let next = self.builder.create_block();
        self.builder.ins().brif(equal, found, &[], next, &[]);
        self.builder.switch_to_block(found);
        self.builder.ins().return_(&[each.index]);
        self.builder.switch_to_block(next);
        end_element_loop(&mut self.builder, each);
        Ok(self.builder.ins().iconst(types::I64, -1))
    }

    /// `==` of the two values of type `element` at `left` and `right`, as `==` of the element
    /// type compares them.
    fn compare_elements(
        &mut self,
        element: &Type,
        left: Value,
        right: Value,
    ) -> Result<Value, BackendError> {
        let left = element_value(&mut self.builder, self.context.pointer, element, left);
        let right = element_value(&mut self.builder, self.context.pointer, element, right);
        let mut functions = HashMap::new();
        let mut comparison = Comparison::new(&mut self.builder, &mut *self.context, &mut functions);
        comparison.equality(element, left, right)
    }

    /// Calls the runtime function `name` on `arguments`.
    fn call_runtime(
        &mut self,
        name: &'static str,
        arguments: &[Value],
    ) -> Result<(), BackendError> {
        let id = self.context.runtime_function(name)?;
        let function = self
            .context
            .module
            .declare_func_in_func(id, self.builder.func);
        self.builder.ins().call(function, arguments);
        Ok(())
    }

    fn add(&mut self, address: Value, offset: u32) -> Value {
        if offset == 0 {
            address
        } else {
            self.builder.ins().iadd_imm_s(address, i64::from(offset))
        }
    }

    fn copy(&mut self, destination: Value, source: Value, layout: &Layout) {
        let config = self.context.module.target_config();
        let align = layout.align.min(u32::from(u8::MAX)) as u8;
        let mut flags = MemFlagsData::new();
        flags.set_notrap();
        self.builder.emit_small_memory_copy(
            config,
            destination,
            source,
            u64::from(layout.size),
            align,
            align,
            false,
            flags,
        );
    }

    /// Calls the glue of `kind` for `ty` on `arguments`, if `ty` has any.
    fn call_glue(
        &mut self,
        kind: GlueKind,
        ty: &Type,
        arguments: &[Value],
    ) -> Result<(), BackendError> {
        if let Some(glue) = self.context.glue(kind, ty)? {
            let reference = self.context.glue_reference(glue, self.builder.func)?;
            self.builder.ins().call(reference, arguments);
        }
        Ok(())
    }

    /// Calls the hook `name` (`drop` or `clone`) of the struct or enum `id` with type arguments
    /// `arguments` through the slot of its symbol, as every call of a Prism function goes, with
    /// the glue's own arguments: the value's address for a drop hook, which borrows it mutably;
    /// the destination's and the source's for a clone hook, which returns its result through
    /// the first (D9 of `drop-and-clone-hooks`). The symbol is the instance's for a generic
    /// type, whose instance is planned from the summaries (D11).
    fn call_hook(
        &mut self,
        id: &prism_typed_tree::NominalId,
        arguments: &[Type],
        name: &str,
        call_arguments: &[Value],
    ) -> Result<(), BackendError> {
        let symbol = hook_symbol(id, arguments, name);
        let pointer = self.context.pointer;
        let slot = self.context.slot(&symbol)?;
        let global = data_global(self.builder.func, slot);
        let slot_address = self.builder.ins().symbol_value(pointer, global);
        let target = self
            .builder
            .ins()
            .load(pointer, MemFlagsData::trusted(), slot_address, 0);
        let mut signature = ir::Signature::new(self.context.call_conv);
        for _ in call_arguments {
            signature.params.push(AbiParam::new(pointer));
        }
        let signature = self.builder.import_signature(signature);
        self.builder
            .ins()
            .call_indirect(signature, target, call_arguments);
        Ok(())
    }

    /// The members whose glue a value of `ty` with `layout` runs, by case: for a struct, its
    /// fields; for an enum, the payloads of each variant, keyed by its index; for a nullable, its
    /// payload when the tag is 1.
    fn parts(&self, ty: &Type, layout: &Layout) -> Result<Parts, BackendError> {
        Ok(match &layout.shape {
            Shape::Struct { fields } => Parts::Always(fields.clone()),
            Shape::Enum { tag, variants } => Parts::ByTag(
                *tag,
                variants
                    .iter()
                    .enumerate()
                    .map(|(index, variant)| (index as u128, variant.payloads.clone()))
                    .collect(),
            ),
            Shape::Nullable { payload } => {
                Parts::ByTag(types::I8, vec![(1, vec![payload.clone()])])
            }
            // A nullable box is its pointer, present when it is not 0.
            Shape::NullPointer => match ty {
                Type::Nullable(inner) => Parts::IfNotNull(Member {
                    name: String::new(),
                    ty: inner.as_ref().clone(),
                    offset: 0,
                }),
                _ => return Err(BackendError::new(format!("glue for {}", ty))),
            },
            other => {
                return Err(BackendError::new(format!(
                    "glue for {} of shape {:?}",
                    ty, other
                )))
            }
        })
    }

    /// Runs `each` on the members of the value at `address` that its current case holds and that
    /// need glue of `kind`, in order.
    fn for_owning_parts(
        &mut self,
        kind: GlueKind,
        ty: &Type,
        layout: &Layout,
        address: Value,
        mut each: impl FnMut(&mut Self, &Member) -> Result<(), BackendError>,
    ) -> Result<(), BackendError> {
        let owning = |lowering: &Self, members: Vec<Member>| -> Vec<Member> {
            members
                .into_iter()
                .filter(|member| needs_glue(kind, &member.ty, &lowering.context.file.types))
                .collect()
        };
        match self.parts(ty, layout)? {
            Parts::Always(members) => {
                for member in owning(self, members) {
                    each(self, &member)?;
                }
            }
            Parts::IfNotNull(member) => {
                let pointer = self.context.pointer;
                let value = self
                    .builder
                    .ins()
                    .load(pointer, MemFlagsData::trusted(), address, 0);
                let present = self.builder.create_block();
                let done = self.builder.create_block();
                self.builder.ins().brif(value, present, &[], done, &[]);
                self.builder.switch_to_block(present);
                each(self, &member)?;
                self.builder.ins().jump(done, &[]);
                self.builder.switch_to_block(done);
            }
            Parts::ByTag(tag_type, cases) => {
                let cases: Vec<(u128, Vec<Member>)> = cases
                    .into_iter()
                    .map(|(tag, members)| (tag, owning(self, members)))
                    .filter(|(_, members)| !members.is_empty())
                    .collect();
                let tag = self
                    .builder
                    .ins()
                    .load(tag_type, MemFlagsData::trusted(), address, 0);
                let done = self.builder.create_block();
                let mut switch = Switch::new();
                let mut blocks = Vec::new();
                for (value, members) in cases {
                    let block = self.builder.create_block();
                    switch.set_entry(value, block);
                    blocks.push((block, members));
                }
                switch.emit(&mut self.builder, tag, done);
                for (block, members) in blocks {
                    self.builder.switch_to_block(block);
                    for member in members {
                        each(self, &member)?;
                    }
                    self.builder.ins().jump(done, &[]);
                }
                self.builder.switch_to_block(done);
            }
        }
        Ok(())
    }

    fn drop_parts(
        &mut self,
        ty: &Type,
        layout: &Layout,
        address: Value,
    ) -> Result<(), BackendError> {
        self.for_owning_parts(GlueKind::Drop, ty, layout, address, |lowering, member| {
            let part = lowering.add(address, member.offset);
            lowering.call_glue(GlueKind::Drop, &member.ty, &[part])
        })
    }

    fn clone_parts(
        &mut self,
        ty: &Type,
        layout: &Layout,
        destination: Value,
        source: Value,
    ) -> Result<(), BackendError> {
        // A clone hook the glue reaches may write the source through another reference, so a
        // guarded field it walks holds a shared access meanwhile.
        let guarded = |lowering: &Self, member: &Member| match ty {
            Type::Struct { id, .. } => {
                let types = &lowering.context.file.types;
                types
                    .field_index(id, &member.name)
                    .is_some_and(|index| types.is_guarded_field(id, index))
                    && types.clone_may_run_code(&member.ty)
            }
            _ => false,
        };
        self.for_owning_parts(GlueKind::Clone, ty, layout, source, |lowering, member| {
            let to = lowering.add(destination, member.offset);
            let from = lowering.add(source, member.offset);
            if guarded(lowering, member) {
                let position =
                    begin_glue_access(&mut lowering.builder, lowering.context, from, &member.ty)?;
                lowering.call_glue(GlueKind::Clone, &member.ty, &[to, from])?;
                end_glue_access(&mut lowering.builder, lowering.context, position)
            } else {
                lowering.call_glue(GlueKind::Clone, &member.ty, &[to, from])
            }
        })
    }
}

/// The symbol of the hook `name` (`drop` or `clone`) of the struct or enum `id` for type
/// arguments `arguments`: the extension's symbol, or its instance's for a generic type (D9 of
/// `drop-and-clone-hooks`).
pub fn hook_symbol(id: &prism_typed_tree::NominalId, arguments: &[Type], name: &str) -> String {
    let receiver = Type::Struct {
        id: id.clone(),
        arguments: arguments.to_vec(),
    };
    let path = prism_typed_tree::DeclarationPath::extension(id.module.clone(), receiver, name);
    crate::symbols::instance_symbol(&path, arguments)
}

/// The members a glue function handles: always, by the value of a tag at offset 0, or the
/// payload of a nullable pointer when it is not 0.
enum Parts {
    Always(Vec<Member>),
    ByTag(ir::Type, Vec<(u128, Vec<Member>)>),
    IfNotNull(Member),
}

/// A loop over the elements of a list, between [`begin_element_loop`] and
/// [`end_element_loop`]: the code between them runs once per element, in index order, with the
/// element's index and address.
pub(crate) struct ElementLoop {
    header: Block,
    done: Block,
    /// The element's index, an `Int`.
    pub index: Value,
    /// The element's address.
    pub address: Value,
}

/// Starts a loop over the elements of `stride` bytes of the list at `list`, whose size is read
/// once, here (D15 of `collections`). Generated code is for 64-bit targets, where an `Int` is a
/// pointer-sized word.
/// Begins a shared access to the guarded field of type `ty` at `address` for glue that walks
/// it while it may run Prism code (an `equals` operator, a clone hook), so that the code cannot
/// replace the field under the walk; raises `field accessed while borrowed`, without a
/// location, when an exclusive access holds it. Returns the access's position.
pub(crate) fn begin_glue_access<M: Module>(
    builder: &mut FunctionBuilder<'_>,
    context: &mut UnitContext<'_, M>,
    address: Value,
    ty: &Type,
) -> Result<Value, BackendError> {
    let pointer = context.pointer;
    let size = context
        .layouts
        .layout(ty)
        .map_err(|construct| {
            BackendError::new(format!("no layout for {}: {}", ty, construct.description()))
        })?
        .size;
    let size = builder.ins().iconst(pointer, i64::from(size));
    let shared = builder.ins().iconst(types::I8, 0);
    let holes = match context.access_holes(ty)? {
        Some(table) => {
            let global = data_global(builder.func, table);
            builder.ins().symbol_value(pointer, global)
        }
        None => builder.ins().iconst(pointer, 0),
    };
    let begin = context.runtime_function("prism_rt_access_begin")?;
    let begin = context.module.declare_func_in_func(begin, builder.func);
    let call = builder.ins().call(begin, &[address, size, shared, holes]);
    let position = builder.inst_results(call)[0];
    let failed = builder.ins().icmp_imm_s(IntCC::SignedLessThan, position, 0);
    let failure = builder.create_block();
    let success = builder.create_block();
    builder.set_cold_block(failure);
    builder.ins().brif(failed, failure, &[], success, &[]);
    builder.switch_to_block(failure);
    let panic = context.runtime_function("prism_rt_panic_without_location")?;
    let panic = context.module.declare_func_in_func(panic, builder.func);
    let kind = builder.ins().iconst(
        types::I32,
        i64::from(PanicKind::FieldAccessedWhileBorrowed as u32),
    );
    builder.ins().call(panic, &[kind]);
    builder.ins().trap(UNREACHABLE);
    builder.switch_to_block(success);
    Ok(position)
}

/// Ends the access at `position` that [`begin_glue_access`] began.
pub(crate) fn end_glue_access<M: Module>(
    builder: &mut FunctionBuilder<'_>,
    context: &mut UnitContext<'_, M>,
    position: Value,
) -> Result<(), BackendError> {
    let next = builder.ins().iadd_imm_s(position, 1);
    let end = context.runtime_function("prism_rt_access_end")?;
    let end = context.module.declare_func_in_func(end, builder.func);
    builder.ins().call(end, &[position, next]);
    Ok(())
}

pub(crate) fn begin_element_loop(
    builder: &mut FunctionBuilder<'_>,
    pointer: ir::Type,
    list: Value,
    stride: u32,
) -> ElementLoop {
    let flags = MemFlagsData::trusted();
    let size = builder
        .ins()
        .load(pointer, flags, list, ListField::Size.offset(pointer) as i32);
    let header = builder.create_block();
    builder.append_block_param(header, pointer);
    let body = builder.create_block();
    let done = builder.create_block();
    let zero = builder.ins().iconst(pointer, 0);
    builder.ins().jump(header, &[zero.into()]);
    builder.switch_to_block(header);
    let index = builder.block_params(header)[0];
    let more = builder.ins().icmp(IntCC::SignedLessThan, index, size);
    builder.ins().brif(more, body, &[], done, &[]);
    builder.switch_to_block(body);
    let base = builder.ins().load(
        pointer,
        flags,
        list,
        ListField::Pointer.offset(pointer) as i32,
    );
    let offset = builder.ins().imul_imm_s(index, i64::from(stride));
    let address = builder.ins().iadd(base, offset);
    ElementLoop {
        header,
        done,
        index,
        address,
    }
}

/// Ends the loop `each`, continuing after it.
pub(crate) fn end_element_loop(builder: &mut FunctionBuilder<'_>, each: ElementLoop) {
    let next = builder.ins().iadd_imm_s(each.index, 1);
    builder.ins().jump(each.header, &[next.into()]);
    builder.switch_to_block(each.done);
}

/// Drops each element of the `List<element>` at `list` in index order, with the element's drop
/// glue, when it owns storage: what dropping and clearing a list do (D15 of `collections`).
pub(crate) fn drop_list_elements<M: Module>(
    context: &mut UnitContext<'_, M>,
    builder: &mut FunctionBuilder<'_>,
    list: Value,
    element: &Type,
) -> Result<(), BackendError> {
    let Some(glue) = context.glue(GlueKind::Drop, element)? else {
        return Ok(());
    };
    let layout = context.layouts.layout(element).map_err(|construct| {
        BackendError::new(format!(
            "no layout for {}: {}",
            element,
            construct.description()
        ))
    })?;
    let each = begin_element_loop(builder, context.pointer, list, layout.size);
    let reference = context.glue_reference(glue, builder.func)?;
    builder.ins().call(reference, &[each.address]);
    end_element_loop(builder, each);
    Ok(())
}

/// The value of type `ty` at `address`, as a comparison reads it: a scalar is loaded, a value in
/// memory is its address.
pub(crate) fn element_value(
    builder: &mut FunctionBuilder<'_>,
    pointer: ir::Type,
    ty: &Type,
    address: Value,
) -> Compared {
    match representation(ty, pointer) {
        Some(Representation::Scalar(machine)) => Compared::Scalar(builder.ins().load(
            machine,
            MemFlagsData::trusted(),
            address,
            0,
        )),
        Some(Representation::Memory) => Compared::Memory(address),
        Some(Representation::Empty) | None => Compared::Empty,
    }
}

/// The trap that ends a block after a call that never returns; it is never reached.
const UNREACHABLE: TrapCode = match TrapCode::user(1) {
    Some(code) => code,
    None => panic!("1 is a user trap code"),
};

/// The address of a new allocation for the contents of a box, of `layout`, in the function
/// `builder` builds: a call of the runtime's allocator, which reports "out of memory" itself, or
/// for a zero-sized value the alignment itself, which is non-null, aligned and never read or
/// written (D3 of `heap-boxes`).
pub(crate) fn allocate_box<M: Module>(
    context: &mut UnitContext<'_, M>,
    builder: &mut FunctionBuilder<'_>,
    layout: &Layout,
) -> Result<Value, BackendError> {
    let pointer = context.pointer;
    let align = builder.ins().iconst(pointer, i64::from(layout.align));
    if layout.size == 0 {
        return Ok(align);
    }
    let size = builder.ins().iconst(pointer, i64::from(layout.size));
    let id = context.runtime_function("prism_rt_allocate")?;
    let function = context.module.declare_func_in_func(id, builder.func);
    let call = builder.ins().call(function, &[size, align]);
    Ok(builder.inst_results(call)[0])
}

/// The layout of the counted allocation of a share whose contents have `layout` (D5 of
/// `shared-references`): the count word, padded to the contents' alignment, then the contents.
/// Returns the offset of the contents, the allocation's size and its alignment.
fn share_allocation(layout: &Layout, pointer: ir::Type) -> (u32, u32, u32) {
    let word = pointer.bytes();
    let align = layout.align.max(word);
    let header = word.div_ceil(align) * align;
    (header, header + layout.size, align)
}

/// Allocates the counted allocation of a share whose contents have `layout`, its count 1, and
/// gives the address of its contents, which is the share's value: a share is read as a box is,
/// its count the word before its contents (D5 of `shared-references`).
pub(crate) fn allocate_share<M: Module>(
    context: &mut UnitContext<'_, M>,
    builder: &mut FunctionBuilder<'_>,
    layout: &Layout,
) -> Result<Value, BackendError> {
    let pointer = context.pointer;
    let (header, size, align) = share_allocation(layout, pointer);
    let size = builder.ins().iconst(pointer, i64::from(size));
    let align = builder.ins().iconst(pointer, i64::from(align));
    let id = context.runtime_function("prism_rt_allocate")?;
    let function = context.module.declare_func_in_func(id, builder.func);
    let call = builder.ins().call(function, &[size, align]);
    let base = builder.inst_results(call)[0];
    let shared = builder.ins().iadd_imm_s(base, i64::from(header));
    let one = builder.ins().iconst(pointer, 1);
    let flags = MemFlagsData::trusted();
    builder
        .ins()
        .store(flags, one, shared, -(pointer.bytes() as i32));
    Ok(shared)
}

/// Frees the counted allocation of the share whose contents, of `layout`, are at `shared`.
fn free_share<M: Module>(
    context: &mut UnitContext<'_, M>,
    builder: &mut FunctionBuilder<'_>,
    shared: Value,
    layout: &Layout,
) -> Result<(), BackendError> {
    let pointer = context.pointer;
    let (header, size, align) = share_allocation(layout, pointer);
    let base = builder.ins().iadd_imm_s(shared, -i64::from(header));
    let size = builder.ins().iconst(pointer, i64::from(size));
    let align = builder.ins().iconst(pointer, i64::from(align));
    let id = context.runtime_function("prism_rt_free")?;
    let function = context.module.declare_func_in_func(id, builder.func);
    builder.ins().call(function, &[base, size, align]);
    Ok(())
}

/// Frees the allocation at `address` of the contents of a box, of `layout`, unless the value is
/// zero-sized, which allocated nothing.
pub(crate) fn free_box<M: Module>(
    context: &mut UnitContext<'_, M>,
    builder: &mut FunctionBuilder<'_>,
    address: Value,
    layout: &Layout,
) -> Result<(), BackendError> {
    if layout.size == 0 {
        return Ok(());
    }
    let pointer = context.pointer;
    let size = builder.ins().iconst(pointer, i64::from(layout.size));
    let align = builder.ins().iconst(pointer, i64::from(layout.align));
    let id = context.runtime_function("prism_rt_free")?;
    let function = context.module.declare_func_in_func(id, builder.func);
    builder.ins().call(function, &[address, size, align]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::lower_source;
    use prism_typed_tree::NominalId;

    #[test]
    fn types_owning_storage() {
        let file = lower_source(
            "struct User { val name: String }\n\
             struct Point : Copy { val x: Int }\n\
             struct Line { val from: Point, val to: Point }\n\
             struct Team { val lead: User?, val size: Int }\n\
             enum Message { Text(String, Int), Empty }\n\
             enum Shape { Dot(Point), Empty }\n",
        );
        let types = &file.types;
        let main = |name: &str| NominalId::new("main", name);
        for ty in [
            Type::String,
            Type::String.nullable(),
            Type::plain_struct(main("User")),
            Type::plain_struct(main("Team")),
            Type::plain_enum(main("Message")),
            Type::Heap(Box::new(Type::Int)),
        ] {
            assert!(owns_storage(&ty, types), "{} owns storage", ty);
        }
        for ty in [
            Type::Int,
            Type::Int.nullable(),
            Type::plain_struct(main("Point")),
            Type::plain_struct(main("Line")),
            Type::plain_enum(main("Shape")),
            Type::Reference {
                mutable: false,
                inner: Box::new(Type::String),
            },
        ] {
            assert!(!owns_storage(&ty, types), "{} owns nothing", ty);
        }
    }

    #[test]
    fn glue_symbols_qualify_every_type() {
        let user = Type::plain_struct(NominalId::new("lib/user", "User"));
        assert_eq!(
            glue_symbol("app/main", GlueKind::Drop, &user),
            "app/main#drop(lib/user::User)"
        );
        let pair = Type::Struct {
            id: NominalId::new("main", "Pair"),
            arguments: vec![user.clone().nullable(), Type::String],
        };
        assert_eq!(
            glue_symbol("main", GlueKind::Clone, &pair),
            "main#clone(main::Pair<lib/user::User?, String>)"
        );
        assert_eq!(
            glue_symbol("main", GlueKind::Drop, &Type::String.nullable()),
            "main#drop(String?)"
        );
        let expr = Type::plain_enum(NominalId::new("main", "Expr"));
        assert_eq!(
            glue_symbol("main", GlueKind::Drop, &Type::Heap(Box::new(expr.clone()))),
            "main#drop(Heap<main::Expr>)"
        );
        assert_eq!(
            glue_symbol("main", GlueKind::Equals, &expr),
            "main#equals(main::Expr)"
        );
        // Lists (D15 of `collections`).
        let users = Type::List(Box::new(user));
        assert_eq!(
            glue_symbol("main", GlueKind::Drop, &users),
            "main#drop(List<lib/user::User>)"
        );
        assert_eq!(
            glue_symbol("main", GlueKind::IndexOf, &users),
            "main#indexOf(List<lib/user::User>)"
        );
        // A list owns its buffer whatever its elements are.
        assert!(owns_storage(
            &Type::List(Box::new(Type::Int)),
            &TypeTable::new()
        ));
    }
}
