//! Lowering one body of elaborated MIR to Cranelift IR (D6 to D11 and D18 of `codegen-core`, D9
//! to D17 of `codegen-aggregates`).
//!
//! A scalar local is a Cranelift variable, from which Cranelift builds SSA, unless it is
//! borrowed, in which case it lives in a stack slot. A struct, an enum or a nullable with a tag
//! lives in memory: a stack slot sized by its layout, or, for an argument and for the result, the
//! memory whose address the caller passed (D9, D10). `Unit` and `Nothing` have no storage.
//! Reading a place in memory yields its address, and writing one copies its bytes (D12);
//! aggregates, nullables, discriminants and `==` over them are expanded inline over their
//! layouts (D11, D13). Operators check `Int` overflow and division by zero in cold blocks that
//! call `prism_rt_panic` at the operator's span (D10 of `codegen-core`); `Double` follows IEEE
//! 754, its `%` calling the runtime (D11). Every call of a generated function loads its target
//! from its slot of the function table (D4), and a read of a top-level value calls its accessor
//! the same way, panicking on the null pointer of a value read during its own initialization
//! (D18). Each body starts by comparing the stack pointer with the runtime's stack limit, raising
//! "stack overflow" below it (D27). A drop of a value that owns storage, and a clone of one, call
//! its type's glue directly ([`crate::glue`], D9 and D10 of `runtime-strings-and-drops`); a drop
//! of any other value does nothing (D14 of `codegen-aggregates`), and its clone is a copy. Strings
//! are built inline from literals and otherwise by the runtime's string functions (D7).
//!
//! A function value is a reference to a closure object (D1 of `shared-function-values`): the
//! header of every object, then the closure's captures. A closure's code receives the
//! reference after the result address (D4 of `closures`), and reaches a borrowed capture
//! through the object's word for it, the address of the captured place, so it reads and writes
//! the captured variable itself (D5). A closure that captures nothing is a static object of
//! the unit; one that borrows is built in a stack slot of the building function, one per
//! closure body, with a count word that says so; one that owns its captures is allocated, or
//! built in a stack slot when the composition decides whether to keep it (D2). Every local a
//! closure captures lives in memory. A call of a function value loads the descriptor from the
//! object's header, the slot address from the descriptor and the code from the slot, and calls
//! it with the reference (D6).

use crate::equality::{Compared, Comparison};
use crate::error::BackendError;
use crate::glue::{allocate_box, free_box, Glue, GlueKind};
use crate::layout::{EnvironmentKind, EnvironmentLayout, Layout, Member, Shape};
use crate::representation::{
    function_value_signature, is_pointer, machine_type, representation, signature, Representation,
    INT,
};
use crate::symbols::{accessor_symbol, callee_symbol};
use crate::unit::{data_global, DescriptorEntries, UnitContext};
use crate::variables::shared_variables;
use cranelift_codegen::ir::{
    self,
    condcodes::{FloatCC, IntCC},
    types, Block, Function, InstBuilder, MemFlagsData, StackSlotData, StackSlotKind, TrapCode,
    Value,
};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch, Variable};
use cranelift_module::{DataId, FuncId, Module};
use prism_ast::Span;
use prism_mir::{
    AggregateKind, BasicBlock, Body, BodyId, Callee, Capture, Constant, LocalId, LocalKind,
    Operand, Place, Projection, Rvalue, StatementKind, TemplatePart, TerminatorKind,
};
use prism_runtime::{
    PanicKind, TEMPLATE_BOOL, TEMPLATE_CHAR, TEMPLATE_DOUBLE, TEMPLATE_FLOAT, TEMPLATE_INT,
    TEMPLATE_STRING, TEMPLATE_TEXT,
};
use prism_typed_tree::{BinaryOperator, BuiltinFunction, DeclarationPath, Type, UnaryOperator};
use std::collections::HashMap;
use std::rc::Rc;

mod array_lists;
mod dispatch;
mod words;

/// The trap that ends a block after a call that never returns; it is never reached.
const UNREACHABLE: TrapCode = match TrapCode::user(1) {
    Some(code) => code,
    None => panic!("1 is a user trap code"),
};

/// Where a local lives.
#[derive(Debug, Clone, Copy)]
enum Storage {
    /// `Unit`, `Nothing`, or a type no use of which reaches the backend.
    Empty,
    Variable(Variable),
    /// A scalar temporary assigned once and used only after that, in the block that assigns
    /// it: its value is kept as is, with no variable for Cranelift's SSA construction to track.
    Value(LocalId),
    /// A value in memory, or a borrowed scalar.
    Slot(ir::StackSlot),
    /// Memory whose address the function received: an argument in memory, or the result.
    Address(Value),
    /// The captured place whose address is word `index` of a closure's environment (D5 of
    /// `closures`).
    Capture(usize),
}

/// A value of some MIR type, lowered.
#[derive(Debug, Clone, Copy)]
enum Lowered {
    Empty,
    Scalar(Value),
    /// A value in memory, at the address: what reading a place in memory gives.
    Memory(Value),
}

impl Lowered {
    /// The value as [`crate::equality`] compares it.
    fn compared(self) -> Compared {
        match self {
            Lowered::Empty => Compared::Empty,
            Lowered::Scalar(value) => Compared::Scalar(value),
            Lowered::Memory(address) => Compared::Memory(address),
        }
    }

    fn scalar(self) -> Result<Value, BackendError> {
        match self {
            Lowered::Scalar(value) => Ok(value),
            other => Err(BackendError::new(format!(
                "expected a scalar value, found {:?}",
                other
            ))),
        }
    }
}

/// Where a place is.
#[derive(Debug, Clone, Copy)]
enum Location {
    Empty,
    Variable(Variable),
    /// A local of [`Storage::Value`].
    Value(LocalId),
    /// In memory, at the address.
    Memory(Value),
}

/// Whether two places may share bytes: when they have one root local, or either is reached
/// through a dereference (D12 of `codegen-aggregates`).
fn may_overlap(a: &Place, b: &Place) -> bool {
    let indirect = |place: &Place| place.projections.contains(&Projection::Deref);
    a.local == b.local || indirect(a) || indirect(b)
}

/// The flags of a load or store of a scalar at its natural alignment, which every field, payload
/// and tag has.
fn aligned() -> MemFlagsData {
    MemFlagsData::trusted()
}

/// The lowering of one body into one function.
pub(crate) struct BodyLowering<'a, 'm, M: Module> {
    context: &'a mut UnitContext<'m, M>,
    body_id: BodyId,
    body: &'a Body,
    builder: FunctionBuilder<'a>,
    blocks: Vec<Block>,
    /// The MIR blocks lowered into their predecessor's Cranelift block, after it: each is the
    /// only successor of its only predecessor, through a `Goto`, a `Call` or a `Drop`.
    continued: Vec<bool>,
    /// The block a terminator just continued into, lowered next in the same Cranelift block.
    continuation: Option<prism_mir::BlockId>,
    locals: Vec<Storage>,
    /// The value of each local of [`Storage::Value`], once assigned.
    values: Vec<Option<Value>>,
    /// The temporaries that can be of [`Storage::Value`] ([`scan_runs`]).
    block_local: Vec<bool>,
    /// The locals read more than [`LONG_LIVED_RUN_SPAN`] blocks after their last write within one
    /// straight-line run ([`scan_runs`]): guaranteed long-lived in [`shared_variables`], so
    /// counted ones go straight to a stack slot without entering it.
    long_lived_in_run: Vec<bool>,
    /// The locals whose address is taken, indexed by local index.
    borrowed: Vec<bool>,
    runtime: HashMap<&'static str, ir::FuncRef>,
    /// The glue functions the function calls.
    glue: HashMap<Glue, ir::FuncRef>,
    /// The global value of each data object the function addresses.
    globals: HashMap<DataId, ir::GlobalValue>,
    /// The functions comparisons call: the runtime's string equality and equality glue.
    compared_functions: HashMap<FuncId, ir::FuncRef>,
    /// The releases and word identities lowered in line so far ([`IN_LINE_JOINS`]).
    in_line_joins: usize,
    /// A closure body's environment address, which its code receives (D4 of `closures`): the
    /// reference of the closure object the body was called through.
    environment: Option<Value>,
    /// A closure body's environment layout: where each capture is (D8 of `escaping-closures`).
    environment_layout: Option<Rc<EnvironmentLayout>>,
    /// The environment slot of each closure body this body builds a value of, with captures
    /// (D5 of `closures`).
    environments: HashMap<BodyId, ir::StackSlot>,
    /// The span of the statement, terminator or operand being lowered, where a list's bounds
    /// check reports an index out of range (D8 of `collections`).
    span: Span,
    /// The frame words through which a bounds check passes the index and the size to its cold
    /// block, created on first use ([`BodyLowering::fail_if`]).
    failure_words: Option<ir::StackSlot>,
    /// The blocks whose first statements, the write of a replaced value after the error
    /// blocks it raises to, were lowered with the drop of the old value before it
    /// ([`BodyLowering::replace`]), with how many statements that took.
    replaced: HashMap<prism_mir::BlockId, usize>,
    /// The count pass's decisions for the body (`prism_mir::counts::body_counts_in`, D2 and R3 of
    /// `count-optimizer`, D2 and D3 of `shared-function-values`), read in place without copying
    /// the body: a share into a lent local is an uncounted copy, a share handed on by R3 is a
    /// move, a drop of a lent local or a skipped R3 drop does nothing, and `closure_locals`
    /// classifies every single-write frame or static closure local.
    counts: prism_mir::counts::BodyCounts,
    /// Which parameters the callee of the call being lowered owns (D3 of `count-optimizer`).
    owned_parameters: prism_mir::OwnedParameters,
    /// The places the call being lowered lends from: what the caller holds across the call
    /// and releases once it returned (D4 of `count-optimizer`).
    held: Vec<Place>,
    /// The MIR blocks no path from `bb0` reaches: never lowered.
    unreached: Vec<bool>,
    /// The cold blocks of inline checks that raise, filled once the body is lowered so that
    /// their code and data come after the normal path's.
    deferred_raises: Vec<DeferredRaise>,
    /// Each local's record in the shadow frame, if it has one ([`crate::shadow`]).
    records: Vec<Option<usize>>,
    /// The body's shadow frame, once planned.
    shadow: Option<ShadowSlot>,
    /// The block every `Return` of a body that links its frame at entry jumps to, which
    /// unlinks it and returns (D6 and D18 of `error-unwinding`).
    epilogue: Option<Block>,
    /// The destination of the call being lowered, whose record is set when it returns (D4 of
    /// `error-unwinding`).
    pending_destination: Option<Place>,
    /// The MIR block being lowered.
    current_block: prism_mir::BlockId,
    /// Whether the frame is being linked, the one place a frame linked only on the entry
    /// check's failing path is written.
    linking: bool,
    /// For each `ProtectedCall`'s `on_error` MIR block, the Cranelift block parameter holding
    /// the caught `ErrorWord` (`exceptions-surface`, D3).
    caught_errors: HashMap<prism_mir::BlockId, Value>,
}

/// The most records a frame clears with a store each when it links; more are cleared by a loop
/// (D18 of `error-unwinding`).
const ZEROED_BY_STORES: usize = 16;

/// The library file whose functions build the lists of vararg calls (D12 of
/// `kotlin-collections`).
const VARARG_LIST_MODULE: &str = "prism/collections/vararg_list";

/// A body's shadow frame (D2 and D6 of `error-unwinding`): its stack slot, holding the previous
/// frame, the table's address and the records, its static table, its number of records, and
/// whether it is linked only on the failing path of the entry check, for a body whose records
/// are its arguments and that has no raise site past its entry.
#[derive(Debug, Clone, Copy)]
struct ShadowSlot {
    slot: ir::StackSlot,
    table: DataId,
    count: usize,
    cold_only: bool,
}

/// A cold block that raises an inline check's error, filled after the body.
struct DeferredRaise {
    block: Block,
    kind: PanicKind,
    detail: String,
    span: Span,
}

/// How many words [`BodyLowering::fail_if`] carries to a cold block.
const FAILURE_WORDS: usize = 2;

impl<'a, 'm, M: Module> BodyLowering<'a, 'm, M> {
    /// Lowers `body` into `function`, whose signature is the body's.
    pub fn lower(
        context: &'a mut UnitContext<'m, M>,
        body_id: BodyId,
        body: &'a Body,
        counts: prism_mir::counts::BodyCounts,
        continued: Vec<bool>,
        function: &'a mut Function,
        builder_context: &'a mut FunctionBuilderContext,
    ) -> Result<(), BackendError> {
        let mut counts = counts;
        if context.file.phase == prism_mir::MirPhase::Counted {
            if counts.closure_locals.is_empty() {
                counts.closure_locals =
                    prism_mir::counts::classify_closure_locals(context.file, body);
            }
            if counts.borrowing_locals.is_empty() {
                counts.borrowing_locals = prism_mir::counts::borrowing_function_locals(
                    context.file,
                    body,
                    &counts.closure_locals,
                );
            }
            if counts.callee_hold_locals.is_empty() {
                counts.callee_hold_locals = prism_mir::counts::callee_hold_function_locals(body);
            }
        }
        let builder = FunctionBuilder::new(function, builder_context);
        let unreached = unreached_blocks(body);
        let (block_local, long_lived_in_run) =
            scan_runs(body, &continued, &unreached, &counts.skipped_drops);
        let mut lowering = BodyLowering {
            context,
            body_id,
            body,
            builder,
            blocks: Vec::new(),
            continued,
            continuation: None,
            locals: Vec::new(),
            values: vec![None; body.locals.len()],
            block_local,
            long_lived_in_run,
            borrowed: borrowed_locals(body),
            runtime: HashMap::new(),
            glue: HashMap::new(),
            globals: HashMap::new(),
            compared_functions: HashMap::new(),
            in_line_joins: 0,
            environment: None,
            environment_layout: None,
            environments: HashMap::new(),
            span: body.span,
            failure_words: None,
            replaced: HashMap::new(),
            counts,
            owned_parameters: prism_mir::OwnedParameters::None,
            held: Vec::new(),
            unreached,
            deferred_raises: Vec::new(),
            records: Vec::new(),
            shadow: None,
            epilogue: None,
            pending_destination: None,
            current_block: prism_mir::BlockId(0),
            linking: false,
            caught_errors: HashMap::new(),
        };
        lowering.lower_body()?;
        let config = lowering.context.module.target_config();
        lowering.builder.seal_all_blocks();
        lowering.builder.finalize(config);
        Ok(())
    }

    fn pointer(&self) -> ir::Type {
        self.context.pointer
    }

    /// Whether `operand` moves an owning framed closure local (`DescribedOwning`) out whole.
    fn owning_frame_move_local(&self, operand: &Operand) -> Option<LocalId> {
        let Operand::Move(place, _) = operand else {
            return None;
        };
        let local = place.as_local()?;
        self.counts.is_owning_frame_closure(local).then_some(local)
    }

    fn types(&self) -> &prism_typed_tree::TypeTable {
        &self.context.file.types
    }

    fn representation(&self, ty: &Type) -> Option<Representation> {
        representation(ty, self.pointer())
    }

    /// Whether dropping a value of `ty` does something: a share, a string, an object, a word.
    fn counted(&self, ty: &Type) -> bool {
        crate::glue::needs_glue(GlueKind::Drop, ty, self.types())
    }

    fn is_memory(&self, ty: &Type) -> bool {
        self.representation(ty) == Some(Representation::Memory)
    }

    fn layout(&self, ty: &Type) -> Result<Rc<Layout>, BackendError> {
        self.context.layouts.layout(ty).map_err(|construct| {
            BackendError::new(format!("no layout for {}: {}", ty, construct.description()))
        })
    }

    fn lower_body(&mut self) -> Result<(), BackendError> {
        let entry = self.builder.create_block();
        self.builder.append_block_params_for_function_params(entry);
        self.builder.switch_to_block(entry);
        // The parameters are the result's address when it is in memory, then a closure's
        // environment, then the arguments in order, those without a representation left out
        // (D10, and D4 of `closures`).
        let parameters = self.builder.block_params(entry).to_vec();
        let mut parameters = parameters.into_iter();
        let mut next = || {
            parameters
                .next()
                .ok_or_else(|| BackendError::new("fewer parameters than arguments"))
        };
        let mut received = HashMap::new();
        if self.is_memory(self.body.return_type()) {
            received.insert(LocalId::RETURN, next()?);
        }
        if self.body.owner.is_closure() {
            // The closure object's reference: the address of its captures.
            self.environment = Some(next()?);
            self.environment_layout = Some(self.context.environment_layout(self.body_id)?);
        } else if self.body.owner.is_try() {
            // Flat stack-allocated pointer array `[&cap_0, ..., (&result_slot), (&return_slot)]`.
            self.environment = Some(next()?);
        }
        let mut scalars = Vec::new();
        for local in self.body.arguments() {
            match self.representation(&self.body.locals[local].ty) {
                Some(Representation::Memory) => {
                    received.insert(local, next()?);
                }
                Some(Representation::Scalar(_)) => scalars.push((local, next()?)),
                Some(Representation::Empty) | None => {}
            }
        }
        self.declare_locals(&received)?;
        for (local, value) in scalars {
            self.write_place(&Place::local(local), Lowered::Scalar(value), false)?;
        }
        // The shadow frame is linked, with the owned arguments recorded, before the entry
        // check, which may raise (D6 of `error-unwinding`).
        self.plan_shadow()?;
        if matches!(
            self.shadow,
            Some(ShadowSlot {
                cold_only: false,
                ..
            })
        ) {
            self.link_shadow()?;
        }
        self.check_stack()?;
        // The body's blocks are numbered after the entry's: Cranelift's SSA construction keeps,
        // for each variable, a map indexed by block up to the highest block it is read in, so
        // the arguments the entry's cold path records cost the body's blocks each if numbered
        // after them (quadratic in a body of many argument releases).
        self.blocks = self
            .body
            .blocks
            .iter()
            .map(|_| self.builder.create_block())
            .collect();
        let pointer = self.pointer();
        for (_, block) in self.body.blocks.iter() {
            if let TerminatorKind::ProtectedCall { on_error, .. } = &block.terminator.kind {
                let param = self
                    .builder
                    .append_block_param(self.blocks[on_error.0 as usize], pointer);
                self.caught_errors.insert(*on_error, param);
            }
        }
        // Each block's Cranelift block is sealed once the blocks that jump to it are lowered:
        // a variable read in a block left unsealed gets a parameter there until the end of
        // the body, and Cranelift removes those one at a time, each in time proportional to
        // the parameters behind it, quadratic in the variables a block reads from before it.
        let mut unlowered = unlowered_predecessors(self.body, &self.unreached);
        self.builder.ins().jump(self.blocks[0], &[]);
        self.seal_if_lowered(&mut unlowered, prism_mir::BlockId(0));
        // Each block that starts a Cranelift block, then the blocks it continues into: a
        // straight-line run of calls is one Cranelift block, so Cranelift's SSA construction
        // finds a variable's value without walking a chain of blocks.
        for (index, (_, block)) in self.body.blocks.iter().enumerate() {
            if self.continued[index] || self.unreached[index] {
                continue;
            }
            self.builder.switch_to_block(self.blocks[index]);
            self.lower_block(prism_mir::BlockId(index as u32), block)?;
            for successor in block.terminator.kind.successors() {
                self.seal_if_lowered(&mut unlowered, successor);
            }
            while let Some(next) = self.continuation.take() {
                let continued = &self.body.blocks[next];
                self.lower_block(next, continued)?;
                for successor in continued.terminator.kind.successors() {
                    self.seal_if_lowered(&mut unlowered, successor);
                }
            }
        }
        self.finish_deferred_raises()?;
        self.finish_epilogue()
    }

    /// Counts one lowered edge into `block`, and seals its Cranelift block when it was the
    /// last: no jump to it is emitted after that.
    fn seal_if_lowered(&mut self, unlowered: &mut [usize], block: prism_mir::BlockId) {
        let index = block.0 as usize;
        unlowered[index] -= 1;
        if unlowered[index] == 0 && !self.continued[index] {
            self.builder.seal_block(self.blocks[index]);
        }
    }

    /// Ends the current block by going to `target`: a jump, or nothing when `target` is
    /// lowered next in the same Cranelift block.
    fn go_to(&mut self, target: prism_mir::BlockId) {
        if self.continued[target.0 as usize] {
            self.continuation = Some(target);
        } else {
            self.builder.ins().jump(self.blocks[target.0 as usize], &[]);
        }
    }

    /// Gives each local its storage: the memory the caller passed for an argument or result in
    /// memory (`received`), a stack slot for any other value in memory, for a borrowed scalar
    /// and for a counted reference (a string, an object, a share, a word) live over more than a
    /// few blocks, otherwise a variable.
    fn declare_locals(&mut self, received: &HashMap<LocalId, Value>) -> Result<(), BackendError> {
        // The scalars held in variables share them when their live blocks never meet, except
        // the result and the arguments, which the entry writes ([`crate::variables`]).
        let long_lived_counted: Vec<bool> = self
            .body
            .locals
            .iter()
            .map(|(local, declaration)| {
                matches!(declaration.kind, LocalKind::User | LocalKind::Temporary)
                    && self.long_lived_in_run[local.0 as usize]
                    && self.counted(&declaration.ty)
            })
            .collect();
        let mut any_candidate = false;
        let candidates: Vec<Option<ir::Type>> = self
            .body
            .locals
            .iter()
            .map(
                |(local, declaration)| match self.representation(&declaration.ty) {
                    Some(Representation::Scalar(machine))
                        if matches!(declaration.kind, LocalKind::User | LocalKind::Temporary)
                            && !self.borrowed[local.0 as usize]
                            && !self.block_local[local.0 as usize]
                            && !long_lived_counted[local.0 as usize] =>
                    {
                        any_candidate = true;
                        Some(machine)
                    }
                    _ => None,
                },
            )
            .collect();
        let counted: Vec<bool> = if any_candidate {
            self.body
                .locals
                .iter()
                .map(|(local, declaration)| {
                    candidates[local.0 as usize].is_some() && self.counted(&declaration.ty)
                })
                .collect()
        } else {
            vec![false; candidates.len()]
        };
        let (classes, shared) = if any_candidate {
            let variables =
                shared_variables(self.body, &candidates, &counted, &self.counts.skipped_drops);
            let shared: Vec<Variable> = variables
                .types
                .into_iter()
                .map(|machine| self.builder.declare_var(machine))
                .collect();
            (variables.classes, shared)
        } else {
            (vec![None; candidates.len()], Vec::new())
        };
        for (local, declaration) in self.body.locals.iter() {
            if let Some(class) = classes[local.0 as usize] {
                self.locals.push(Storage::Variable(shared[class]));
                continue;
            }
            let storage = match self.representation(&declaration.ty) {
                None | Some(Representation::Empty) => Storage::Empty,
                // Capture locals follow the arguments, in capture order.
                Some(_) if declaration.kind == LocalKind::Capture => {
                    Storage::Capture(local.0 as usize - 1 - self.body.argument_count)
                }
                Some(Representation::Memory) => match received.get(&local) {
                    Some(address) => Storage::Address(*address),
                    None => {
                        let layout = self.layout(&declaration.ty)?;
                        Storage::Slot(self.slot(&layout))
                    }
                },
                // A drop flag lives in memory: it is live from its value's initialization to
                // the end of its scope, and a variable live across many branches would make
                // Cranelift's SSA construction visit every merge once per flag.
                Some(Representation::Scalar(_))
                    if self.borrowed[local.0 as usize]
                        || counted[local.0 as usize]
                        || long_lived_counted[local.0 as usize]
                        || declaration.kind == LocalKind::DropFlag
                        || declaration.kind == LocalKind::AccessRecord =>
                {
                    let layout = self.layout(&declaration.ty)?;
                    Storage::Slot(self.slot(&layout))
                }
                Some(Representation::Scalar(_)) if self.block_local[local.0 as usize] => {
                    Storage::Value(local)
                }
                Some(Representation::Scalar(machine)) => {
                    Storage::Variable(self.builder.declare_var(machine))
                }
            };
            self.locals.push(storage);
        }
        Ok(())
    }

    /// A new stack slot for a value of `layout`.
    fn slot(&mut self, layout: &Layout) -> ir::StackSlot {
        self.builder.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            layout.storage_size(),
            layout.align.trailing_zeros() as u8,
        ))
    }

    /// The address of a new stack slot for a value of `ty`.
    fn temporary(&mut self, ty: &Type) -> Result<Value, BackendError> {
        let layout = self.layout(ty)?;
        let slot = self.slot(&layout);
        let pointer = self.pointer();
        Ok(self.builder.ins().stack_addr(pointer, slot, 0))
    }

    fn lower_block(
        &mut self,
        id: prism_mir::BlockId,
        block: &BasicBlock,
    ) -> Result<(), BackendError> {
        let skipped = self.replaced.remove(&id).unwrap_or(0);
        self.current_block = id;
        for statement in &block.statements[skipped..] {
            self.span = statement.span;
            match &statement.kind {
                // `TryResult`: the outlined `try` body already wrote the value directly into this
                // frame slot via `WriteOut`; only record ownership in our shadow frame (zero copy).
                StatementKind::Assign(place, rvalue) if matches!(**rvalue, Rvalue::TryResult) => {
                    if self.shadow.is_some() && crate::shadow::owned_local(place).is_some() {
                        self.set_record(place)?;
                    }
                }
                // A share or move into a lent local is an uncounted copy (D2 of `count-optimizer`).
                StatementKind::Assign(place, rvalue)
                    if place.as_local().is_some_and(|local| self.is_lent(local)) =>
                {
                    let uncounted = match &**rvalue {
                        Rvalue::Share(shared) => {
                            Some(Rvalue::Use(Operand::Copy(shared.clone(), statement.span)))
                        }
                        Rvalue::Use(Operand::Move(moved, read)) => {
                            Some(Rvalue::Use(Operand::Copy(moved.clone(), *read)))
                        }
                        Rvalue::Subtype(Operand::Move(moved, read)) => {
                            Some(Rvalue::Subtype(Operand::Copy(moved.clone(), *read)))
                        }
                        Rvalue::Box(Operand::Move(moved, read)) => {
                            Some(Rvalue::Box(Operand::Copy(moved.clone(), *read)))
                        }
                        Rvalue::WrapNullable(Operand::Move(moved, read)) => {
                            Some(Rvalue::WrapNullable(Operand::Copy(moved.clone(), *read)))
                        }
                        _ => None,
                    };
                    let rvalue = uncounted.as_ref().unwrap_or(rvalue);
                    self.assign_recorded(place, rvalue, statement.span)?
                }
                // A share handed on at its source's last use is a move (R3 of `count-optimizer`).
                StatementKind::Assign(place, rvalue)
                    if matches!(**rvalue, Rvalue::Share(_))
                        && place
                            .as_local()
                            .is_some_and(|local| self.counts.is_handed_share(local)) =>
                {
                    let Rvalue::Share(shared) = &**rvalue else {
                        unreachable!("matched above")
                    };
                    let moved = Rvalue::Use(Operand::Move(shared.clone(), statement.span));
                    self.assign_recorded(place, &moved, statement.span)?
                }
                StatementKind::Assign(place, rvalue) => {
                    self.assign_recorded(place, rvalue, statement.span)?
                }
                // Storage markers and reads only matter to the borrow checker, and composed MIR
                // keeps shares through composer operations.
                StatementKind::StorageLive(_)
                | StatementKind::StorageDead(_)
                | StatementKind::Read(_)
                | StatementKind::KeepShare(_) => {}
                // A read of a checked property tests its storage (D13 of `classes`): `null`
                // there is the uninitialized-property error, raised in a cold block.
                StatementKind::CheckInitialized {
                    place,
                    property,
                    class,
                } => {
                    let tag = self.discriminant(place)?;
                    let absent = self.builder.ins().icmp_imm_s(IntCC::Equal, tag, 0);
                    let detail = format!(
                        "'{}' of {} was read before it was initialized",
                        property, class
                    );
                    self.check(
                        absent,
                        PanicKind::UninitializedProperty,
                        &detail,
                        statement.span,
                    )?;
                }
                StatementKind::BeginAccess {
                    place,
                    exclusive,
                    record,
                    ..
                } => self.begin_access(place, *exclusive, *record, statement.span)?,
                StatementKind::AccessDepth { record, .. } => {
                    let depth = self.call_runtime("prism_rt_access_depth", &[])?[0];
                    self.write_place(&Place::local(*record), Lowered::Scalar(depth), false)?;
                    self.set_record(&Place::local(*record))?;
                }
                StatementKind::EndAccesses {
                    start,
                    end,
                    handed_over,
                } => {
                    // Accesses handed over with a returned borrow stay held for the caller
                    // (D5 of `mutable-fields-through-references`).
                    if !*handed_over {
                        let first = self.read_place(&Place::local(*start))?.scalar()?;
                        match end {
                            // A call that left nothing held, the usual case, calls nothing.
                            Some(end) => {
                                let last = self.read_place(&Place::local(*end))?.scalar()?;
                                let left =
                                    self.builder.ins().icmp(IntCC::SignedLessThan, first, last);
                                let ending = self.builder.create_block();
                                let next = self.builder.create_block();
                                self.builder.ins().brif(left, ending, &[], next, &[]);
                                self.builder.switch_to_block(ending);
                                self.call_runtime("prism_rt_access_end", &[first, last])?;
                                self.builder.ins().jump(next, &[]);
                                self.builder.switch_to_block(next);
                            }
                            None => {
                                let last = self.builder.ins().iadd_imm_s(first, 1);
                                self.call_runtime("prism_rt_access_end", &[first, last])?;
                            }
                        }
                    }
                }
                // Composed MIR has no region marker (D19 of `compose-transform`).
                StatementKind::GroupStart(_) | StatementKind::GroupEnd(_) => {
                    return Err(BackendError::new(
                        "a region marker reached the backend: the body was not composed",
                    ))
                }
                // Each listed part is moved into its target: a move is a byte copy, and the
                // source is never read again (D17 of `payload-patterns`).
                StatementKind::Destructure {
                    source,
                    variant,
                    parts,
                } => {
                    for (index, target) in parts {
                        let projection = match variant {
                            Some(variant) => Projection::VariantField {
                                variant: *variant,
                                field: *index,
                            },
                            None => Projection::Field(*index),
                        };
                        let part = Place::local(*source).project(projection);
                        let rvalue = Rvalue::Use(Operand::Move(part, statement.span));
                        self.assign(&Place::local(*target), &rvalue, statement.span)?;
                        self.set_record(&Place::local(*target))?;
                    }
                    // The parts are the targets' now.
                    self.clear_record(*source)?;
                }
                StatementKind::WriteOut { slot, value } => {
                    let environment = self
                        .environment
                        .ok_or_else(|| BackendError::new("write_out outside a try body"))?;
                    let pointer = self.pointer();
                    let word_index = match slot {
                        prism_mir::TryOutSlot::Result => self.body.capture_count,
                        prism_mir::TryOutSlot::Return => {
                            self.body.capture_count
                                + usize::from(self.body.try_result_type.is_some())
                        }
                    };
                    let offset = (word_index * pointer.bytes() as usize) as i32;
                    let out_ptr = self
                        .builder
                        .ins()
                        .load(pointer, aligned(), environment, offset);
                    let ty = match slot {
                        prism_mir::TryOutSlot::Result => self.body.try_result_type.clone(),
                        prism_mir::TryOutSlot::Return => self.body.try_return_type.clone(),
                    }
                    .ok_or_else(|| BackendError::new("write_out to absent slot"))?;
                    let lowered = self.operand(value, statement.span)?;
                    self.write_location(Location::Memory(out_ptr), &ty, lowered, false)?;
                    self.clear_moved_operands(std::slice::from_ref(value))?;
                }
            }
        }
        self.span = block.terminator.span;
        self.terminator(&block.terminator.kind, block.terminator.span)
    }

    /// Begins an access to the memory of `place` (D8 of `mutable-fields-through-references`):
    /// a runtime call with its address, its size and the holes table of its type, whose failure is the located runtime error
    /// `field accessed while borrowed`, and whose position goes to `record`.
    fn begin_access(
        &mut self,
        place: &Place,
        exclusive: bool,
        record: LocalId,
        span: Span,
    ) -> Result<(), BackendError> {
        let ty = place.ty(self.body, self.types());
        let size = self.layout(&ty)?.size;
        let address = self.address(place)?;
        let pointer = self.pointer();
        let size = self.builder.ins().iconst(pointer, i64::from(size));
        let exclusive = self
            .builder
            .ins()
            .iconst(types::I8, i64::from(u8::from(exclusive)));
        let holes = match self.context.access_holes(&ty)? {
            Some(table) => self.data(table),
            None => self.builder.ins().iconst(pointer, 0),
        };
        let position =
            self.call_runtime("prism_rt_access_begin", &[address, size, exclusive, holes])?[0];
        let failed = self
            .builder
            .ins()
            .icmp_imm_s(IntCC::SignedLessThan, position, 0);
        self.check(failed, PanicKind::FieldAccessedWhileBorrowed, "", span)?;
        self.write_place(&Place::local(record), Lowered::Scalar(position), false)?;
        self.set_record(&Place::local(record))?;
        Ok(())
    }

    /// Lowers the drop of `place`, of type `ty`, that the write of a new value at the start of
    /// `target` follows, as a replacement, when `place` is reached through a reference: the old
    /// value is moved to the stack, the new one written, then the old one dropped. A drop hook
    /// that reaches the place through another reference (a top-level value) then sees the new
    /// value, never one being freed (D3 of `mutable-fields-through-references`). Returns
    /// whether it did.
    fn replace(
        &mut self,
        place: &Place,
        ty: &Type,
        target: prism_mir::BlockId,
    ) -> Result<bool, BackendError> {
        // Only a write the drop alone leads to: no other path reaches it without the drop.
        if !place.projections.contains(&Projection::Deref)
            || !self.continued[target.0 as usize]
            || self.context.glue(GlueKind::Drop, ty)?.is_none()
        {
            return Ok(false);
        }
        let statements = &self.body.blocks[target].statements;
        let Some(statement) = statements.first() else {
            return Ok(false);
        };
        let StatementKind::Assign(written, rvalue) = &statement.kind else {
            return Ok(false);
        };
        if written != place {
            return Ok(false);
        }
        let (Location::Memory(address), holder) = self.location_with_holder(place)? else {
            return Ok(false);
        };
        let old = self.read_location(Location::Memory(address), ty)?;
        let skipped = 1;
        // A replaced share, string or array is one reference (or `null`), kept in a variable
        // and given up after the write.
        if let (Some(nullable), Lowered::Scalar(shared)) = (counted_pointer(ty), old) {
            self.span = statement.span;
            self.assign_recorded(written, rvalue, statement.span)?;
            if let Some(holder) = holder {
                self.release_class_function_property(shared, holder, nullable)?;
            } else {
                self.release_counted(shared, nullable)?;
            }
            self.replaced.insert(target, skipped);
            return Ok(true);
        }
        // A replaced word is kept in a variable and released after the write, like a share.
        if let (true, Lowered::Scalar(word)) = (ty.is_word(), old) {
            self.span = statement.span;
            self.assign_recorded(written, rvalue, statement.span)?;
            self.release_word(word)?;
            self.replaced.insert(target, skipped);
            return Ok(true);
        }
        let temporary = self.temporary(ty)?;
        self.write_location(Location::Memory(temporary), ty, old, false)?;
        self.span = statement.span;
        self.assign_recorded(written, rvalue, statement.span)?;
        self.call_glue(GlueKind::Drop, ty, &[temporary])?;
        self.replaced.insert(target, skipped);
        Ok(true)
    }

    /// Whether one more branch may be lowered in line in this body ([`IN_LINE_JOINS`]), counting
    /// it.
    pub(super) fn take_in_line_join(&mut self) -> bool {
        self.in_line_joins += 1;
        self.in_line_joins <= IN_LINE_JOINS
    }

    /// Gives up the counted reference `reference` ([`counted_pointer`]), in line while another
    /// reference keeps its object; when `nullable`, `null` owns nothing and is skipped.
    fn release_counted(&mut self, reference: Value, nullable: bool) -> Result<(), BackendError> {
        if !nullable {
            return self.release_object_in_line(reference);
        }
        // Past the body's joins, one call that tests for `null` as a word's release does.
        if !self.take_in_line_join() {
            self.call_runtime("prism_rt_word_release", &[reference])?;
            return Ok(());
        }
        let release = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.ins().brif(reference, release, &[], done, &[]);
        self.builder.seal_block(release);
        self.builder.switch_to_block(release);
        self.release_object_in_line(reference)?;
        self.builder.ins().jump(done, &[]);
        self.builder.seal_block(done);
        self.builder.switch_to_block(done);
        Ok(())
    }

    /// Adjusts `holder`'s count after storing a function value `reference` (or `null` when
    /// `nullable`) directly into a function-typed property of `holder` (D11 of
    /// `shared-function-values`): on the common path (non-part closure), costs one load and one
    /// bit test (`PART_FLAG`); when `PART_FLAG` is set, calls
    /// `prism_rt_part_closure_store_to_owner(reference, holder)` on a cold block.
    fn adjust_part_closure_store(
        &mut self,
        reference: Value,
        holder: Value,
        nullable: bool,
    ) -> Result<(), BackendError> {
        if !self.take_in_line_join() {
            self.call_runtime(crate::glue::STORE_PART_TO_OWNER, &[reference, holder])?;
            return Ok(());
        }
        let done = self.builder.create_block();
        if nullable {
            let present = self.builder.create_block();
            self.builder.ins().brif(reference, present, &[], done, &[]);
            self.builder.seal_block(present);
            self.builder.switch_to_block(present);
        }
        let flags = MemFlagsData::trusted();
        let offset = -(prism_runtime::HEADER_SIZE as i32);
        let count = self
            .builder
            .ins()
            .load(types::I64, flags, reference, offset);
        let is_part = self
            .builder
            .ins()
            .band_imm_s(count, prism_runtime::PART_FLAG as i64);
        let adjust = self.builder.create_block();
        self.builder.set_cold_block(adjust);
        self.builder.ins().brif(is_part, adjust, &[], done, &[]);
        self.builder.seal_block(adjust);
        self.builder.switch_to_block(adjust);
        self.call_runtime(crate::glue::STORE_PART_TO_OWNER, &[reference, holder])?;
        self.builder.ins().jump(done, &[]);
        self.builder.seal_block(done);
        self.builder.switch_to_block(done);
        Ok(())
    }

    /// Releases a function value `reference` (or `null` when `nullable`) that was held directly
    /// in a function-typed property of `holder` (D11 of `shared-function-values`): decrements in
    /// line when the object is a non-part closure with count >= 2, and otherwise calls
    /// `prism_rt_part_closure_release_from_owner(reference, holder)`.
    fn release_class_function_property(
        &mut self,
        reference: Value,
        holder: Value,
        nullable: bool,
    ) -> Result<(), BackendError> {
        if !nullable {
            return self.release_object_in_line_calling(
                reference,
                crate::glue::RELEASE_PART_FROM_OWNER,
                &[reference, holder],
            );
        }
        if !self.take_in_line_join() {
            self.call_runtime(crate::glue::RELEASE_PART_FROM_OWNER, &[reference, holder])?;
            return Ok(());
        }
        let release = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.ins().brif(reference, release, &[], done, &[]);
        self.builder.seal_block(release);
        self.builder.switch_to_block(release);
        self.release_object_in_line_calling(
            reference,
            crate::glue::RELEASE_PART_FROM_OWNER,
            &[reference, holder],
        )?;
        self.builder.ins().jump(done, &[]);
        self.builder.seal_block(done);
        self.builder.switch_to_block(done);
        Ok(())
    }

    // Shadow frames (D2 to D6 of `error-unwinding`).

    /// Plans the body's records ([`crate::shadow`]): an owned argument whose type has drop
    /// glue; a user local, a temporary or the result whose type has drop glue and that crosses
    /// a raise site, unless the composition keeps it in place (a framed closure) or it is a
    /// capture; an access record in a body with a raise site. The table lists them by
    /// descending scope rank, the order a `return` drops them (D5).
    /// Whether `local` is lent: by the count pass's decision, or by the body's own set when it
    /// was counted already (a file of counted MIR).
    fn is_lent(&self, local: LocalId) -> bool {
        self.counts.is_lent(local) || self.body.is_lent(local)
    }

    fn plan_shadow(&mut self) -> Result<(), BackendError> {
        let file = self.context.file;
        let external_raises = |path: &DeclarationPath| {
            crate::externals::entry_point(&path.name).is_some_and(|entry| entry.raises)
        };
        let raises = crate::shadow::body_raises(self.body, &file.types, &external_raises);
        let crossing = if raises {
            crate::shadow::crossing_locals(
                self.body,
                &file.types,
                &self.continued,
                &self.counts,
                &external_raises,
            )
        } else {
            vec![false; self.body.locals.len()]
        };
        let mut planned: Vec<(u32, LocalId, crate::shadow::TableEntry)> = Vec::new();
        for (local, declaration) in self.body.locals.iter() {
            let storage = self.locals[local.0 as usize];
            if declaration.kind == LocalKind::AccessRecord {
                if raises && matches!(storage, Storage::Slot(_)) {
                    planned.push((
                        declaration.scope_rank,
                        local,
                        crate::shadow::TableEntry {
                            glue: None,
                            kind: crate::shadow::RecordKind::Access,
                        },
                    ));
                }
                continue;
            }
            // A lent local holds no count to release (D7 of `count-optimizer`).
            let wanted = match declaration.kind {
                _ if self.is_lent(local) => false,
                LocalKind::Argument => true,
                LocalKind::Return | LocalKind::User | LocalKind::Temporary => {
                    crossing[local.0 as usize]
                }
                _ => false,
            };
            // A closure local that owns nothing (static, borrowing, or unowning framed) needs
            // no record; an owning framed closure discards its captures when an error unwinds
            // its frame (D2 and D10 of `shared-function-values`).
            let closure_kind = self.counts.closure_kind(local);
            if !wanted || closure_kind.is_unowning() {
                continue;
            }
            let kind = match storage {
                Storage::Variable(_) | Storage::Value(_) => crate::shadow::RecordKind::Inline,
                Storage::Slot(_) | Storage::Address(_) => crate::shadow::RecordKind::Address,
                Storage::Empty | Storage::Capture(_) => continue,
            };
            let glue = if closure_kind == prism_mir::counts::FrameClosureKind::DescribedOwning {
                Some(Glue::Runtime(crate::glue::DISCARD_CLOSURE_AT))
            } else {
                self.context.record_glue(&declaration.ty)?
            };
            let Some(glue) = glue else {
                continue;
            };
            planned.push((
                declaration.scope_rank,
                local,
                crate::shadow::TableEntry {
                    glue: Some(glue),
                    kind,
                },
            ));
        }
        if planned.is_empty() {
            return Ok(());
        }
        // Newest first: descending rank, and descending number among locals of one rank.
        planned.sort_by_key(|(rank, local, _)| std::cmp::Reverse((*rank, local.0)));
        self.records = vec![None; self.body.locals.len()];
        for (index, (_, local, _)) in planned.iter().enumerate() {
            self.records[local.0 as usize] = Some(index);
        }
        let entries: Vec<crate::shadow::TableEntry> =
            planned.iter().map(|(_, _, entry)| *entry).collect();
        let table = self.context.shadow_table(&entries)?;
        let pointer = self.pointer();
        let slot = self.builder.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            pointer.bytes() * (2 + entries.len() as u32),
            pointer.bytes().trailing_zeros() as u8,
        ));
        self.shadow = Some(ShadowSlot {
            slot,
            table,
            count: entries.len(),
            cold_only: !raises,
        });
        Ok(())
    }

    /// Links the shadow frame: the previous head and the table, the records cleared, those of
    /// the owned arguments set, then the frame as the head.
    fn link_shadow(&mut self) -> Result<(), BackendError> {
        let Some(shadow) = self.shadow else {
            return Ok(());
        };
        let pointer = self.pointer();
        let word = pointer.bytes() as i32;
        let head = self.context.shadow_head()?;
        let head = self.data(head);
        let previous = self.builder.ins().load(pointer, aligned(), head, 0);
        self.builder
            .ins()
            .stack_store(pointer, previous, shadow.slot, 0);
        let table = self.data(shadow.table);
        self.builder
            .ins()
            .stack_store(pointer, table, shadow.slot, word);
        let arguments: Vec<LocalId> = self.body.arguments().collect();
        if shadow.count > ZEROED_BY_STORES && !shadow.cold_only {
            // Many records are cleared by a loop, of a few instructions whatever their
            // number, then the owned arguments' set (D18).
            self.zero_records(shadow)?;
            self.linking = true;
            for local in arguments {
                self.set_record(&Place::local(local))?;
            }
            self.linking = false;
        } else {
            // The owned arguments' records are set, and only the others cleared (D18).
            self.linking = true;
            let mut set = Vec::new();
            for local in arguments {
                if let Some(offset) = self.set_record(&Place::local(local))? {
                    set.push(offset);
                }
            }
            self.linking = false;
            let zero = self.builder.ins().iconst(pointer, 0);
            for index in 0..shadow.count {
                let offset = word * (2 + index as i32);
                if !set.contains(&offset) {
                    self.builder
                        .ins()
                        .stack_store(pointer, zero, shadow.slot, offset);
                }
            }
        }
        let frame = self.builder.ins().stack_addr(pointer, shadow.slot, 0);
        self.builder.ins().store(aligned(), frame, head, 0);
        Ok(())
    }

    /// Clears every record of the frame `shadow` with a loop of word stores, which goes on in
    /// a block of its own.
    fn zero_records(&mut self, shadow: ShadowSlot) -> Result<(), BackendError> {
        let pointer = self.pointer();
        let word = i64::from(pointer.bytes());
        let first = self
            .builder
            .ins()
            .stack_addr(pointer, shadow.slot, (2 * word) as i32);
        let end = self
            .builder
            .ins()
            .iadd_imm_s(first, word * shadow.count as i64);
        let clearing = self.builder.create_block();
        let cleared = self.builder.create_block();
        self.builder.append_block_param(clearing, pointer);
        self.builder
            .ins()
            .jump(clearing, &[ir::BlockArg::Value(first)]);
        self.builder.switch_to_block(clearing);
        let at = self.builder.block_params(clearing)[0];
        let zero = self.builder.ins().iconst(pointer, 0);
        self.builder.ins().store(aligned(), zero, at, 0);
        let next = self.builder.ins().iadd_imm_s(at, word);
        let more = self.builder.ins().icmp(IntCC::UnsignedLessThan, next, end);
        self.builder
            .ins()
            .brif(more, clearing, &[ir::BlockArg::Value(next)], cleared, &[]);
        self.builder.switch_to_block(cleared);
        Ok(())
    }

    /// Makes the frame's previous head the head again.
    fn unlink_shadow(&mut self) -> Result<(), BackendError> {
        let Some(shadow) = self.shadow else {
            return Ok(());
        };
        let pointer = self.pointer();
        let previous = self
            .builder
            .ins()
            .stack_load(pointer, pointer, shadow.slot, 0);
        let head = self.context.shadow_head()?;
        let head = self.data(head);
        self.builder.ins().store(aligned(), previous, head, 0);
        Ok(())
    }

    /// The unlinking epilogue, which every `Return` of a frame linked at entry jumps to with
    /// the values it returns.
    fn finish_epilogue(&mut self) -> Result<(), BackendError> {
        let Some(epilogue) = self.epilogue else {
            return Ok(());
        };
        self.builder.switch_to_block(epilogue);
        self.unlink_shadow()?;
        let values = self.builder.block_params(epilogue).to_vec();
        self.builder.ins().return_(&values);
        Ok(())
    }

    /// The offset of the record of `local` in the frame, when it has one.
    fn record_offset(&self, local: LocalId) -> Option<(ir::StackSlot, i32)> {
        let shadow = self.shadow?;
        // A frame linked on the entry check's failing path only is written there alone: its
        // records hold nothing anywhere else.
        if shadow.cold_only && !self.linking {
            return None;
        }
        let index = self.records.get(local.0 as usize).copied().flatten()?;
        Some((
            shadow.slot,
            (self.pointer().bytes() as usize * (2 + index)) as i32,
        ))
    }

    /// Sets the record of the local `place` wrote whole: its address, or its value for a
    /// scalar. A write of a part, or through a reference, sets nothing (D4).
    fn set_record(&mut self, place: &Place) -> Result<Option<i32>, BackendError> {
        if !place.projections.is_empty() {
            return Ok(None);
        }
        let Some((slot, offset)) = self.record_offset(place.local) else {
            return Ok(None);
        };
        let pointer = self.pointer();
        let value = match self.locals[place.local.0 as usize] {
            Storage::Variable(variable) => self.builder.use_var(variable),
            Storage::Value(local) => match self.values[local.0 as usize] {
                Some(value) => value,
                None => return Ok(None),
            },
            Storage::Slot(local_slot) => self.builder.ins().stack_addr(pointer, local_slot, 0),
            Storage::Address(address) => address,
            Storage::Empty | Storage::Capture(_) => return Ok(None),
        };
        let value = match self.builder.func.dfg.value_type(value) {
            ty if ty.is_int() && ty.bits() < pointer.bits() => {
                self.builder.ins().uextend(pointer, value)
            }
            _ => value,
        };
        self.builder.ins().stack_store(pointer, value, slot, offset);
        Ok(Some(offset))
    }

    /// Clears the record of `local`, moved out of, taken apart or dropped.
    fn clear_record(&mut self, local: LocalId) -> Result<(), BackendError> {
        let Some((slot, offset)) = self.record_offset(local) else {
            return Ok(());
        };
        let pointer = self.pointer();
        let zero = self.builder.ins().iconst(pointer, 0);
        self.builder.ins().stack_store(pointer, zero, slot, offset);
        Ok(())
    }

    /// Clears the records of what the operands move out of: a move of a whole local, or of a
    /// part of one reached without a reference, which leaves the rest to leak on an error
    /// rather than be released twice.
    fn clear_moved_operands(&mut self, operands: &[Operand]) -> Result<(), BackendError> {
        if self.shadow.is_none() {
            return Ok(());
        }
        // For wide calls with many lent arguments (`arguments-clone`), avoid scanning `self.held`
        // once per operand (O(n²)) by indexing held locals in an FxHashSet.
        let held_locals = (self.held.len() > 8).then(|| {
            self.held
                .iter()
                .filter_map(crate::shadow::owned_local)
                .collect::<rustc_hash::FxHashSet<LocalId>>()
        });
        for operand in operands {
            if let Operand::Move(place, _) = operand {
                let Some(local) = crate::shadow::owned_local(place) else {
                    continue;
                };
                // What a call is lent stays the caller's, and recorded, until the call returned.
                let is_held = match &held_locals {
                    Some(set) => set.contains(&local),
                    None => self
                        .held
                        .iter()
                        .any(|held| crate::shadow::owned_local(held) == Some(local)),
                };
                if is_held {
                    continue;
                }
                self.clear_record(local)?;
            }
        }
        Ok(())
    }

    /// An assignment, then the records it changes: those of the locals its rvalue moves out of
    /// are cleared, so that an error while it evaluates finds them still recorded, and the one
    /// of the local it writes whole is set (D4).
    fn assign_recorded(
        &mut self,
        place: &Place,
        rvalue: &Rvalue,
        span: Span,
    ) -> Result<(), BackendError> {
        self.assign(place, rvalue, span)?;
        if self.shadow.is_some() {
            for moved in crate::shadow::moved_places(rvalue) {
                if let Some(local) = crate::shadow::owned_local(moved) {
                    self.clear_record(local)?;
                }
            }
            if crate::shadow::owned_local(place).is_some() {
                self.set_record(place)?;
            }
        }
        Ok(())
    }

    /// Whether the drop of `place`, a part of a local, is followed by the write that replaces
    /// it, with nothing between them: the record of the local stays set across the two, since
    /// the part holds a value again once the write is done (D4).
    fn replacement_follows(&self, place: &Place, target: prism_mir::BlockId) -> bool {
        if !self.continued[target.0 as usize] {
            return false;
        }
        self.body.blocks[target]
            .statements
            .first()
            .is_some_and(|statement| {
                matches!(&statement.kind, StatementKind::Assign(written, _) if *written == *place)
            })
    }

    // Places.

    fn location(&mut self, place: &Place) -> Result<Location, BackendError> {
        Ok(self.location_with_holder(place)?.0)
    }

    /// Computes `place`'s location and, when `place` is a direct function-typed property of a
    /// class (`(*holder).prop` or its payload), also returns `holder`'s object reference in one
    /// pass without re-evaluating the base chain (D11 of `shared-function-values`).
    fn location_with_holder(
        &mut self,
        place: &Place,
    ) -> Result<(Location, Option<Value>), BackendError> {
        let mut ty = self.body.locals[place.local].ty.clone();
        let pointer = self.pointer();
        let mut location = match self.locals[place.local.0 as usize] {
            Storage::Empty => Location::Empty,
            Storage::Variable(variable) => Location::Variable(variable),
            Storage::Value(local) => Location::Value(local),
            Storage::Slot(slot) => {
                Location::Memory(self.builder.ins().stack_addr(pointer, slot, 0))
            }
            Storage::Address(address) => Location::Memory(address),
            // An owned capture is its environment field; a borrowed one is the place whose
            // address the field holds (D8 of `escaping-closures`, D5 of `closures`).
            Storage::Capture(index) => {
                let environment = self
                    .environment
                    .ok_or_else(|| BackendError::new("a capture outside a closure"))?;
                if self.body.owner.is_try() {
                    let offset = (index * pointer.bytes() as usize) as i32;
                    Location::Memory(self.builder.ins().load(
                        pointer,
                        aligned(),
                        environment,
                        offset,
                    ))
                } else {
                    let field = self
                        .environment_layout
                        .as_ref()
                        .and_then(|layout| layout.captures.get(index))
                        .ok_or_else(|| BackendError::new("a capture outside the environment"))?;
                    let (offset, owned) = (field.offset, field.owned);
                    if owned {
                        Location::Memory(self.add(environment, offset))
                    } else {
                        Location::Memory(self.builder.ins().load(
                            pointer,
                            aligned(),
                            environment,
                            offset as i32,
                        ))
                    }
                }
            }
        };
        let mut last_class_deref: Option<Value> = None;
        let mut holder: Option<Value> = None;
        for projection in &place.projections {
            match projection {
                Projection::Deref => {
                    let address = self.read_location(location, &ty)?.scalar()?;
                    let is_class_rc = matches!(
                        &ty,
                        Type::Rc(inner)
                            if self.types().is_class_contents(inner)
                                || matches!(inner.as_ref(), Type::Struct { id, .. } if self.types().superclass(id).is_some())
                    );
                    last_class_deref = is_class_rc.then_some(address);
                    holder = None;
                    location = Location::Memory(address);
                    ty = match ty {
                        Type::Reference { inner, .. } | Type::Heap(inner) | Type::Rc(inner) => {
                            *inner
                        }
                        other => {
                            return Err(BackendError::new(format!("dereference of {}", other)))
                        }
                    };
                }
                // A stored property of another unit's class is at the offset its cell
                // holds, which the load fills from that unit's layout: this unit knows only
                // the properties the class's ABI entry gives, not where they are (D18 of
                // `classes`).
                Projection::Field(index) if self.is_imported_contents(&ty) => {
                    holder = last_class_deref.take();
                    let Type::Struct { id, arguments } = &ty else {
                        unreachable!("the contents of a class are a struct");
                    };
                    let types = &self.context.file.types;
                    let name = types
                        .struct_fields(id)
                        .and_then(|fields| fields.get(*index))
                        .map(|(name, _, _)| name.clone())
                        .ok_or_else(|| {
                            BackendError::new(format!("no property {} in {}", index, ty))
                        })?;
                    let field_ty =
                        types
                            .instantiated_field(id, arguments, *index)
                            .ok_or_else(|| {
                                BackendError::new(format!("no property {} in {}", index, ty))
                            })?;
                    let cell = self.context.offset_cell(id, &name)?;
                    let cell = self.data(cell);
                    let offset = self.builder.ins().load(types::I32, aligned(), cell, 0);
                    let offset = self.builder.ins().uextend(pointer, offset);
                    let Location::Memory(address) = location else {
                        return Err(BackendError::new(
                            "a property of an object that is not in memory",
                        ));
                    };
                    location = Location::Memory(self.builder.ins().iadd(address, offset));
                    ty = field_ty;
                }
                Projection::Field(index) => {
                    holder = last_class_deref.take();
                    let layout = self.layout(&ty)?;
                    let field = match &layout.shape {
                        Shape::Struct { fields } => fields.get(*index).cloned(),
                        _ => None,
                    }
                    .ok_or_else(|| BackendError::new(format!("no field {} in {}", index, ty)))?;
                    // The own part of a class below another unit's starts at the base cell's
                    // value (D13 of `interfaces-and-inheritance`).
                    if let Some(base) = self.foreign_base(&ty) {
                        let cell = self.context.base_cell(&base)?;
                        let cell = self.data(cell);
                        let start = self.builder.ins().load(types::I32, aligned(), cell, 0);
                        let start = self.builder.ins().uextend(pointer, start);
                        let Location::Memory(address) = location else {
                            return Err(BackendError::new(
                                "a property of an object that is not in memory",
                            ));
                        };
                        location = Location::Memory(self.builder.ins().iadd(address, start));
                    }
                    location = self.offset(location, field.offset)?;
                    ty = field.ty;
                }
                Projection::Payload => {
                    last_class_deref = None;
                    let inner = match &ty {
                        Type::Nullable(inner) => inner.as_ref().clone(),
                        other => return Err(BackendError::new(format!("payload of {}", other))),
                    };
                    // A nullable pointer is its payload; a tagged nullable holds it after the tag.
                    if !is_pointer(&inner) {
                        holder = None;
                        let layout = self.layout(&ty)?;
                        let Shape::Nullable { payload } = &layout.shape else {
                            return Err(BackendError::new(format!("payload of {}", ty)));
                        };
                        location = self.offset(location, payload.offset)?;
                    }
                    ty = inner;
                }
                // Payload `field` of variant `variant`, at its offset in the variant's payload
                // layout, after the tag (D17 of `payload-patterns`).
                Projection::VariantField { variant, field } => {
                    last_class_deref = None;
                    holder = None;
                    let layout = self.layout(&ty)?;
                    let member = match &layout.shape {
                        Shape::Enum { variants, .. } => variants
                            .get(*variant)
                            .and_then(|v| v.payloads.get(*field))
                            .cloned(),
                        _ => None,
                    }
                    .ok_or_else(|| {
                        BackendError::new(format!(
                            "no payload {} of variant {} in {}",
                            field, variant, ty
                        ))
                    })?;
                    location = self.offset(location, member.offset)?;
                    ty = member.ty;
                }
            }
        }
        Ok((location, holder.filter(|_| ty.is_function_value())))
    }

    /// Whether `ty` is the contents of a class that another unit declares, whose layout
    /// this unit does not know (D18 of `classes`).
    /// The superclass of another unit whose base cell the own part of the contents `ty`
    /// follows, if any (D13 of `interfaces-and-inheritance`).
    fn foreign_base(&self, ty: &Type) -> Option<prism_typed_tree::NominalId> {
        match ty {
            Type::Struct { id, .. } => self.context.file.types.foreign_base(id),
            _ => None,
        }
    }

    fn is_imported_contents(&self, ty: &Type) -> bool {
        match ty {
            Type::Struct { id, .. } => self
                .context
                .file
                .types
                .class(id)
                .is_some_and(|class| class.imported),
            _ => false,
        }
    }

    /// The location `offset` bytes into the memory location `location`.
    fn offset(&mut self, location: Location, offset: u32) -> Result<Location, BackendError> {
        match location {
            Location::Memory(address) => Ok(Location::Memory(self.add(address, offset))),
            other => Err(BackendError::new(format!(
                "a member of {:?}, which is not in memory",
                other
            ))),
        }
    }

    /// `address + offset`.
    fn add(&mut self, address: Value, offset: u32) -> Value {
        if offset == 0 {
            address
        } else {
            self.builder.ins().iadd_imm_s(address, i64::from(offset))
        }
    }

    fn read_location(&mut self, location: Location, ty: &Type) -> Result<Lowered, BackendError> {
        Ok(match location {
            Location::Empty => Lowered::Empty,
            Location::Variable(variable) => Lowered::Scalar(self.builder.use_var(variable)),
            Location::Value(local) => {
                Lowered::Scalar(self.values[local.0 as usize].ok_or_else(|| {
                    BackendError::new(format!("_{} is read before it is assigned", local.0))
                })?)
            }
            Location::Memory(address) => match self.representation(ty) {
                Some(Representation::Scalar(machine)) => {
                    Lowered::Scalar(self.builder.ins().load(machine, aligned(), address, 0))
                }
                Some(Representation::Memory) => Lowered::Memory(address),
                // A `Unit` referent has nothing to read.
                Some(Representation::Empty) | None => Lowered::Empty,
            },
        })
    }

    fn read_place(&mut self, place: &Place) -> Result<Lowered, BackendError> {
        let ty = place.ty(self.body, self.types());
        let location = self.location(place)?;
        self.read_location(location, &ty)
    }

    /// Writes `value`, of type `ty`, to `location`; a value in memory is copied, with a copy
    /// that allows overlap when `may_overlap` says source and destination may share bytes.
    fn write_location(
        &mut self,
        location: Location,
        ty: &Type,
        value: Lowered,
        may_overlap: bool,
    ) -> Result<(), BackendError> {
        match (location, value) {
            (Location::Empty, _) | (_, Lowered::Empty) => {}
            (Location::Variable(variable), Lowered::Scalar(value)) => {
                self.builder.def_var(variable, value)
            }
            (Location::Value(local), Lowered::Scalar(value)) => {
                self.values[local.0 as usize] = Some(value)
            }
            (Location::Memory(address), Lowered::Scalar(value)) => {
                self.builder.ins().store(aligned(), value, address, 0);
            }
            (Location::Memory(destination), Lowered::Memory(source)) => {
                let layout = self.layout(ty)?;
                self.copy(destination, source, &layout, may_overlap);
            }
            (location, value) => {
                return Err(BackendError::new(format!(
                    "cannot write {:?} to {:?}",
                    value, location
                )))
            }
        }
        Ok(())
    }

    fn write_place(
        &mut self,
        place: &Place,
        value: Lowered,
        may_overlap: bool,
    ) -> Result<(), BackendError> {
        let ty = place.ty(self.body, self.types());
        let (location, holder) = self.location_with_holder(place)?;
        let written_scalar = match value {
            Lowered::Scalar(scalar) => Some(scalar),
            _ => None,
        };
        self.write_location(location, &ty, value, may_overlap)?;
        if let (Some(holder), Some(reference)) = (holder, written_scalar) {
            let nullable = matches!(ty, Type::Nullable(_));
            self.adjust_part_closure_store(reference, holder, nullable)?;
        }
        Ok(())
    }

    /// Copies the bytes of a value of `layout` from `source` to `destination`: inline loads and
    /// stores for a small value, `memcpy` or, when they may overlap, `memmove` above (D12).
    fn copy(&mut self, destination: Value, source: Value, layout: &Layout, may_overlap: bool) {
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
            !may_overlap,
            flags,
        );
    }

    /// The address of `place`, which is in memory: a value in memory, a borrowed local or a
    /// dereference. A place without a representation (`Unit`, `Nothing`) has no storage, so its
    /// address is the dangling one of a zero-sized allocation: non-null and aligned for a value
    /// of one byte, never read or written through.
    fn address(&mut self, place: &Place) -> Result<Value, BackendError> {
        match self.location(place)? {
            Location::Memory(address) => Ok(address),
            Location::Empty => {
                let pointer = self.pointer();
                Ok(self.builder.ins().iconst(pointer, 1))
            }
            other => Err(BackendError::new(format!(
                "address of {:?}, which is not in memory",
                other
            ))),
        }
    }

    // Values.

    fn operand_type(&self, operand: &Operand) -> Option<Type> {
        operand.try_ty(self.body, self.types())
    }

    fn operand(&mut self, operand: &Operand, span: Span) -> Result<Lowered, BackendError> {
        Ok(match operand {
            // A lent argument or lent closure local moved into an owned position is shared:
            // the callee or holder takes a reference of its own (promoting a frame closure,
            // D3 of `count-optimizer`, D3 of `shared-function-values`).
            Operand::Move(place, _) if self.is_lent_share_place(place) => self.share(place)?,
            // An owning framed closure moved into a single-operand owned position is moved to
            // the heap, transferring its captures without counting them again.
            Operand::Move(place, read)
                if place
                    .as_local()
                    .is_some_and(|local| self.counts.is_owning_frame_closure(local)) =>
            {
                let local = place.local;
                let outer = std::mem::replace(&mut self.span, *read);
                let reference = self.read_place(place);
                self.span = outer;
                let reference = reference?.scalar()?;
                let moved = self.call_runtime(crate::glue::MOVE_CLOSURE, &[reference])?[0];
                self.clear_record(local)?;
                Lowered::Scalar(moved)
            }
            Operand::Copy(place, read) | Operand::Move(place, read) => {
                // An element read here is checked at the read (D8 of `collections`).
                let outer = std::mem::replace(&mut self.span, *read);
                let value = self.read_place(place);
                self.span = outer;
                value?
            }
            Operand::Constant(constant) => match constant {
                Constant::Byte(value) => {
                    Lowered::Scalar(self.builder.ins().iconst(types::I8, i64::from(*value)))
                }
                Constant::Short(value) => {
                    Lowered::Scalar(self.builder.ins().iconst(types::I16, i64::from(*value)))
                }
                Constant::Int(value) => Lowered::Scalar(self.builder.ins().iconst(INT, *value)),
                Constant::Long(value) => {
                    Lowered::Scalar(self.builder.ins().iconst(types::I64, *value))
                }
                Constant::Float(value) => Lowered::Scalar(self.builder.ins().f32const(*value)),
                Constant::Double(value) => Lowered::Scalar(self.builder.ins().f64const(*value)),
                Constant::Bool(value) => {
                    Lowered::Scalar(self.builder.ins().iconst(types::I8, i64::from(*value)))
                }
                Constant::Char(value) => Lowered::Scalar(
                    self.builder
                        .ins()
                        .iconst(types::I32, i64::from(*value as u32)),
                ),
                Constant::Unit => Lowered::Empty,
                // An entry of an enum class is its ordinal (D9 of `data-enum-sealed`).
                Constant::Entry { ordinal, .. } => {
                    Lowered::Scalar(self.builder.ins().iconst(types::I32, i64::from(*ordinal)))
                }
                // A literal used as an operand is its static object's reference, owned.
                Constant::String(text) => Lowered::Scalar(self.string_literal(text)?),
                // A static `KProperty` descriptor used as an operand is its static object's
                // reference, owned (D4 of `property-delegation`).
                Constant::KProperty { module, id, name } => {
                    Lowered::Scalar(self.kproperty_object(module, *id, name)?)
                }
                Constant::TopLevelValue(path) => Lowered::Scalar(self.top_level_value(path, span)?),
                // A body with a caller location forwards its own; any other passes the record
                // of the call's span (D6 of `library-state`).
                Constant::CallerLocation => match self.caller_location()? {
                    Some(location) => Lowered::Scalar(location),
                    None => {
                        let record = self.context.caller_location(span.line, span.column)?;
                        Lowered::Scalar(self.data(record))
                    }
                },
                // A `null` in memory is built in a temporary.
                Constant::Null(ty) if self.is_memory(ty) => {
                    let address = self.temporary(ty)?;
                    self.write_null(Location::Memory(address), ty)?;
                    Lowered::Memory(address)
                }
                Constant::Null(_) => {
                    let pointer = self.pointer();
                    Lowered::Scalar(self.builder.ins().iconst(pointer, 0))
                }
            },
        })
    }

    /// The operand's value, copied into a temporary when it is in memory and may share bytes
    /// with `destination`, which is written before the value is used up (D12).
    fn operand_apart_from(
        &mut self,
        operand: &Operand,
        destination: &Place,
        span: Span,
    ) -> Result<Lowered, BackendError> {
        let value = self.operand(operand, span)?;
        match (value, operand.place()) {
            (Lowered::Memory(source), Some(place)) if may_overlap(place, destination) => {
                let ty = place.ty(self.body, self.types());
                let temporary = self.temporary(&ty)?;
                let layout = self.layout(&ty)?;
                self.copy(temporary, source, &layout, true);
                Ok(Lowered::Memory(temporary))
            }
            _ => Ok(value),
        }
    }

    /// Writes `null` of the nullable type `ty` to `location`: tag 0, or the null pointer.
    fn write_null(&mut self, location: Location, ty: &Type) -> Result<(), BackendError> {
        if self.is_memory(ty) {
            let zero = self.builder.ins().iconst(types::I8, 0);
            self.write_location(location, &Type::Bool, Lowered::Scalar(zero), false)
        } else {
            let pointer = self.pointer();
            let zero = self.builder.ins().iconst(pointer, 0);
            self.write_location(location, ty, Lowered::Scalar(zero), false)
        }
    }

    /// The reference of the string literal `text`, which the caller owns: the address of the
    /// unit's static object of the literal past its header, with one count taken in place, as
    /// for any owned reference (D7 of `strings-as-objects`). The static bit keeps the object
    /// from ever being destroyed, whatever its holders release.
    fn string_literal(&mut self, text: &str) -> Result<Value, BackendError> {
        let reference = self.borrowed_string_literal(text)?;
        crate::glue::retain_share(&mut self.builder, reference);
        Ok(reference)
    }

    /// The reference of the string literal `text`, borrowed: no count is taken.
    fn borrowed_string_literal(&mut self, text: &str) -> Result<Value, BackendError> {
        let data = self.context.string_literal(text)?;
        let address = self.data(data);
        Ok(self
            .builder
            .ins()
            .iadd_imm_s(address, prism_runtime::HEADER_SIZE as i64))
    }

    /// The reference of a static `KProperty` object, owned: takes one count in place on the
    /// static header, whose static bit keeps it from ever being destroyed.
    fn kproperty_object(
        &mut self,
        module: &str,
        property_id: u32,
        name: &str,
    ) -> Result<Value, BackendError> {
        let reference = self.borrowed_kproperty_object(module, property_id, name)?;
        crate::glue::retain_share(&mut self.builder, reference);
        Ok(reference)
    }

    /// The reference of a static `KProperty` object, borrowed: no count is taken (D4 of
    /// `property-delegation`).
    fn borrowed_kproperty_object(
        &mut self,
        module: &str,
        property_id: u32,
        name: &str,
    ) -> Result<Value, BackendError> {
        let data = self.context.kproperty_object(module, property_id, name)?;
        let address = self.data(data);
        Ok(self
            .builder
            .ins()
            .iadd_imm_s(address, prism_runtime::HEADER_SIZE as i64))
    }

    /// The reference to the string an operand of type `String`, `&String`, `&&String`, ...
    /// holds or refers to, borrowed for as long as the operand's place holds it: a `String` is
    /// its reference, and each reference layer is loaded.
    fn string_reference(&mut self, operand: &Operand, span: Span) -> Result<Value, BackendError> {
        if let Operand::Constant(Constant::String(text)) = operand {
            return self.borrowed_string_literal(text);
        }
        let ty = self
            .operand_type(operand)
            .ok_or_else(|| BackendError::new("operand of unknown type"))?;
        let pointer = self.pointer();
        let mut value = self.operand(operand, span)?.scalar()?;
        let mut referent = &ty;
        while let Type::Reference { inner, .. } = referent {
            value = self.builder.ins().load(pointer, aligned(), value, 0);
            referent = inner;
        }
        if *referent != Type::String {
            return Err(BackendError::new(format!("{} is not a string", ty)));
        }
        Ok(value)
    }

    /// The reference to the array `operand` holds or, through shared borrows, reaches, and
    /// whether it is a word array.
    fn array_reference(
        &mut self,
        operand: &Operand,
        span: Span,
    ) -> Result<(Value, bool), BackendError> {
        let ty = self
            .operand_type(operand)
            .ok_or_else(|| BackendError::new("operand of unknown type"))?;
        let pointer = self.pointer();
        let mut value = self.operand(operand, span)?.scalar()?;
        let mut referent = &ty;
        while let Type::Reference { inner, .. } = referent {
            value = self.builder.ins().load(pointer, aligned(), value, 0);
            referent = inner;
        }
        match referent {
            Type::WordArray => Ok((value, true)),
            Type::IntArray => Ok((value, false)),
            other => Err(BackendError::new(format!("{} is not an array", other))),
        }
    }

    /// The address of the element `index` of `array` after checking `index` against the
    /// array's length: an index outside `0..<length` (a negative one included, compared
    /// unsigned) branches to a cold block that raises `IndexOutOfBoundsException` at `span`
    /// (D3 of `kotlin-collections`, checked in every build).
    fn array_element(
        &mut self,
        array: Value,
        index: Value,
        words: bool,
        span: Span,
    ) -> Result<Value, BackendError> {
        let pointer = self.pointer();
        let length = self.builder.ins().load(
            INT,
            aligned(),
            array,
            prism_runtime::ARRAY_LENGTH_OFFSET as i32,
        );
        let outside = self
            .builder
            .ins()
            .icmp(IntCC::UnsignedGreaterThanOrEqual, index, length);
        let failure = self.builder.create_block();
        let inside = self.builder.create_block();
        self.builder.set_cold_block(failure);
        self.builder.ins().brif(outside, failure, &[], inside, &[]);
        self.builder.switch_to_block(failure);
        let record = self.location_record(span)?;
        self.call_runtime(
            "prism_rt_raise_index_out_of_bounds",
            &[index, length, record],
        )?;
        self.builder.ins().trap(UNREACHABLE);
        self.builder.switch_to_block(inside);
        let offset = self.builder.ins().uextend(pointer, index);
        let shift = if words { 3 } else { 2 };
        let offset = self.builder.ins().ishl_imm_u(offset, shift);
        let start = self
            .builder
            .ins()
            .iconst(pointer, prism_runtime::ARRAY_ELEMENTS_OFFSET as i64);
        let offset = self.builder.ins().iadd(offset, start);
        Ok(self.builder.ins().iadd(array, offset))
    }

    /// A built-in member of the runtime's arrays (D3 of `kotlin-collections`): `size`, `get`
    /// and `set` inline, the others calls of the runtime's entries, which raise before they
    /// change anything. Gives the result, if the built-in has one. A consumed argument that is
    /// not stored (the destination of `copyInto`, the element of `fill`) is released after the
    /// call.
    fn array_builtin(
        &mut self,
        builtin: BuiltinFunction,
        arguments: &[Operand],
        result_type: &Type,
        lent: bool,
        span: Span,
    ) -> Result<Option<Value>, BackendError> {
        let argument = |index: usize| {
            arguments
                .get(index)
                .ok_or_else(|| BackendError::new("an array built-in without its arguments"))
        };
        if builtin == BuiltinFunction::ArrayNew {
            let kind = match result_type {
                Type::WordArray => prism_runtime::ARRAY_WORD_KIND,
                Type::IntArray => prism_runtime::ARRAY_INT_KIND,
                other => return Err(BackendError::new(format!("an array of type {}", other))),
            };
            let size = self.operand(argument(0)?, span)?.scalar()?;
            let kind = self.builder.ins().iconst(types::I32, i64::from(kind));
            let record = self.location_record(span)?;
            let array = self.call_runtime("prism_rt_array_new", &[kind, size, record])?[0];
            return Ok(Some(array));
        }
        let (array, words) = self.array_reference(argument(0)?, span)?;
        // A receiver given by value, as a property of an object is, is a share the built-in
        // consumes: released once the operation is done.
        let consumed = !matches!(
            self.operand_type(argument(0)?),
            Some(Type::Reference { .. })
        );
        let result = self.array_operation(builtin, arguments, array, words, lent, span)?;
        if consumed {
            self.call_runtime(crate::glue::RELEASE, &[array])?;
        }
        Ok(result)
    }

    /// The array built-in `builtin` other than `ArrayNew` on `array`, a word array when
    /// `words`.
    fn array_operation(
        &mut self,
        builtin: BuiltinFunction,
        arguments: &[Operand],
        array: Value,
        words: bool,
        lent: bool,
        span: Span,
    ) -> Result<Option<Value>, BackendError> {
        let argument = |index: usize| {
            arguments
                .get(index)
                .ok_or_else(|| BackendError::new("an array built-in without its arguments"))
        };
        match builtin {
            BuiltinFunction::ArraySize => Ok(Some(self.builder.ins().load(
                INT,
                aligned(),
                array,
                prism_runtime::ARRAY_LENGTH_OFFSET as i32,
            ))),
            BuiltinFunction::ArrayGet => {
                let index = self.operand(argument(1)?, span)?.scalar()?;
                let address = self.array_element(array, index, words, span)?;
                if words {
                    let word = self.builder.ins().load(types::I64, aligned(), address, 0);
                    // A lent result takes no count (lent results, D6 of `count-optimizer`).
                    if !lent {
                        self.retain_word(word)?;
                    }
                    Ok(Some(word))
                } else {
                    Ok(Some(self.builder.ins().load(INT, aligned(), address, 0)))
                }
            }
            BuiltinFunction::ArraySet => {
                let index = self.operand(argument(1)?, span)?.scalar()?;
                let element = if words {
                    self.lent_argument(argument(2)?, span)?.scalar()?
                } else {
                    self.operand(argument(2)?, span)?.scalar()?
                };
                let address = self.array_element(array, index, words, span)?;
                if words {
                    // `WordArray.set` takes its element lent and retains it after the bounds
                    // check (D6 and task 6.2 of `count-optimizer`). Retaining before releasing
                    // `old` keeps the object live when overwriting a slot with itself, and
                    // storing before releasing leaves the array whole for any drop hook.
                    if !matches!(argument(2)?, Operand::Constant(Constant::Null(_))) {
                        self.retain_word(element)?;
                    }
                    let old = self.builder.ins().load(types::I64, aligned(), address, 0);
                    self.builder.ins().store(aligned(), element, address, 0);
                    self.release_word(old)?;
                } else {
                    self.builder.ins().store(aligned(), element, address, 0);
                }
                Ok(None)
            }
            BuiltinFunction::ArrayCopyOf => {
                let size = self.operand(argument(1)?, span)?.scalar()?;
                let record = self.location_record(span)?;
                let copy = self.call_runtime("prism_rt_array_copy_of", &[array, size, record])?;
                Ok(Some(copy[0]))
            }
            BuiltinFunction::ArrayCopyInto => {
                let (destination, _) = self.array_reference(argument(1)?, span)?;
                let offset = self.operand(argument(2)?, span)?.scalar()?;
                let start = self.operand(argument(3)?, span)?.scalar()?;
                let end = self.operand(argument(4)?, span)?.scalar()?;
                let record = self.location_record(span)?;
                self.call_runtime(
                    "prism_rt_array_copy_into",
                    &[array, destination, offset, start, end, record],
                )?;
                // The destination was given by value: a share, consumed by the call.
                if !matches!(
                    self.operand_type(argument(1)?),
                    Some(Type::Reference { .. })
                ) {
                    self.call_runtime(crate::glue::RELEASE, &[destination])?;
                }
                Ok(None)
            }
            BuiltinFunction::ArrayFill => {
                let element = if words {
                    self.lent_argument(argument(1)?, span)?.scalar()?
                } else {
                    self.operand(argument(1)?, span)?.scalar()?
                };
                let from = self.operand(argument(2)?, span)?.scalar()?;
                let to = self.operand(argument(3)?, span)?.scalar()?;
                let value = if words {
                    element
                } else {
                    self.builder.ins().sextend(types::I64, element)
                };
                let record = self.location_record(span)?;
                // `prism_rt_array_fill` takes `value` lent and retains it once per filled slot
                // after its range checks (D6 and task 6.2 of `count-optimizer`); any owned
                // caller temporary is released by `release_held` once the call returns.
                self.call_runtime("prism_rt_array_fill", &[array, value, from, to, record])?;
                Ok(None)
            }
            other => Err(BackendError::new(format!(
                "{:?} is not an array built-in",
                other
            ))),
        }
    }

    fn assign(&mut self, place: &Place, rvalue: &Rvalue, span: Span) -> Result<(), BackendError> {
        let ty = place.ty(self.body, self.types());
        match rvalue {
            Rvalue::Aggregate(kind, operands) => self.aggregate(place, &ty, kind, operands, span),
            Rvalue::WrapNullable(operand) => {
                let inner = match &ty {
                    Type::Nullable(inner) => inner.as_ref().clone(),
                    other => return Err(BackendError::new(format!("wrap into {}", other))),
                };
                if !self.is_memory(&ty) {
                    if let Operand::Move(source, _) = operand {
                        if self.is_lent_argument_place(source)
                            && self.is_frame_local_borrowing_function_share(place, source)
                        {
                            let value = self.share_with(source, false)?;
                            return self.write_place(place, value, false);
                        }
                    }
                    if let Some(local) = self.owning_frame_move_local(operand) {
                        let reference = self.read_place(&Place::local(local))?.scalar()?;
                        let location = self.location(place)?;
                        let moved = self.call_runtime(crate::glue::MOVE_CLOSURE, &[reference])?[0];
                        self.clear_record(local)?;
                        return self.write_location(location, &ty, Lowered::Scalar(moved), false);
                    }
                    let value = self.operand_apart_from(operand, place, span)?;
                    // A nullable pointer is its payload.
                    return self.write_place(place, value, false);
                }
                let value = self.operand_apart_from(operand, place, span)?;
                let layout = self.layout(&ty)?;
                let Shape::Nullable { payload } = &layout.shape else {
                    return Err(BackendError::new(format!("wrap into {}", ty)));
                };
                let address = self.address(place)?;
                let one = self.builder.ins().iconst(types::I8, 1);
                self.builder.ins().store(aligned(), one, address, 0);
                let payload_address = self.add(address, payload.offset);
                self.write_location(Location::Memory(payload_address), &inner, value, false)
            }
            Rvalue::Use(Operand::Constant(Constant::Null(_))) => {
                let location = self.location(place)?;
                self.write_null(location, &ty)
            }
            Rvalue::Binary(BinaryOperator::Add, left, right) if ty == Type::String => {
                // The runtime reads both operands and returns a string the destination owns,
                // which may be either operand's place: it is written after the call.
                let left = self.string_reference(left, span)?;
                let right = self.string_reference(right, span)?;
                let function = self.runtime_function("prism_rt_string_concatenate")?;
                let call = self.builder.ins().call(function, &[left, right]);
                let result = self.builder.inst_results(call)[0];
                self.write_place(place, Lowered::Scalar(result), false)
            }
            Rvalue::Template(parts) => self.template(place, parts, span),
            Rvalue::Closure { body, captures } => self.closure(place, *body, captures, span),
            Rvalue::Subtype(operand) => match self.operand_type(operand) {
                // `Nothing?` to any nullable is `null`.
                Some(Type::Nullable(inner)) if *inner == Type::Nothing => {
                    let location = self.location(place)?;
                    self.write_null(location, &ty)
                }
                // `Nothing` has no value.
                Some(Type::Nothing) => Ok(()),
                _ => self.copy_operand(place, operand, span),
            },
            Rvalue::Use(operand) => self.copy_operand(place, operand, span),
            // A checked unbox writes its result, in memory when the type has a tag byte, on
            // the path where the word holds a value of the type (D7 of `uniform-words`).
            Rvalue::Unbox(operand) => self.lower_unbox(place, operand, false, span),
            Rvalue::UnboxOrNull(operand) => self.lower_unbox(place, operand, true, span),
            Rvalue::TakeNullable(src_place) => {
                let slot_ty = src_place.ty(self.body, self.types());
                let dst_ty = place.ty(self.body, self.types());
                let value_place = if slot_ty == dst_ty {
                    src_place.clone()
                } else {
                    src_place.clone().project(Projection::Payload)
                };
                let lowered = self.read_place(&value_place)?;
                self.write_place(place, lowered, false)?;
                let slot_loc = self.location(src_place)?;
                self.write_null(slot_loc, &slot_ty)
            }
            other => {
                let value = self.rvalue(place, other, span)?;
                self.write_place(place, value, false)
            }
        }
    }

    /// A string template into `place` (D13 of `string-templates`, D15 of `strings-as-objects`):
    /// a table of its parts in a stack slot, 32 bytes each (a kind word, then text's address,
    /// byte length and UTF-16 length, a string's reference, or a scalar's value), then one call
    /// of `prism_rt_string_template`, which measures the parts, allocates the result once, or
    /// not at all, and returns it.
    fn template(
        &mut self,
        place: &Place,
        parts: &[TemplatePart],
        span: Span,
    ) -> Result<(), BackendError> {
        const PART_SIZE: u32 = 32;
        let pointer = self.pointer();
        let size = u32::try_from(parts.len())
            .ok()
            .and_then(|count| count.checked_mul(PART_SIZE))
            .ok_or_else(|| BackendError::new("a template with too many parts"))?;
        let slot = self.builder.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            size,
            3,
        ));
        let table = self.builder.ins().stack_addr(pointer, slot, 0);
        for (index, part) in parts.iter().enumerate() {
            let offset = (index as u32 * PART_SIZE) as i32;
            let (kind, words): (u64, Vec<Value>) = match part {
                TemplatePart::Text(text) => {
                    let data = self.context.text(text)?;
                    let address = self.data(data);
                    let bytes = self.builder.ins().iconst(types::I64, text.len() as i64);
                    let units = self
                        .builder
                        .ins()
                        .iconst(types::I64, text.encode_utf16().count() as i64);
                    (TEMPLATE_TEXT, vec![address, bytes, units])
                }
                TemplatePart::Value(operand) => {
                    let ty = self
                        .operand_type(operand)
                        .ok_or_else(|| BackendError::new("template part of unknown type"))?;
                    if matches!(ty, Type::Reference { .. } | Type::String) {
                        let reference = self.string_reference(operand, span)?;
                        (TEMPLATE_STRING, vec![reference])
                    } else {
                        let kind = match ty {
                            Type::Byte | Type::Short | Type::Int | Type::Long => TEMPLATE_INT,
                            Type::Float => TEMPLATE_FLOAT,
                            Type::Double => TEMPLATE_DOUBLE,
                            Type::Bool => TEMPLATE_BOOL,
                            Type::Char => TEMPLATE_CHAR,
                            other => {
                                return Err(BackendError::new(format!(
                                    "a template part of type {}",
                                    other
                                )))
                            }
                        };
                        let Lowered::Scalar(value) = self.operand(operand, span)? else {
                            return Err(BackendError::new("a scalar template part in memory"));
                        };
                        // A `Bool` and a `Char` fill their word, zero-extended, an integer
                        // sign-extended, and a `Float` its bits (D10 of `numeric-tower`).
                        let value = match (&ty, self.builder.func.dfg.value_type(value)) {
                            (_, types::I64 | types::F64) => value,
                            (Type::Float, _) => {
                                let bits = self.builder.ins().bitcast(
                                    types::I32,
                                    cranelift_codegen::ir::MemFlagsData::new(),
                                    value,
                                );
                                self.builder.ins().uextend(types::I64, bits)
                            }
                            (ty, _) if ty.is_integer() => {
                                self.builder.ins().sextend(types::I64, value)
                            }
                            _ => self.builder.ins().uextend(types::I64, value),
                        };
                        (kind, vec![value])
                    }
                }
            };
            let kind = self.builder.ins().iconst(types::I64, kind as i64);
            self.builder.ins().store(aligned(), kind, table, offset);
            for (word, value) in words.into_iter().enumerate() {
                let word_offset = offset + 8 * (word as i32 + 1);
                self.builder
                    .ins()
                    .store(aligned(), value, table, word_offset);
            }
        }
        let count = self.builder.ins().iconst(pointer, parts.len() as i64);
        let function = self.runtime_function("prism_rt_string_template")?;
        let call = self.builder.ins().call(function, &[table, count]);
        let result = self.builder.inst_results(call)[0];
        self.write_place(place, Lowered::Scalar(result), false)
    }

    /// A closure object of `layout` in the stack slot `slot` of this function (D2 of
    /// `shared-function-values`): its count word, which says it is in a frame, and the
    /// descriptor of `body`. The result is its reference, the address of its captures, which
    /// the caller writes.
    fn frame_closure(
        &mut self,
        slot: ir::StackSlot,
        body: BodyId,
        written: Option<&Type>,
        span: Span,
    ) -> Result<Value, BackendError> {
        let pointer = self.pointer();
        let descriptor = self.context.descriptor(body, written, span)?;
        let descriptor = self.data(descriptor);
        let count = self
            .builder
            .ins()
            .iconst(types::I64, prism_runtime::FRAME_COUNT_WORD as i64);
        self.builder.ins().stack_store(pointer, count, slot, 0);
        self.builder.ins().stack_store(pointer, descriptor, slot, 8);
        Ok(self
            .builder
            .ins()
            .stack_addr(pointer, slot, prism_runtime::HEADER_SIZE as i32))
    }

    /// A stack slot for a closure object of `layout`: its header, then its captures.
    fn closure_slot(&mut self, layout: &EnvironmentLayout) -> ir::StackSlot {
        self.builder.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            prism_runtime::HEADER_SIZE as u32 + layout.size,
            prism_runtime::OBJECT_ALIGNMENT.trailing_zeros() as u8,
        ))
    }

    /// Builds the value of the closure `body` in `place`: a reference to a closure object (D1
    /// and D2 of `shared-function-values`). Without captures it is the unit's static object
    /// of the closure. With only borrowed captures it is an object in the stack slot of `body`
    /// in this function, written with the address of each captured place in capture order;
    /// every run writes the same addresses there, so a value built in an earlier iteration of
    /// a loop still reads its captures correctly. With owned captures it is a new object of
    /// the closure's descriptor, or one in a stack slot when the composition decides whether
    /// to keep it: each owned capture's operand is moved or copied into its field, and each
    /// borrowed capture's address stored in its own.
    fn closure(
        &mut self,
        place: &Place,
        body: BodyId,
        captures: &[Capture],
        span: Span,
    ) -> Result<(), BackendError> {
        let pointer = self.pointer();
        let layout = self.context.environment_layout(body)?;
        #[cfg(debug_assertions)]
        {
            let expected = prism_mir::counts::closure_place(self.context.file, body);
            match expected {
                prism_mir::counts::ClosurePlace::Static => {
                    debug_assert_eq!(layout.kind, EnvironmentKind::None);
                }
                prism_mir::counts::ClosurePlace::Borrowing => {
                    debug_assert_eq!(layout.kind, EnvironmentKind::Frame);
                }
                prism_mir::counts::ClosurePlace::Part => {
                    debug_assert!(self.context.file.bodies[body].is_part);
                    debug_assert_eq!(layout.kind, EnvironmentKind::Allocated);
                    debug_assert!(layout
                        .captures
                        .first()
                        .is_some_and(|first| first.offset == 0));
                }
                prism_mir::counts::ClosurePlace::Described { counts } => {
                    debug_assert_eq!(layout.kind, EnvironmentKind::Allocated);
                    debug_assert!(layout.records.is_some());
                    debug_assert_eq!(layout.counts(), counts);
                }
                prism_mir::counts::ClosurePlace::Heap => {
                    debug_assert_eq!(layout.kind, EnvironmentKind::Allocated);
                    debug_assert!(layout.records.is_none());
                }
            }
        }
        if layout.captures.len() != captures.len() {
            return Err(BackendError::new(format!(
                "a closure value with {} captures for an environment of {}",
                captures.len(),
                layout.captures.len()
            )));
        }
        let reference = match layout.kind {
            // The static object's reference: its address past its header.
            EnvironmentKind::None => {
                let object = if place.projections.is_empty() {
                    let written = &self.body.locals[place.local].ty;
                    self.context.closure_object(body, Some(written), span)?
                } else {
                    let written = place.ty(self.body, self.types());
                    self.context.closure_object(body, Some(&written), span)?
                };
                let address = self.data(object);
                self.builder
                    .ins()
                    .iadd_imm_s(address, prism_runtime::HEADER_SIZE as i64)
            }
            EnvironmentKind::Frame => {
                let slot = match self.environments.get(&body) {
                    Some(slot) => *slot,
                    None => {
                        let slot = self.closure_slot(&layout);
                        self.environments.insert(body, slot);
                        slot
                    }
                };
                let environment = if place.projections.is_empty() {
                    let written = &self.body.locals[place.local].ty;
                    self.frame_closure(slot, body, Some(written), span)?
                } else {
                    let written = place.ty(self.body, self.types());
                    self.frame_closure(slot, body, Some(&written), span)?
                };
                self.fill_environment(environment, &layout, captures, span)?;
                environment
            }
            // A described owning closure assigned to a single-write local is built in the
            // frame and promoted on share or kept by the composition (D2, D3, D10 of
            // `shared-function-values`).
            EnvironmentKind::Allocated
                if place
                    .as_local()
                    .is_some_and(|local| self.counts.is_framed_closure(local)) =>
            {
                let values = self.capture_values(&layout, captures, span)?;
                let slot = self.closure_slot(&layout);
                let written = &self.body.locals[place.local].ty;
                let environment = self.frame_closure(slot, body, Some(written), span)?;
                self.write_environment(environment, &layout, values)?;
                environment
            }
            // The object's creation site is its lambda's, which its descriptor holds.
            EnvironmentKind::Allocated => {
                let values = self.capture_values(&layout, captures, span)?;
                let descriptor = if place.projections.is_empty() {
                    let written = &self.body.locals[place.local].ty;
                    self.context.descriptor(body, Some(written), span)?
                } else {
                    let written = place.ty(self.body, self.types());
                    self.context.descriptor(body, Some(&written), span)?
                };
                let descriptor = self.data(descriptor);
                let allocate = if self.context.file.bodies[body].is_part {
                    crate::glue::ALLOCATE_PART_CLOSURE
                } else {
                    crate::glue::ALLOCATE_CLOSURE
                };
                let environment = self.call_runtime(allocate, &[descriptor])?[0];
                self.write_environment(environment, &layout, values)?;
                environment
            }
        };
        debug_assert_eq!(self.builder.func.dfg.value_type(reference), pointer);
        self.write_place(place, Lowered::Scalar(reference), false)
    }

    /// The value of each capture's field: an owned capture's operand, or a borrowed capture's
    /// address (the dangling one of a place without a representation, see `address`).
    fn capture_values(
        &mut self,
        layout: &EnvironmentLayout,
        captures: &[Capture],
        span: Span,
    ) -> Result<Vec<Lowered>, BackendError> {
        let mut values = Vec::with_capacity(captures.len());
        let mut frame_moves = Vec::new();
        for (index, capture) in captures.iter().enumerate() {
            values.push(match capture {
                Capture::Owned(operand) => {
                    if let Some(local) = self.owning_frame_move_local(operand) {
                        let reference = self.read_place(&Place::local(local))?.scalar()?;
                        frame_moves.push((index, local));
                        Lowered::Scalar(reference)
                    } else {
                        self.operand(operand, span)?
                    }
                }
                Capture::Borrowed(captured) => Lowered::Scalar(self.address(captured)?),
            });
        }
        for (index, local) in frame_moves {
            let reference = values[index].scalar()?;
            let moved = self.call_runtime(crate::glue::MOVE_CLOSURE, &[reference])?[0];
            self.clear_record(local)?;
            values[index] = Lowered::Scalar(moved);
        }
        debug_assert_eq!(values.len(), layout.captures.len());
        Ok(values)
    }

    /// Writes `values`, one per capture, to their fields of the environment at `environment`.
    fn write_environment(
        &mut self,
        environment: Value,
        layout: &EnvironmentLayout,
        values: Vec<Lowered>,
    ) -> Result<(), BackendError> {
        for (field, value) in layout.captures.iter().zip(values) {
            if !field.owned {
                let value = value.scalar()?;
                self.builder
                    .ins()
                    .store(aligned(), value, environment, field.offset as i32);
                continue;
            }
            let address = self.add(environment, field.offset);
            self.write_location(Location::Memory(address), &field.ty, value, false)?;
        }
        Ok(())
    }

    /// Evaluates the captures and writes them to the environment at `environment`.
    fn fill_environment(
        &mut self,
        environment: Value,
        layout: &EnvironmentLayout,
        captures: &[Capture],
        span: Span,
    ) -> Result<(), BackendError> {
        let values = self.capture_values(layout, captures, span)?;
        self.write_environment(environment, layout, values)
    }

    /// Writes the value of `operand` to `place`.
    fn copy_operand(
        &mut self,
        place: &Place,
        operand: &Operand,
        span: Span,
    ) -> Result<(), BackendError> {
        if let Operand::Move(source, _) = operand {
            if self.is_lent_argument_place(source)
                && self.is_frame_local_borrowing_function_share(place, source)
            {
                let value = self.share_with(source, false)?;
                return self.write_place(place, value, false);
            }
        }
        if let Some(local) = self.owning_frame_move_local(operand) {
            // Compute the destination location before moving the owning frame closure to the
            // heap so its shadow record stays live until the move succeeds.
            let reference = self.read_place(&Place::local(local))?.scalar()?;
            let location = self.location(place)?;
            let moved = self.call_runtime(crate::glue::MOVE_CLOSURE, &[reference])?[0];
            self.clear_record(local)?;
            let ty = place.ty(self.body, self.types());
            return self.write_location(location, &ty, Lowered::Scalar(moved), false);
        }
        let value = self.operand(operand, span)?;
        let overlap = operand
            .place()
            .is_some_and(|source| may_overlap(source, place));
        self.write_place(place, value, overlap)
    }

    /// Builds the struct or variant `kind` of type `ty` from `operands` in `place`, every operand
    /// evaluated before any byte of `place` is written (D11, D12).
    fn aggregate(
        &mut self,
        place: &Place,
        ty: &Type,
        kind: &AggregateKind,
        operands: &[Operand],
        span: Span,
    ) -> Result<(), BackendError> {
        let mut values = Vec::with_capacity(operands.len());
        let mut frame_moves = Vec::new();
        for (index, operand) in operands.iter().enumerate() {
            if let Some(local) = self.owning_frame_move_local(operand) {
                let reference = self.read_place(&Place::local(local))?.scalar()?;
                frame_moves.push((index, local));
                values.push(Lowered::Scalar(reference));
            } else {
                values.push(self.operand_apart_from(operand, place, span)?);
            }
        }
        for (index, local) in frame_moves {
            let reference = values[index].scalar()?;
            let moved = self.call_runtime(crate::glue::MOVE_CLOSURE, &[reference])?[0];
            self.clear_record(local)?;
            values[index] = Lowered::Scalar(moved);
        }
        let layout = self.layout(ty)?;
        let address = self.address(place)?;
        let members: Vec<Member> = match (kind, &layout.shape) {
            (AggregateKind::Struct { .. }, Shape::Struct { fields }) => fields.clone(),
            (AggregateKind::Variant { index, .. }, Shape::Enum { tag, variants }) => {
                let tag = self.builder.ins().iconst(*tag, *index as i64);
                self.builder.ins().store(aligned(), tag, address, 0);
                variants
                    .get(*index)
                    .ok_or_else(|| BackendError::new(format!("no variant {} of {}", index, ty)))?
                    .payloads
                    .clone()
            }
            _ => return Err(BackendError::new(format!("an aggregate of {}", ty))),
        };
        if members.len() != values.len() {
            return Err(BackendError::new(format!(
                "{} operands for the {} members of {}",
                values.len(),
                members.len(),
                ty
            )));
        }
        for (member, value) in members.iter().zip(values) {
            let member_address = self.add(address, member.offset);
            self.write_location(Location::Memory(member_address), &member.ty, value, false)?;
        }
        Ok(())
    }

    /// Another reference to the object at `place` (D3 of `classes`, D3 of
    /// `shared-function-values`): a function value promotes a frame closure; any other share
    /// grows its object's count by one in place, unless the word is `null`.
    fn share(&mut self, place: &Place) -> Result<Lowered, BackendError> {
        self.share_with(place, true)
    }

    /// [`Self::share`], promoting function values when `promote` is `true` (always, except for
    /// a frame-local copy of an inline parameter or a callee-hold temporary).
    fn share_with(&mut self, place: &Place, promote: bool) -> Result<Lowered, BackendError> {
        let place_type = place.ty(self.body, self.types());
        let nullable = matches!(place_type, Type::Nullable(_));
        let shared = self.read_place(place)?.scalar()?;
        // A word, which an interface value is: retained when it holds an object (D3 of
        // `interfaces-and-inheritance`).
        if place_type.is_word() {
            self.retain_word(shared)?;
            return Ok(Lowered::Scalar(shared));
        }
        // A function value's share promotes a closure object in a frame (D3 of
        // `shared-function-values`), handling `null` for `Nullable(Fn)`.
        if place_type.is_function_value() && promote {
            if let Some(local) = place.as_local() {
                match self.counts.closure_kind(local) {
                    prism_mir::counts::FrameClosureKind::Static
                    | prism_mir::counts::FrameClosureKind::Kept => {
                        crate::glue::retain_share(&mut self.builder, shared);
                        return Ok(Lowered::Scalar(shared));
                    }
                    prism_mir::counts::FrameClosureKind::DescribedUnowning
                    | prism_mir::counts::FrameClosureKind::DescribedOwning => {
                        let promoted =
                            self.call_runtime(crate::glue::PROMOTE_CLOSURE, &[shared])?[0];
                        return Ok(Lowered::Scalar(promoted));
                    }
                    _ => {}
                }
            }
            if nullable {
                let share = self.builder.create_block();
                let done = self.builder.create_block();
                let pointer = self.pointer();
                self.builder.append_block_param(done, pointer);
                self.builder
                    .ins()
                    .brif(shared, share, &[], done, &[shared.into()]);
                self.builder.switch_to_block(share);
                let promoted = self.share_function_value(shared)?;
                self.builder.ins().jump(done, &[promoted.into()]);
                self.builder.switch_to_block(done);
                return Ok(Lowered::Scalar(self.builder.block_params(done)[0]));
            }
            let promoted = self.share_function_value(shared)?;
            return Ok(Lowered::Scalar(promoted));
        }
        if place_type.is_function_value() {
            self.retain_function_in_place(shared, nullable)?;
            return Ok(Lowered::Scalar(shared));
        }
        if nullable {
            let retain = self.builder.create_block();
            let done = self.builder.create_block();
            self.builder.ins().brif(shared, retain, &[], done, &[]);
            self.builder.switch_to_block(retain);
            crate::glue::retain_share(&mut self.builder, shared);
            self.builder.ins().jump(done, &[]);
            self.builder.switch_to_block(done);
        } else {
            crate::glue::retain_share(&mut self.builder, shared);
        }
        Ok(Lowered::Scalar(shared))
    }

    /// Lowers `Rvalue::WeakMake(place)`: creates or retains the weak cell for the nullable class
    /// or interface value at `place` (`weak-references` D1).
    fn weak_make(&mut self, place: &Place) -> Result<Lowered, BackendError> {
        let place_type = place.ty(self.body, self.types());
        let value = self.read_place(place)?.scalar()?;
        let entry = if place_type.is_word() {
            "prism_rt_weak_make_word"
        } else {
            "prism_rt_weak_make"
        };
        let cell = self.call_runtime(entry, &[value])?[0];
        Ok(Lowered::Scalar(cell))
    }

    /// Lowers `Rvalue::WeakRead(place)`: inline fast path reading a weak cell and retaining its
    /// live target (`weak-references` D1, D7: <= 12 instructions on aarch64), falling back to the
    /// runtime entry when the body has reached its in-line join budget.
    fn weak_read(&mut self, place: &Place) -> Result<Lowered, BackendError> {
        let place_type = place.ty(self.body, self.types());
        let storage = self.read_place(place)?.scalar()?;
        let pointer = self.pointer();
        let flags = MemFlagsData::trusted();
        if place_type.is_word() {
            if !self.take_in_line_join() {
                let value = self.call_runtime("prism_rt_weak_read_word", &[storage])?[0];
                return Ok(Lowered::Scalar(value));
            }
            let zero = self.builder.ins().iconst(pointer, 0);
            let check_cell = self.builder.create_block();
            let deref_cell = self.builder.create_block();
            let retain_target = self.builder.create_block();
            let done = self.builder.create_block();
            self.builder.append_block_param(retain_target, pointer);
            self.builder.append_block_param(done, pointer);
            let reference = crate::word::is_reference(&mut self.builder, storage);
            self.builder
                .ins()
                .brif(reference, check_cell, &[], done, &[storage.into()]);
            self.builder.seal_block(check_cell);
            self.builder.switch_to_block(check_cell);
            let descriptor = self.builder.ins().load(pointer, flags, storage, -8);
            let weak_sym = self
                .context
                .runtime_data(prism_runtime::WEAK_CELL_DESCRIPTOR_SYMBOL)?;
            let weak_desc = self.data(weak_sym);
            let is_cell = self.builder.ins().icmp(IntCC::Equal, descriptor, weak_desc);
            self.builder
                .ins()
                .brif(is_cell, deref_cell, &[], retain_target, &[storage.into()]);
            self.builder.seal_block(deref_cell);
            self.builder.switch_to_block(deref_cell);
            let target = self.builder.ins().load(pointer, flags, storage, 0);
            self.builder.ins().brif(
                target,
                retain_target,
                &[target.into()],
                done,
                &[zero.into()],
            );
            self.builder.seal_block(retain_target);
            self.builder.switch_to_block(retain_target);
            let live = self.builder.block_params(retain_target)[0];
            crate::glue::retain_share(&mut self.builder, live);
            self.builder.ins().jump(done, &[live.into()]);
            self.builder.seal_block(done);
            self.builder.switch_to_block(done);
            return Ok(Lowered::Scalar(self.builder.block_params(done)[0]));
        }
        if !self.take_in_line_join() {
            let value = self.call_runtime("prism_rt_weak_read", &[storage])?[0];
            return Ok(Lowered::Scalar(value));
        }
        let zero = self.builder.ins().iconst(pointer, 0);
        let check_target = self.builder.create_block();
        let retain = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.append_block_param(done, pointer);
        self.builder
            .ins()
            .brif(storage, check_target, &[], done, &[zero.into()]);
        self.builder.seal_block(check_target);
        self.builder.switch_to_block(check_target);
        let target = self.builder.ins().load(pointer, flags, storage, 0);
        self.builder
            .ins()
            .brif(target, retain, &[], done, &[zero.into()]);
        self.builder.seal_block(retain);
        self.builder.switch_to_block(retain);
        crate::glue::retain_share(&mut self.builder, target);
        self.builder.ins().jump(done, &[target.into()]);
        self.builder.seal_block(done);
        self.builder.switch_to_block(done);
        Ok(Lowered::Scalar(self.builder.block_params(done)[0]))
    }

    /// Takes a promoting share of the non-null function value `shared` (D3, D11 of
    /// `shared-function-values`): tests `FRAME_BIT | PART_FLAG` in one bitmask so sharing an
    /// ordinary heap or static closure increments its count word with zero calls, and calls
    /// `prism_rt_closure_share` on a cold block when the object lives in a frame or is a part
    /// closure. Falls back directly to `prism_rt_closure_share` when the body has reached its
    /// in-line join budget.
    fn share_function_value(&mut self, shared: Value) -> Result<Value, BackendError> {
        if !self.take_in_line_join() {
            return Ok(self.call_runtime(crate::glue::SHARE_CLOSURE, &[shared])?[0]);
        }
        let pointer = self.pointer();
        let flags = MemFlagsData::trusted();
        let offset = -(prism_runtime::HEADER_SIZE as i32);
        let count = self.builder.ins().load(types::I64, flags, shared, offset);
        let special = self.builder.ins().band_imm_s(
            count,
            (prism_runtime::FRAME_BIT | prism_runtime::PART_FLAG) as i64,
        );
        let slow = self.builder.create_block();
        let retain = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.set_cold_block(slow);
        self.builder.append_block_param(done, pointer);
        self.builder.ins().brif(special, slow, &[], retain, &[]);
        self.builder.seal_block(retain);
        self.builder.switch_to_block(retain);
        let next = self
            .builder
            .ins()
            .iadd_imm_s(count, prism_runtime::ONE_REFERENCE as i64);
        self.builder.ins().store(flags, next, shared, offset);
        self.builder.ins().jump(done, &[shared.into()]);
        self.builder.seal_block(slow);
        self.builder.switch_to_block(slow);
        let promoted = self.call_runtime(crate::glue::SHARE_CLOSURE, &[shared])?[0];
        self.builder.ins().jump(done, &[promoted.into()]);
        self.builder.seal_block(done);
        self.builder.switch_to_block(done);
        Ok(self.builder.block_params(done)[0])
    }

    /// Retains a function value (or `null` when `nullable`) in place without promoting a frame
    /// object (D11 of `shared-function-values`): increments the closure's count word, and when
    /// `PART_FLAG` is set also increments its owner's count word.
    fn retain_function_in_place(
        &mut self,
        shared: Value,
        nullable: bool,
    ) -> Result<(), BackendError> {
        if nullable {
            let retain = self.builder.create_block();
            let done = self.builder.create_block();
            self.builder.ins().brif(shared, retain, &[], done, &[]);
            self.builder.seal_block(retain);
            self.builder.switch_to_block(retain);
            self.retain_function_in_place(shared, false)?;
            self.builder.ins().jump(done, &[]);
            self.builder.seal_block(done);
            self.builder.switch_to_block(done);
            return Ok(());
        }
        if !self.take_in_line_join() {
            self.call_runtime(crate::glue::RETAIN_CLOSURE_IN_PLACE, &[shared])?;
            return Ok(());
        }
        let flags = MemFlagsData::trusted();
        let offset = -(prism_runtime::HEADER_SIZE as i32);
        let count = self.builder.ins().load(types::I64, flags, shared, offset);
        let next = self
            .builder
            .ins()
            .iadd_imm_s(count, prism_runtime::ONE_REFERENCE as i64);
        self.builder.ins().store(flags, next, shared, offset);
        let is_part = self
            .builder
            .ins()
            .band_imm_s(count, prism_runtime::PART_FLAG as i64);
        let retain_owner = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.set_cold_block(retain_owner);
        self.builder
            .ins()
            .brif(is_part, retain_owner, &[], done, &[]);
        self.builder.seal_block(retain_owner);
        self.builder.switch_to_block(retain_owner);
        let pointer = self.pointer();
        let owner = self.builder.ins().load(pointer, flags, shared, 0);
        crate::glue::retain_share(&mut self.builder, owner);
        self.builder.ins().jump(done, &[]);
        self.builder.seal_block(done);
        self.builder.switch_to_block(done);
        Ok(())
    }

    /// Whether `place` is a lent argument of the body, or its payload: a reference the
    /// caller holds for the whole call (D3 of `count-optimizer`).
    fn is_lent_argument_place(&self, place: &Place) -> bool {
        !place.projections.contains(&Projection::Deref)
            && prism_mir::counts::is_lent_argument(self.body, place.local)
            && self.is_lent(place.local)
    }

    /// Whether moving `place` into an owned position must take a share: a lent argument (or
    /// its payload) or a lent static / unowning framed closure local.
    fn is_lent_share_place(&self, place: &Place) -> bool {
        if self.is_lent_argument_place(place) {
            return true;
        }
        place.projections.is_empty()
            && matches!(
                self.counts.closure_kind(place.local),
                prism_mir::counts::FrameClosureKind::Static
                    | prism_mir::counts::FrameClosureKind::DescribedUnowning
                    | prism_mir::counts::FrameClosureKind::Kept
            )
    }

    /// Whether sharing `source` into `destination` is a frame-local copy of a borrowing
    /// closure or inline parameter (`shared-function-values` D4/D5): `check_inline_parameters`
    /// guarantees an inline parameter never leaves this frame, so forwarding it through a
    /// temporary retains heap closures without attempting to promote a borrowing frame closure.
    fn is_frame_local_borrowing_function_share(&self, destination: &Place, source: &Place) -> bool {
        let Some(dest_local) = destination.as_local() else {
            return false;
        };
        matches!(
            self.body.locals[dest_local].kind,
            LocalKind::User | LocalKind::Temporary
        ) && prism_mir::counts::is_direct_borrowing_place(self.body, source)
            && self.counts.is_borrowing_local(source.local)
    }

    /// The value of the argument `argument` of a call that lends it (D4 of
    /// `count-optimizer`): the reference itself, which the caller goes on holding. What it
    /// moves is held across the call and released after it (`self.held`); a literal and a
    /// lent local hold no count to release.
    fn lent_argument(&mut self, argument: &Operand, span: Span) -> Result<Lowered, BackendError> {
        match argument {
            Operand::Constant(Constant::String(text)) => {
                Ok(Lowered::Scalar(self.borrowed_string_literal(text)?))
            }
            Operand::Constant(Constant::KProperty { module, id, name }) => Ok(Lowered::Scalar(
                self.borrowed_kproperty_object(module, *id, name)?,
            )),
            Operand::Move(place, read) => {
                let outer = std::mem::replace(&mut self.span, *read);
                let value = self.read_place(place);
                self.span = outer;
                let lent =
                    !place.projections.contains(&Projection::Deref) && self.is_lent(place.local);
                if !lent {
                    self.held.push(place.clone());
                }
                value
            }
            other => self.argument(other, span),
        }
    }

    /// Releases what the call just lowered was lent, once it returned (D4 of
    /// `count-optimizer`): each as a drop of its place would, its record cleared first.
    fn release_held(&mut self) -> Result<(), BackendError> {
        if self.held.is_empty() {
            return Ok(());
        }
        for place in std::mem::take(&mut self.held) {
            if self.shadow.is_some() {
                if let Some(local) = crate::shadow::owned_local(&place) {
                    self.clear_record(local)?;
                }
            }
            let ty = place.ty(self.body, self.types());
            self.drop_value(&place, &ty)?;
        }
        Ok(())
    }

    fn rvalue(
        &mut self,
        destination: &Place,
        rvalue: &Rvalue,
        span: Span,
    ) -> Result<Lowered, BackendError> {
        match rvalue {
            Rvalue::Use(operand) | Rvalue::Subtype(operand) => self.operand(operand, span),
            Rvalue::Box(operand) => self.lower_box(operand, span),
            Rvalue::IsType(operand, ty) => self.lower_is_type(operand, ty, span),
            Rvalue::Borrow { place, .. } => Ok(Lowered::Scalar(self.address(place)?)),
            Rvalue::Discriminant(place) => Ok(Lowered::Scalar(self.discriminant(place)?)),
            // Another reference to the object at the place (D3 of `classes`, D3 of
            // `shared-function-values`): a function value promotes a frame closure; any other
            // share grows its count by one in place, unless the word is `null`.
            Rvalue::Share(place) => {
                let promote = !self.is_frame_local_borrowing_function_share(destination, place)
                    && !destination
                        .as_local()
                        .is_some_and(|local| self.counts.is_callee_hold(local));
                self.share_with(place, promote)
            }
            Rvalue::WeakMake(place) => self.weak_make(place),
            Rvalue::WeakRead(place) => self.weak_read(place),
            Rvalue::Binary(operator, left, right) => {
                let ty = self
                    .operand_type(left)
                    .ok_or_else(|| BackendError::new("operand of unknown type"))?;
                let left = self.operand(left, span)?;
                let right = self.operand(right, span)?;
                let structural = !(ty.is_scalar() || ty == Type::Unit);
                match operator {
                    BinaryOperator::Equal if structural => {
                        Ok(Lowered::Scalar(self.equality(&ty, left, right)?))
                    }
                    BinaryOperator::NotEqual if structural => {
                        let equal = self.equality(&ty, left, right)?;
                        Ok(Lowered::Scalar(self.builder.ins().bxor_imm_s(equal, 1)))
                    }
                    // One object, whatever `equals` says: the references of class values, and
                    // the runtime's identity of words (D15 of `interfaces-and-inheritance`).
                    BinaryOperator::Identical | BinaryOperator::NotIdentical => {
                        // Strings have no identity apart from their value: `===` is `==` on
                        // them (D14 of `strings-as-objects`), as on words that hold them.
                        let mut peeled = &ty;
                        while let Type::Reference { inner, .. } = peeled {
                            peeled = inner;
                        }
                        let identical = if peeled.is_string_value() {
                            self.equality(&ty, left, right)?
                        } else {
                            self.identity(&ty, left, right)?
                        };
                        Ok(Lowered::Scalar(if *operator == BinaryOperator::Identical {
                            identical
                        } else {
                            self.builder.ins().bxor_imm_s(identical, 1)
                        }))
                    }
                    _ => self.binary(*operator, &ty, left, right, span),
                }
            }
            // Change words: plain machine operations, without overflow checks (D20 of
            // `compose-transform`).
            Rvalue::Bits(operator, left, right) => {
                let left = self.operand(left, span)?.scalar()?;
                let right = self.operand(right, span)?.scalar()?;
                Ok(Lowered::Scalar(match operator {
                    prism_mir::BitOperator::And => self.builder.ins().band(left, right),
                    prism_mir::BitOperator::Or => self.builder.ins().bor(left, right),
                    prism_mir::BitOperator::ShiftLeft => self.builder.ins().ishl(left, right),
                    prism_mir::BitOperator::ShiftRight => self.builder.ins().ushr(left, right),
                    prism_mir::BitOperator::Xor => self.builder.ins().bxor(left, right),
                    prism_mir::BitOperator::ShiftRightArithmetic => {
                        self.builder.ins().sshr(left, right)
                    }
                }))
            }
            Rvalue::Unary(operator, operand) => {
                let ty = self
                    .operand_type(operand)
                    .ok_or_else(|| BackendError::new("operand of unknown type"))?;
                let value = self.operand(operand, span)?.scalar()?;
                Ok(Lowered::Scalar(match (operator, ty) {
                    (UnaryOperator::Not, _) => self.builder.ins().bxor_imm_s(value, 1),
                    (UnaryOperator::Negate, Type::Float | Type::Double) => {
                        self.builder.ins().fneg(value)
                    }
                    // Every integer negation wraps (D2 of `numeric-tower`).
                    (UnaryOperator::Negate, _) => self.builder.ins().ineg(value),
                }))
            }
            Rvalue::Convert(operand) => {
                let from = self
                    .operand_type(operand)
                    .ok_or_else(|| BackendError::new("operand of unknown type"))?;
                let to = destination.ty(self.body, self.types());
                let value = self.operand(operand, span)?.scalar()?;
                Ok(Lowered::Scalar(self.convert(value, &from, &to)?))
            }
            Rvalue::CaughtError => {
                let err = *self.caught_errors.get(&self.current_block).ok_or_else(|| {
                    BackendError::new("caught_error outside a ProtectedCall on_error block")
                })?;
                Ok(Lowered::Scalar(err))
            }
            Rvalue::ErrorMatches(place, class) => self.lower_error_matches(place, class),
            Rvalue::ErrorIsFatal(place) => self.lower_error_is_fatal(place),
            Rvalue::TakeNullable(_) => Err(BackendError::new("take_nullable lowered in assign")),
            other => Err(BackendError::new(format!(
                "unsupported rvalue {:?} for {:?}",
                other, destination
            ))),
        }
    }

    /// The variant index of an enum place, or the tag of a nullable one, as an `Int` (D11).
    fn discriminant(&mut self, place: &Place) -> Result<Value, BackendError> {
        let ty = place.ty(self.body, self.types());
        let tag = match &ty {
            Type::Nullable(inner) if is_pointer(inner) => {
                let value = self.read_place(place)?.scalar()?;
                self.builder.ins().icmp_imm_s(IntCC::NotEqual, value, 0)
            }
            Type::Nullable(_) => {
                let address = self.address(place)?;
                self.builder.ins().load(types::I8, aligned(), address, 0)
            }
            Type::Enum { .. } => {
                let layout = self.layout(&ty)?;
                let Shape::Enum { tag, .. } = layout.shape else {
                    return Err(BackendError::new(format!("discriminant of {}", ty)));
                };
                let address = self.address(place)?;
                self.builder.ins().load(tag, aligned(), address, 0)
            }
            // An enum class's value is its ordinal (D9 of `data-enum-sealed`).
            Type::EnumClass(_) => self.read_place(place)?.scalar()?,
            other => return Err(BackendError::new(format!("discriminant of {}", other))),
        };
        // A discriminant is an `Int`; a tag has at most 32 bits.
        Ok(if self.builder.func.dfg.value_type(tag) == INT {
            tag
        } else {
            self.builder.ins().uextend(INT, tag)
        })
    }

    // Equality.

    /// `left == right` over values of `ty`, as a `Bool`, expanded inline up to the boxes whose
    /// contents compare in equality glue ([`crate::equality`]).
    fn equality(
        &mut self,
        ty: &Type,
        left: Lowered,
        right: Lowered,
    ) -> Result<Value, BackendError> {
        let mut comparison = Comparison::new(
            &mut self.builder,
            &mut *self.context,
            &mut self.compared_functions,
        );
        comparison.equality(ty, left.compared(), right.compared())
    }

    /// `left === right` over values of `ty`, as a `Bool`: the references of class values, `null`
    /// being 0, and the runtime's identity of words (D15 of `interfaces-and-inheritance`).
    fn identity(
        &mut self,
        ty: &Type,
        left: Lowered,
        right: Lowered,
    ) -> Result<Value, BackendError> {
        let (mut left, mut right) = (left.scalar()?, right.scalar()?);
        // The operands may be borrows of the values compared, including a nullable borrow
        // `(&T)?` made when viewing a `T?` for comparison: read through them.
        let mut ty = ty;
        if let Type::Nullable(inner) = ty {
            if matches!(inner.as_ref(), Type::Reference { .. }) {
                let mut depth = 0usize;
                let mut peeled = inner.as_ref();
                while let Type::Reference { inner: next, .. } = peeled {
                    depth += 1;
                    peeled = next;
                }
                left = self.deref_nullable_reference(left, depth);
                right = self.deref_nullable_reference(right, depth);
                ty = peeled;
            }
        }
        while let Type::Reference { inner, .. } = ty {
            left = self.builder.ins().load(types::I64, aligned(), left, 0);
            right = self.builder.ins().load(types::I64, aligned(), right, 0);
            ty = inner;
        }
        let word = ty.is_word() || matches!(ty, Type::Nullable(inner) if inner.is_word());
        if word && !self.take_in_line_join() {
            let function = self.runtime_function("prism_rt_word_identical")?;
            let call = self.builder.ins().call(function, &[left, right]);
            return Ok(self.builder.inst_results(call)[0]);
        }
        if word {
            // Two equal words are one value, which the runtime's answer would say too: only
            // different words (two boxes of one number) need its call.
            let different = self.builder.create_block();
            let done = self.builder.create_block();
            self.builder.append_block_param(done, types::I8);
            let equal = self.builder.ins().icmp(IntCC::Equal, left, right);
            let yes = self.builder.ins().iconst(types::I8, 1);
            self.builder
                .ins()
                .brif(equal, done, &[yes.into()], different, &[]);
            self.builder.seal_block(different);
            self.builder.switch_to_block(different);
            let function = self.runtime_function("prism_rt_word_identical")?;
            let call = self.builder.ins().call(function, &[left, right]);
            let answer = self.builder.inst_results(call)[0];
            self.builder.ins().jump(done, &[answer.into()]);
            self.builder.seal_block(done);
            self.builder.switch_to_block(done);
            return Ok(self.builder.block_params(done)[0]);
        }
        Ok(self.builder.ins().icmp(IntCC::Equal, left, right))
    }

    /// Reads the scalar pointer or word out of a nullable reference `(&T)?` (nested `depth`
    /// references deep): yields `0` when null, otherwise loads `depth` times.
    fn deref_nullable_reference(&mut self, value: Value, depth: usize) -> Value {
        let is_null = self.builder.ins().icmp_imm_s(IntCC::Equal, value, 0);
        let load_block = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.append_block_param(done, types::I64);
        let zero = self.builder.ins().iconst(types::I64, 0);
        self.builder
            .ins()
            .brif(is_null, done, &[zero.into()], load_block, &[]);
        self.builder.seal_block(load_block);
        self.builder.switch_to_block(load_block);
        let mut loaded = value;
        for _ in 0..depth {
            loaded = self.builder.ins().load(types::I64, aligned(), loaded, 0);
        }
        self.builder.ins().jump(done, &[loaded.into()]);
        self.builder.seal_block(done);
        self.builder.switch_to_block(done);
        self.builder.block_params(done)[0]
    }

    fn binary(
        &mut self,
        operator: BinaryOperator,
        ty: &Type,
        left: Lowered,
        right: Lowered,
        span: Span,
    ) -> Result<Lowered, BackendError> {
        if matches!(ty, Type::Unit) {
            // `()` equals `()`.
            let equal = matches!(
                operator,
                BinaryOperator::Equal
                    | BinaryOperator::LessOrEqual
                    | BinaryOperator::GreaterOrEqual
            );
            return Ok(Lowered::Scalar(
                self.builder.ins().iconst(types::I8, i64::from(equal)),
            ));
        }
        let (left, right) = (left.scalar()?, right.scalar()?);
        let ins = self.builder.ins();
        let value = match (ty, operator) {
            (Type::Float | Type::Double, BinaryOperator::Add) => ins.fadd(left, right),
            (Type::Float | Type::Double, BinaryOperator::Subtract) => ins.fsub(left, right),
            (Type::Float | Type::Double, BinaryOperator::Multiply) => ins.fmul(left, right),
            (Type::Float | Type::Double, BinaryOperator::Divide) => ins.fdiv(left, right),
            (Type::Float | Type::Double, BinaryOperator::Remainder) => {
                let name = if *ty == Type::Float {
                    "prism_rt_float_remainder"
                } else {
                    "prism_rt_double_remainder"
                };
                let function = self.runtime_function(name)?;
                let call = self.builder.ins().call(function, &[left, right]);
                self.builder.inst_results(call)[0]
            }
            (Type::Float | Type::Double, comparison) => {
                ins.fcmp(float_condition(comparison)?, left, right)
            }
            (ty, operator) if ty.is_integer() => {
                return self.integer_binary(operator, ty, left, right, span);
            }
            (Type::Char, comparison) => ins.icmp(signed_condition(comparison)?, left, right),
            // Entries of an enum class compare by ordinal (D9 of `data-enum-sealed`).
            (Type::EnumClass(_), comparison) => {
                ins.icmp(signed_condition(comparison)?, left, right)
            }
            (Type::Bool, comparison) => ins.icmp(unsigned_condition(comparison)?, left, right),
            (other, operator) => {
                return Err(BackendError::new(format!(
                    "unsupported operator {} on {}",
                    operator.as_str(),
                    other
                )))
            }
        };
        Ok(Lowered::Scalar(value))
    }

    /// The `Int` `value` as a machine word, sign-extended (D9 of `numeric-tower`): what an index
    /// is compared and offset as, and what the runtime's word-sized entry points take.
    fn int_to_word(&mut self, value: Value) -> Value {
        let pointer = self.pointer();
        if self.builder.func.dfg.value_type(value) == pointer {
            value
        } else {
            self.builder.ins().sextend(pointer, value)
        }
    }

    /// `left operator right` of the integer type `ty` (D2 of `numeric-tower`): `+`, `-` and
    /// `*` wrap; `/` and `%` by zero raise the located error, and the smallest value divided by
    /// -1 is itself, its remainder 0, where the machine's division would trap.
    fn integer_binary(
        &mut self,
        operator: BinaryOperator,
        _ty: &Type,
        left: Value,
        right: Value,
        span: Span,
    ) -> Result<Lowered, BackendError> {
        let machine = self.builder.func.dfg.value_type(left);
        let value = match operator {
            BinaryOperator::Add => self.builder.ins().iadd(left, right),
            BinaryOperator::Subtract => self.builder.ins().isub(left, right),
            BinaryOperator::Multiply => self.builder.ins().imul(left, right),
            BinaryOperator::Divide => {
                let zero = self.builder.ins().icmp_imm_s(IntCC::Equal, right, 0);
                self.check(zero, PanicKind::DivisionByZero, "", span)?;
                let minus_one = self.builder.ins().icmp_imm_s(IntCC::Equal, right, -1);
                // Dividing by 1 instead of -1 and negating gives the wrapped quotient without
                // the machine's trap on the smallest value.
                let one = self.builder.ins().iconst(machine, 1);
                let divisor = self.builder.ins().select(minus_one, one, right);
                let quotient = self.builder.ins().sdiv(left, divisor);
                let negated = self.builder.ins().ineg(left);
                self.builder.ins().select(minus_one, negated, quotient)
            }
            BinaryOperator::Remainder => {
                let zero = self.builder.ins().icmp_imm_s(IntCC::Equal, right, 0);
                self.check(zero, PanicKind::DivisionByZero, "", span)?;
                // `x % -1` is 0, which `x % 1` also gives without the hardware trap of the
                // smallest value divided by -1.
                let minus_one = self.builder.ins().icmp_imm_s(IntCC::Equal, right, -1);
                let one = self.builder.ins().iconst(machine, 1);
                let divisor = self.builder.ins().select(minus_one, one, right);
                self.builder.ins().srem(left, divisor)
            }
            comparison => self
                .builder
                .ins()
                .icmp(signed_condition(comparison)?, left, right),
        };
        Ok(Lowered::Scalar(value))
    }

    /// `value`, of the number or `Char` type `from`, converted to `to` (D4 and D8 of
    /// `numeric-tower`): the low bits of an integer, sign-extended when it widens, a `Char`'s
    /// code zero-extended and an integer's low 16 bits as a `Char`; the nearest floating-point
    /// value of an integer; a floating-point value truncated toward zero, saturating, NaN
    /// giving 0; and `Float` and `Double` widened exactly or narrowed to the nearest.
    fn convert(&mut self, value: Value, from: &Type, to: &Type) -> Result<Value, BackendError> {
        let pointer = self.pointer();
        let machine = |ty: &Type| {
            machine_type(ty, pointer)
                .ok_or_else(|| BackendError::new(format!("a conversion of {}", ty)))
        };
        let (source, target) = (machine(from)?, machine(to)?);
        let ins = self.builder.ins();
        Ok(match (from.is_floating_point(), to.is_floating_point()) {
            (false, false) => {
                let value = if source == target {
                    value
                } else if source.bits() > target.bits() {
                    ins.ireduce(target, value)
                } else if *from == Type::Char {
                    ins.uextend(target, value)
                } else {
                    ins.sextend(target, value)
                };
                if *to == Type::Char {
                    self.builder.ins().band_imm_u(value, 0xFFFF)
                } else {
                    value
                }
            }
            (false, true) => ins.fcvt_from_sint(target, value),
            (true, false) => ins.fcvt_to_sint_sat(target, value),
            (true, true) if source.bits() < target.bits() => ins.fpromote(target, value),
            (true, true) if source.bits() > target.bits() => ins.fdemote(target, value),
            (true, true) => value,
        })
    }

    /// The address of the data object `id`.
    fn data(&mut self, id: DataId) -> Value {
        let pointer = self.pointer();
        let global = *self
            .globals
            .entry(id)
            .or_insert_with(|| data_global(self.builder.func, id));
        self.builder.ins().symbol_value(pointer, global)
    }

    // Runtime calls and errors.

    fn runtime_function(&mut self, name: &'static str) -> Result<ir::FuncRef, BackendError> {
        if let Some(function) = self.runtime.get(name) {
            return Ok(*function);
        }
        let id: FuncId = self.context.runtime_function(name)?;
        let function = self
            .context
            .module
            .declare_func_in_func(id, self.builder.func);
        self.runtime.insert(name, function);
        Ok(function)
    }

    /// Calls the glue of `kind` for `ty`, which owns storage, on `arguments`.
    fn call_glue(
        &mut self,
        kind: GlueKind,
        ty: &Type,
        arguments: &[Value],
    ) -> Result<(), BackendError> {
        // A share's clone, and a string's, is written in place, without glue
        // (`clone_share_inline`).
        if let (
            GlueKind::Clone,
            Type::Rc(_) | Type::String | Type::WordArray | Type::IntArray,
            [destination, source],
        ) = (kind, ty, arguments)
        {
            crate::glue::clone_share_inline(
                &mut self.builder,
                self.context.pointer,
                *destination,
                *source,
            );
            return Ok(());
        }
        let glue = self
            .context
            .glue(kind, ty)?
            .ok_or_else(|| BackendError::new(format!("no glue for {}", ty)))?;
        let reference = match self.glue.get(&glue) {
            Some(reference) => *reference,
            None => {
                let reference = self.context.glue_reference(glue, self.builder.func)?;
                self.glue.insert(glue, reference);
                reference
            }
        };
        self.builder.ins().call(reference, arguments);
        Ok(())
    }

    /// Continues in a new block when `condition` is false, and raises the runtime error `kind`
    /// at `span` in a cold block when it is true.
    fn check(
        &mut self,
        condition: Value,
        kind: PanicKind,
        detail: &str,
        span: Span,
    ) -> Result<(), BackendError> {
        let failure = self.defer_raise(kind, detail, span);
        let success = self.builder.create_block();
        self.builder
            .ins()
            .brif(condition, failure, &[], success, &[]);
        self.builder.switch_to_block(success);
        Ok(())
    }

    /// A cold block that raises `kind` at `span`, filled once the body is lowered.
    fn defer_raise(&mut self, kind: PanicKind, detail: &str, span: Span) -> Block {
        let block = self.builder.create_block();
        self.builder.set_cold_block(block);
        self.deferred_raises.push(DeferredRaise {
            block,
            kind,
            detail: detail.to_string(),
            span,
        });
        block
    }

    /// The address of the location record of `span`, as raise entries take it: in a body with
    /// a caller location, the caller's (D6 of `library-state`).
    fn location_record(&mut self, span: Span) -> Result<Value, BackendError> {
        match self.caller_location()? {
            Some(record) => Ok(record),
            None => {
                let record = self.context.error_location(span.line, span.column)?;
                Ok(self.data(record))
            }
        }
    }

    /// The address and length of the static text `detail` of a raised error: no data object
    /// for an empty one.
    fn raise_text(&mut self, detail: &str) -> Result<(Value, Value), BackendError> {
        let pointer = self.pointer();
        let length = self.builder.ins().iconst(pointer, detail.len() as i64);
        if detail.is_empty() {
            return Ok((self.builder.ins().iconst(pointer, 0), length));
        }
        let text = self.context.text(detail)?;
        Ok((self.data(text), length))
    }

    /// Raises the error `kind` with the static text `detail` at `span`, ending the block: the
    /// raise entry makes the error and unwinds (D9 of `error-unwinding`).
    fn raise(&mut self, kind: PanicKind, detail: &str, span: Span) -> Result<(), BackendError> {
        let kind = self
            .builder
            .ins()
            .iconst(types::I32, i64::from(kind as u32));
        let (text, length) = self.raise_text(detail)?;
        let record = self.location_record(span)?;
        self.call_runtime("prism_rt_raise", &[kind, text, length, record])?;
        self.builder.ins().trap(UNREACHABLE);
        Ok(())
    }

    /// Raises "stack overflow" at the body's declaration when the stack pointer is below the
    /// runtime's stack limit (D27), before the body runs. The fast path is one load, one
    /// comparison and one branch. Its cold path asks the runtime first, which applies a pending
    /// reload when the limit held the reload interrupt and then lets the body run (D3 of
    /// `hot-reload`).
    fn check_stack(&mut self) -> Result<(), BackendError> {
        let pointer = self.pointer();
        let limit = self.context.stack_limit()?;
        let limit_address = self.data(limit);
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
        let resume = self.builder.create_block();
        self.builder.set_cold_block(cold);
        self.builder.ins().brif(below, cold, &[], resume, &[]);
        // Each block is sealed once its predecessors are known, so that the arguments read
        // after the check find their values without a parameter on a block left unsealed to
        // the end of the body, which Cranelift's SSA construction removes one at a time, in
        // time proportional to the parameters behind it: quadratic in the arguments.
        self.builder.seal_block(cold);
        self.builder.switch_to_block(cold);
        // One cold block and one call: the runtime answers and, on a stack overflow or
        // the injected error, raises it at the declaration from the unit's one record of
        // its file and the declaration's position (D17 and D19 of `error-returns`, D24 of
        // `error-unwinding`), with the owned arguments recorded. A frame of argument
        // records only is linked on this path alone, and unlinked when the body goes on
        // (D6).
        let cold_only = matches!(
            self.shadow,
            Some(ShadowSlot {
                cold_only: true,
                ..
            })
        );
        if cold_only {
            self.link_shadow()?;
        }
        let file = self.context.error_location(0, 0)?;
        let file = self.data(file);
        let span = self.body.span;
        let position = self.builder.ins().iconst(
            types::I64,
            ((u64::from(span.line) << 32) | u64::from(span.column)) as i64,
        );
        self.call_runtime(
            "prism_rt_stack_check_raise",
            &[stack_pointer, file, position],
        )?;
        if cold_only {
            self.unlink_shadow()?;
        }
        self.builder.ins().jump(resume, &[]);
        self.builder.switch_to_block(resume);
        self.builder.seal_block(resume);
        Ok(())
    }

    /// Fills the cold blocks of the deferred raises: each calls `prism_rt_raise`, which never
    /// returns, with its kind, its text and its location record (D9 of `error-unwinding`).
    fn finish_deferred_raises(&mut self) -> Result<(), BackendError> {
        for raise in std::mem::take(&mut self.deferred_raises) {
            self.builder.switch_to_block(raise.block);
            let kind = self
                .builder
                .ins()
                .iconst(types::I32, i64::from(raise.kind as u32));
            let (text, length) = self.raise_text(&raise.detail)?;
            let record = self.location_record(raise.span)?;
            self.call_runtime("prism_rt_raise", &[kind, text, length, record])?;
            self.builder.ins().trap(UNREACHABLE);
        }
        Ok(())
    }

    // Calls.

    /// Loads the address in the slot of `symbol`.
    fn slot_target(&mut self, symbol: &str) -> Result<Value, BackendError> {
        let pointer = self.pointer();
        let slot = self.context.slot(symbol)?;
        let address = self.data(slot);
        Ok(self
            .builder
            .ins()
            .load(pointer, MemFlagsData::trusted(), address, 0))
    }

    /// The address of the top-level value `path`, through its accessor, raising "read during
    /// its own initialization" at `span` when the accessor returns null.
    fn top_level_value(
        &mut self,
        path: &DeclarationPath,
        span: Span,
    ) -> Result<Value, BackendError> {
        let pointer = self.pointer();
        let target = self.slot_target(&accessor_symbol(path))?;
        let mut accessor = ir::Signature::new(self.context.call_conv);
        accessor.returns.push(ir::AbiParam::new(pointer));
        let signature = self.builder.import_signature(accessor);
        let call = self.builder.ins().call_indirect(signature, target, &[]);
        let address = self.builder.inst_results(call)[0];
        // The accessor gives 0 for a read during the value's own initialization and 1 for a
        // read after the allocation check dropped it (D13 of `drop-and-clone-hooks`): the fast
        // path tests the address once. The cold path tells them apart from the address carried
        // through the frame (`fail_if`): read there as a value of this block, it kept every
        // read's address live to the end of a body of many reads, as in a composable calling
        // thousands of toolkit functions on `Modifier`, which compiled in quadratic time.
        let unavailable = self
            .builder
            .ins()
            .icmp_imm_s(IntCC::UnsignedLessThan, address, 2);
        self.fail_if(unavailable, &[address], |lowering, carried| {
            let dropped = lowering
                .builder
                .ins()
                .icmp_imm_s(IntCC::Equal, carried[0], 1);
            lowering.check(dropped, PanicKind::TopLevelValueDropped, &path.name, span)?;
            lowering.raise(PanicKind::ValueReadDuringInitialization, &path.name, span)?;
            Ok(true)
        })?;
        Ok(address)
    }

    #[allow(clippy::too_many_arguments)]
    fn call(
        &mut self,
        callee: &Callee,
        arguments: &[Operand],
        parameters: &[Type],
        type_arguments: &[Type],
        destination: &Place,
        target: Option<prism_mir::BlockId>,
        span: Span,
    ) -> Result<(), BackendError> {
        let result_type = destination.ty(self.body, self.types());
        // A generic callee's declared parameter types, as its instance for the call's type
        // arguments has them.
        let parameters: Vec<Type> = parameters
            .iter()
            .map(|ty| ty.substitute(type_arguments))
            .collect();
        let parameters = &parameters[..];
        match callee {
            Callee::Function(_)
            | Callee::External(_)
            | Callee::Default { .. }
            | Callee::Dispatched(_)
            | Callee::Value(..) => {
                // A function value is a reference to a closure object: its descriptor is
                // loaded from the object's header, the slot address from the descriptor and
                // the code from the slot, three loads, and the reference is passed after the
                // result address as the code's environment (D1 of `shared-function-values`,
                // D6 of `closures`).
                let function_value = match callee {
                    Callee::Value(place, _) => {
                        let pointer = self.pointer();
                        let reference = self.read_place(place)?.scalar()?;
                        let descriptor = self.builder.ins().load(
                            pointer,
                            aligned(),
                            reference,
                            8 - prism_runtime::HEADER_SIZE as i32,
                        );
                        let slot = self.builder.ins().load(
                            pointer,
                            aligned(),
                            descriptor,
                            prism_runtime::closure::SLOT_OFFSET as i32,
                        );
                        let code =
                            self.builder
                                .ins()
                                .load(pointer, MemFlagsData::trusted(), slot, 0);
                        Some((code, reference))
                    }
                    _ => None,
                };
                let mut values = Vec::new();
                // A result in memory is written through an address passed first: the
                // destination's own when the callee cannot reach it otherwise, else a temporary
                // copied to the destination after the call (D10).
                let mut result_temporary = None;
                if self.is_memory(&result_type) {
                    let direct = destination.projections.is_empty()
                        && !self.borrowed[destination.local.0 as usize]
                        && !arguments.iter().any(|argument| {
                            argument.place().map(|p| p.local) == Some(destination.local)
                        })
                        && !matches!(callee, Callee::Value(place, _)
                            if place.local == destination.local);
                    let address = if direct {
                        self.address(destination)?
                    } else {
                        let address = self.temporary(&result_type)?;
                        result_temporary = Some(address);
                        address
                    };
                    values.push(address);
                }
                if let Some((_, environment)) = function_value {
                    values.push(environment);
                }
                // A Prism body is lent what it does not own of its counted parameters (D3 of
                // `count-optimizer`); the Group-2 `@Keeper` composable-content externals also
                // take their content lent (`external_lent_argument`).
                let follows = prism_mir::counts::follows_conventions(callee);
                let owned_parameters = self.owned_parameters;
                let lent = |index: usize| {
                    let lent_position = if follows {
                        !owned_parameters.owns(index, arguments.len())
                    } else if let Callee::External(path) = callee {
                        prism_mir::counts::external_lent_argument(&path.name, index)
                    } else {
                        false
                    };
                    lent_position
                        && parameters
                            .get(index)
                            .is_some_and(prism_mir::counts::is_counted)
                };
                let mut frame_moves = Vec::new();
                for (index, argument) in arguments.iter().enumerate() {
                    let value = if lent(index) {
                        self.lent_argument(argument, span)?
                    } else if let Some(local) = self.owning_frame_move_local(argument) {
                        let reference = self.read_place(&Place::local(local))?.scalar()?;
                        frame_moves.push((values.len(), local));
                        Lowered::Scalar(reference)
                    } else {
                        self.argument(argument, span)?
                    };
                    match value {
                        Lowered::Empty => {}
                        Lowered::Scalar(value) | Lowered::Memory(value) => values.push(value),
                    }
                }
                for (slot, local) in frame_moves {
                    let moved = self.call_runtime(crate::glue::MOVE_CLOSURE, &[values[slot]])?[0];
                    self.clear_record(local)?;
                    values[slot] = moved;
                }
                // An external is a direct call of the runtime's entry point, declared with the
                // signature its table entry records, which `check_file` compared with the
                // declaration's (D5 of `standard-library`).
                if let Callee::External(path) = callee {
                    let entry = crate::externals::entry_point(&path.name).ok_or_else(|| {
                        BackendError::new(format!("no runtime function {}", path.name))
                    })?;
                    let function = self.runtime_function(entry.name)?;
                    self.clear_moved_operands(arguments)?;
                    let call = self.builder.ins().call(function, &values);
                    if let Some(result) = self.builder.inst_results(call).first().copied() {
                        self.write_place(destination, Lowered::Scalar(result), false)?;
                    }
                    if let Some(temporary) = result_temporary {
                        self.write_place(destination, Lowered::Memory(temporary), false)?;
                    }
                    return self.finish_call(target);
                }
                // `set` and `removeAt` of an `ArrayList` check their index at the caller's
                // line, before the call (task 4.6 of `kotlin-collections`).
                let index_check = match callee {
                    Callee::Dispatched(dispatch) => array_lists::checks_index(
                        &dispatch.member.module,
                        &dispatch.member.name,
                        Some(&dispatch.kind),
                    )
                    .then_some(true),
                    Callee::Function(path) => {
                        array_lists::checks_index(&path.module, &path.name, None).then_some(false)
                    }
                    _ => None,
                };
                // Each fast path is a join; past `IN_LINE_JOINS` of them in a body the call
                // alone is made, so that Cranelift's SSA construction stays linear.
                if let Some(test_class) = index_check {
                    if result_temporary.is_none() && values.len() >= 2 && self.take_in_line_join() {
                        // The members lend what the fast path reads (D3 of
                        // `count-optimizer`): it consumes nothing of the caller's.
                        let owned = |position: usize| {
                            !lent(position)
                                && !matches!(
                                    arguments
                                        .get(position)
                                        .and_then(|argument| self.operand_type(argument)),
                                    Some(Type::Reference { .. }) | None
                                )
                        };
                        let consumed_list = owned(0);
                        let consumed_word = (values.len() == 3 && owned(2)).then(|| values[2]);
                        self.clear_moved_operands(arguments)?;
                        self.array_list_index_check(
                            values[0],
                            values[1],
                            test_class,
                            consumed_list,
                            consumed_word,
                            span,
                        )?;
                    }
                }
                // `get` of a value of the class `ArrayList` itself reads it inline, as the call
                // would, raising at the caller's line (task 4.6 of `kotlin-collections`).
                if let Callee::Function(path) = callee {
                    if path.module == prism_object::ARRAY_LIST_MODULE
                        && path.name == "get"
                        && values.len() == 2
                        && !self.is_memory(&result_type)
                    {
                        let receiver = values[0];
                        let consumed = !lent(0)
                            && !matches!(
                                arguments.first().and_then(|first| self.operand_type(first)),
                                Some(Type::Reference { .. })
                            );
                        self.clear_moved_operands(arguments)?;
                        let value = self.array_list_member(
                            array_lists::ArrayListMember::Get,
                            receiver,
                            &values,
                            consumed,
                            span,
                        )?;
                        self.write_place(destination, Lowered::Scalar(value), false)?;
                        return self.finish_call(target);
                    }
                }
                // `get` and `size` through an interface read an `ArrayList` inline, after its
                // class test, and call through the interface otherwise (D7 of
                // `kotlin-collections`).
                if let Callee::Dispatched(dispatch) = callee {
                    let member = array_lists::ArrayListMember::of(&dispatch.member, &dispatch.kind);
                    let member = member.filter(|_| self.take_in_line_join());
                    if let (Some(member), false) = (member, self.is_memory(&result_type)) {
                        let receiver = values[0];
                        let consumed = !lent(0)
                            && !matches!(
                                arguments.first().and_then(|first| self.operand_type(first)),
                                Some(Type::Reference { .. })
                            );
                        let code = |lowering: &mut Self| {
                            lowering.dispatched_code(dispatch, receiver, span)
                        };
                        let signature = signature(
                            parameters,
                            &result_type,
                            self.context.call_conv,
                            self.pointer(),
                        );
                        self.clear_moved_operands(arguments)?;
                        let fast = self.builder.create_block();
                        let slow = self.builder.create_block();
                        let done = self.builder.create_block();
                        self.array_list_check(receiver, fast, slow)?;
                        self.builder.switch_to_block(fast);
                        let value =
                            self.array_list_member(member, receiver, &values, consumed, span)?;
                        let machine = self.builder.func.dfg.value_type(value);
                        self.builder.append_block_param(done, machine);
                        self.builder.ins().jump(done, &[value.into()]);
                        self.builder.switch_to_block(slow);
                        let target_code = code(self)?;
                        let signature = self.builder.import_signature(signature);
                        let call =
                            self.builder
                                .ins()
                                .call_indirect(signature, target_code, &values);
                        let result = self.builder.inst_results(call)[0];
                        self.builder.ins().jump(done, &[result.into()]);
                        self.builder.switch_to_block(done);
                        let result = self.builder.block_params(done)[0];
                        self.write_place(destination, Lowered::Scalar(result), false)?;
                        return self.finish_call(target);
                    }
                }
                // A dispatched call finds its code in the receiver's tables (D9 of
                // `interfaces-and-inheritance`); the receiver is the first argument after a
                // result address.
                let dispatched = match callee {
                    Callee::Dispatched(dispatch) => {
                        let receiver = values[usize::from(
                            result_temporary.is_some()
                                || (self.is_memory(&result_type) && result_temporary.is_none()),
                        )];
                        Some(self.dispatched_code(dispatch, receiver, span)?)
                    }
                    _ => None,
                };
                let (target, signature) = match function_value {
                    _ if dispatched.is_some() => (
                        dispatched.expect("a dispatched call's code"),
                        signature(
                            parameters,
                            &result_type,
                            self.context.call_conv,
                            self.pointer(),
                        ),
                    ),
                    Some((code, _)) => (
                        code,
                        function_value_signature(
                            parameters,
                            &result_type,
                            self.context.call_conv,
                            self.pointer(),
                        ),
                    ),
                    None => {
                        let symbol = callee_symbol(callee, type_arguments)
                            .expect("a generated function has a symbol");
                        let target = self.slot_target(&symbol)?;
                        let signature = signature(
                            parameters,
                            &result_type,
                            self.context.call_conv,
                            self.pointer(),
                        );
                        (target, signature)
                    }
                };
                let signature = self.builder.import_signature(signature);
                // The callee owns what the call moves from here on, after every operand was
                // evaluated (D4 of `error-unwinding`).
                self.clear_moved_operands(arguments)?;
                let call = self.builder.ins().call_indirect(signature, target, &values);
                let results = self.builder.inst_results(call).to_vec();
                if let Some(result) = results.first().copied() {
                    self.write_place(destination, Lowered::Scalar(result), false)?;
                }
                if let Some(temporary) = result_temporary {
                    self.write_place(destination, Lowered::Memory(temporary), false)?;
                }
            }
            // One more share: the count word plus one reference, in place, and the same
            // reference (D6 of `object-headers`).
            // A string's clone is the same: a string object is immutable and shared (D10 of
            // `strings-as-objects`).
            Callee::Builtin(BuiltinFunction::Clone)
                if matches!(
                    result_type,
                    Type::Rc(_) | Type::String | Type::WordArray | Type::IntArray
                ) =>
            {
                let receiver = self.receiver(arguments, span)?;
                let pointer = self.pointer();
                let shared = self.builder.ins().load(pointer, aligned(), receiver, 0);
                crate::glue::retain_share(&mut self.builder, shared);
                self.write_place(destination, Lowered::Scalar(shared), false)?;
            }
            // A function value's clone is a promoting share, null-safe for `(() -> T)?` (D3 of
            // `shared-function-values`).
            Callee::Builtin(BuiltinFunction::Clone) if result_type.is_function_value() => {
                let receiver = self.receiver(arguments, span)?;
                let pointer = self.pointer();
                let value = self.builder.ins().load(pointer, aligned(), receiver, 0);
                let shared = if matches!(result_type, Type::Nullable(_)) {
                    let share = self.builder.create_block();
                    let done = self.builder.create_block();
                    self.builder.append_block_param(done, pointer);
                    self.builder
                        .ins()
                        .brif(value, share, &[], done, &[value.into()]);
                    self.builder.switch_to_block(share);
                    let promoted = self.share_function_value(value)?;
                    self.builder.ins().jump(done, &[promoted.into()]);
                    self.builder.switch_to_block(done);
                    self.builder.block_params(done)[0]
                } else {
                    self.share_function_value(value)?
                };
                self.write_place(destination, Lowered::Scalar(shared), false)?;
            }
            // A word's clone: one more reference when it is one, counted in place behind one
            // test, and the same word (D10 of `uniform-words`).
            Callee::Builtin(BuiltinFunction::Clone) if result_type.is_word() => {
                let receiver = self.receiver(arguments, span)?;
                let word = self.builder.ins().load(types::I64, aligned(), receiver, 0);
                self.retain_word(word)?;
                self.write_place(destination, Lowered::Scalar(word), false)?;
            }
            Callee::Builtin(BuiltinFunction::Clone)
                if self.context.glue(GlueKind::Clone, &result_type)?.is_some() =>
            {
                // A value that owns storage is cloned by its glue, into the destination, or into
                // memory copied to it when it is a variable (a box).
                let receiver = self.receiver(arguments, span)?;
                match self.location(destination)? {
                    Location::Memory(address) => {
                        self.call_glue(GlueKind::Clone, &result_type, &[address, receiver])?;
                    }
                    _ => {
                        let temporary = self.temporary(&result_type)?;
                        self.call_glue(GlueKind::Clone, &result_type, &[temporary, receiver])?;
                        let clone =
                            self.read_location(Location::Memory(temporary), &result_type)?;
                        self.write_place(destination, clone, false)?;
                    }
                }
            }
            Callee::Builtin(BuiltinFunction::Clone) => {
                // The clone of a value that owns nothing is a copy of the receiver's referent
                // (D15), which may be the destination itself.
                let receiver = self.receiver(arguments, span)?;
                let referent = self.read_location(Location::Memory(receiver), &result_type)?;
                self.write_place(destination, referent, true)?;
            }
            // The members every enum class has, from its static table (D9 of
            // `data-enum-sealed`).
            Callee::Builtin(
                builtin @ (BuiltinFunction::EnumName
                | BuiltinFunction::EnumOrdinal
                | BuiltinFunction::EnumHash
                | BuiltinFunction::EnumCompare
                | BuiltinFunction::EnumValueOf),
            ) => {
                let value =
                    self.enum_builtin(*builtin, arguments, parameters, &result_type, span)?;
                self.write_place(destination, Lowered::Scalar(value), false)?;
            }
            // `toString()`, `hashCode()`, and `equals(other)` on a function value (D8 of
            // `shared-function-values`): receiver arrives as a shared borrow (`&Fn`), so frame
            // or borrowing closures are never promoted.
            Callee::Builtin(
                builtin @ (BuiltinFunction::FunctionText
                | BuiltinFunction::FunctionHash
                | BuiltinFunction::FunctionEquals),
            ) => {
                let pointer = self.pointer();
                let receiver = self.receiver(arguments, span)?;
                let reference = self.builder.ins().load(pointer, aligned(), receiver, 0);
                let result = match builtin {
                    BuiltinFunction::FunctionText => {
                        self.call_runtime("prism_rt_closure_text", &[reference])?[0]
                    }
                    BuiltinFunction::FunctionHash => {
                        self.call_runtime("prism_rt_closure_hash", &[reference])?[0]
                    }
                    BuiltinFunction::FunctionEquals => {
                        let other = arguments
                            .get(1)
                            .ok_or_else(|| BackendError::new("equals without an argument"))?;
                        let other = self.lent_argument(other, span)?.scalar()?;
                        self.call_runtime(
                            "prism_rt_function_value_equals_word",
                            &[reference, other],
                        )?[0]
                    }
                    _ => unreachable!(),
                };
                self.write_place(destination, Lowered::Scalar(result), false)?;
            }
            Callee::Builtin(BuiltinFunction::StringLength) => {
                // The UTF-16 length, a 32-bit word of the string object (D2 of
                // `strings-as-objects`).
                let receiver = arguments
                    .first()
                    .ok_or_else(|| BackendError::new("a string length without a receiver"))?;
                let string = self.string_reference(receiver, span)?;
                let length = self.builder.ins().load(
                    INT,
                    aligned(),
                    string,
                    std::mem::offset_of!(prism_runtime::StringContents, length) as i32,
                );
                self.write_place(destination, Lowered::Scalar(length), false)?;
            }
            Callee::Builtin(BuiltinFunction::StringCharacter) => {
                let receiver = arguments
                    .first()
                    .ok_or_else(|| BackendError::new("a string index without a receiver"))?;
                let string = self.string_reference(receiver, span)?;
                let index = arguments
                    .get(1)
                    .ok_or_else(|| BackendError::new("a string index without an index"))?;
                let index = self.operand(index, span)?.scalar()?;
                let index = self.int_to_word(index);
                // The entry raises an index out of range at the location record (D9 of
                // `error-unwinding`).
                let record = self.location_record(span)?;
                let function = self.runtime_function("prism_rt_string_character")?;
                let call = self.builder.ins().call(function, &[string, index, record]);
                let character = self.builder.inst_results(call)[0];
                self.write_place(destination, Lowered::Scalar(character), false)?;
            }
            Callee::Builtin(
                builtin @ (BuiltinFunction::ArraySize
                | BuiltinFunction::ArrayGet
                | BuiltinFunction::ArraySet
                | BuiltinFunction::ArrayNew
                | BuiltinFunction::ArrayCopyOf
                | BuiltinFunction::ArrayCopyInto
                | BuiltinFunction::ArrayFill),
            ) => {
                let lent = destination
                    .as_local()
                    .is_some_and(|local| self.is_lent(local));
                let value = self.array_builtin(*builtin, arguments, &result_type, lent, span)?;
                if let Some(value) = value {
                    self.write_place(destination, Lowered::Scalar(value), false)?;
                }
            }
            Callee::Builtin(
                builtin @ (BuiltinFunction::IterationForm
                | BuiltinFunction::IterationList
                | BuiltinFunction::ArrayListModifications
                | BuiltinFunction::ArrayListLength
                | BuiltinFunction::ArrayListNext),
            ) => {
                let lent = destination
                    .as_local()
                    .is_some_and(|local| self.is_lent(local));
                let value = self.array_list_builtin(*builtin, arguments, lent, span)?;
                self.write_place(destination, Lowered::Scalar(value), false)?;
            }
            Callee::Builtin(builtin @ (BuiltinFunction::Print | BuiltinFunction::PrintLine)) => {
                let mut values = Vec::new();
                for (argument, ty) in arguments.iter().zip(parameters.iter()) {
                    // A string is printed through a borrow of it: its reference is loaded.
                    if matches!(ty, Type::Reference { inner, .. } if **inner == Type::String) {
                        values.push(self.string_reference(argument, span)?);
                    } else if let Lowered::Scalar(value) = self.operand(argument, span)? {
                        values.push(value);
                    }
                }
                if let (Some(value), Some(ty)) = (values.first(), parameters.first()) {
                    // Every integer is printed by the 64-bit entry, sign-extended (D10 of
                    // `numeric-tower`).
                    let value = match self.builder.func.dfg.value_type(*value) {
                        types::I8 | types::I16 | types::I32 if ty.is_integer() => {
                            self.builder.ins().sextend(types::I64, *value)
                        }
                        _ => *value,
                    };
                    let name = match ty {
                        Type::Byte | Type::Short | Type::Int | Type::Long => "prism_rt_print_int",
                        Type::Float => "prism_rt_print_float",
                        Type::Double => "prism_rt_print_double",
                        Type::Bool => "prism_rt_print_bool",
                        Type::Char => "prism_rt_print_char",
                        // A `String` is printed through a shared borrow of it.
                        Type::Reference { inner, .. } if **inner == Type::String => {
                            "prism_rt_print_string"
                        }
                        other => return Err(BackendError::new(format!("print of {}", other))),
                    };
                    let function = self.runtime_function(name)?;
                    self.builder.ins().call(function, &[value]);
                }
                if *builtin == BuiltinFunction::PrintLine {
                    let function = self.runtime_function("prism_rt_print_newline")?;
                    self.builder.ins().call(function, &[]);
                }
            }
            // The argument is evaluated, then the box allocated and the value moved into it
            // (D3 of `heap-boxes`).
            Callee::Builtin(BuiltinFunction::HeapAllocate) => {
                let Type::Heap(contents) = &result_type else {
                    return Err(BackendError::new(format!(
                        "Heap(...) of type {}",
                        result_type
                    )));
                };
                let argument = arguments
                    .first()
                    .ok_or_else(|| BackendError::new("Heap(...) without an argument"))?;
                let value = self.operand(argument, span)?;
                let layout = self.layout(contents)?;
                let address = allocate_box(self.context, &mut self.builder, &layout)?;
                self.write_location(Location::Memory(address), contents, value, false)?;
                self.write_place(destination, Lowered::Scalar(address), false)?;
            }
            // The argument is evaluated, then the runtime makes the object, counted once, from
            // the descriptor of the contents and the place of the construction, and the value
            // moves into it (D5 of `object-headers`). A body with a caller location passes the
            // one it received, so that a state is created where the program calls
            // `mutableStateOf`, not in the library.
            Callee::Builtin(BuiltinFunction::RcAllocate) => {
                let Type::Rc(contents) = &result_type else {
                    return Err(BackendError::new(format!(
                        "Rc(...) of type {}",
                        result_type
                    )));
                };
                let argument = arguments
                    .first()
                    .ok_or_else(|| BackendError::new("Rc(...) without an argument"))?;
                let value = self.operand(argument, span)?;
                let descriptor = self
                    .context
                    .type_descriptor(contents, DescriptorEntries::OBJECT)?;
                let descriptor = self.data(descriptor);
                let site = match self.caller_location()? {
                    Some(location) => location,
                    None => {
                        let record = self.context.caller_location(span.line, span.column)?;
                        self.data(record)
                    }
                };
                let address =
                    self.call_runtime(crate::glue::ALLOCATE_OBJECT, &[descriptor, site])?[0];
                self.write_location(Location::Memory(address), contents, value, false)?;
                self.write_place(destination, Lowered::Scalar(address), false)?;
            }
            // A shared 24-byte cell for a captured reassigned `var` (D6 of
            // `shared-function-values`): uses one of the two static runtime cell descriptors for
            // every 8-byte word/scalar type, falling back to a typed object descriptor only for
            // 16-byte `Long?`/`Double?`.
            Callee::Builtin(BuiltinFunction::CellAllocate) => {
                let Type::Rc(contents) = &result_type else {
                    return Err(BackendError::new(format!(
                        "cell(...) of type {}",
                        result_type
                    )));
                };
                let argument = arguments
                    .first()
                    .ok_or_else(|| BackendError::new("cell(...) without an argument"))?;
                let value = self.operand(argument, span)?;
                let descriptor = if prism_mir::counts::is_counted(contents) {
                    let symbol = self
                        .context
                        .runtime_data(prism_runtime::WORD_CELL_DESCRIPTOR_SYMBOL)?;
                    self.data(symbol)
                } else if self.layout(contents)?.size <= 8 {
                    let symbol = self
                        .context
                        .runtime_data(prism_runtime::SCALAR_CELL_DESCRIPTOR_SYMBOL)?;
                    self.data(symbol)
                } else {
                    let symbol = self
                        .context
                        .type_descriptor(contents, DescriptorEntries::OBJECT)?;
                    self.data(symbol)
                };
                let site = match self.caller_location()? {
                    Some(location) => location,
                    None => {
                        let record = self.context.caller_location(span.line, span.column)?;
                        self.data(record)
                    }
                };
                let address =
                    self.call_runtime(crate::glue::ALLOCATE_OBJECT, &[descriptor, site])?[0];
                self.write_location(Location::Memory(address), contents, value, false)?;
                self.write_place(destination, Lowered::Scalar(address), false)?;
            }
            // The object of a class, made by its constructor from the descriptor of the
            // class's contents and the location of the constructor's call, its one argument
            // (D12 of `classes`). A zeroed one has its contents cleared, so that every property
            // reads as zero, `false` or `null` until it is initialized (D13): in place, a store
            // per word, when it is small.
            Callee::Builtin(BuiltinFunction::ObjectAllocate { zeroed }) => {
                let Type::Rc(contents) = &result_type else {
                    return Err(BackendError::new(format!(
                        "an object of type {}",
                        result_type
                    )));
                };
                // A class's descriptor follows its directory (D8 of
                // `interfaces-and-inheritance`).
                let descriptor = self.descriptor_address(contents, DescriptorEntries::OBJECT)?;
                let site = match arguments.first() {
                    Some(site) => self.operand(site, span)?.scalar()?,
                    None => {
                        let record = self.context.caller_location(span.line, span.column)?;
                        self.data(record)
                    }
                };
                let size = self.layout(contents)?.size;
                // Below another unit's class the size is the linker's, and the object is
                // always zeroed (D13 of `interfaces-and-inheritance`): by the runtime.
                let in_place = size <= crate::glue::ZEROED_IN_PLACE_LIMIT
                    && self.foreign_base(contents).is_none();
                // Under `error-returns`, an error raised in a constructor between the
                // allocation and the last initialization releases the object, whose drop glue
                // then reads every property: zeroed, each one that is not initialized yet is
                // `null` and skipped. A tagged nullable once hid this by testing for tag 1,
                // which fresh bytes never are; a string is a nullable pointer since
                // `strings-as-objects`, whose fresh bytes are not 0.
                let zeroed =
                    &(*zeroed || crate::glue::owns_storage(contents, &self.context.file.types));
                let allocate = if *zeroed && !in_place {
                    crate::glue::ALLOCATE_OBJECT_ZEROED
                } else {
                    crate::glue::ALLOCATE_OBJECT
                };
                let address = self.call_runtime(allocate, &[descriptor, site])?[0];
                if *zeroed && in_place {
                    self.clear(address, size);
                }
                // `Throwable` and every subclass record the outermost constructor call's location
                // at `THROWABLE_LOCATION_OFFSET` right after allocation (D1 of
                // `exceptions-surface`); non-`Throwable` classes pay nothing.
                if matches!(
                    contents.as_ref(),
                    Type::Struct { id, .. } if self.context.file.types.is_throwable_class(id)
                ) {
                    self.builder.ins().store(
                        MemFlagsData::trusted(),
                        site,
                        address,
                        prism_object::THROWABLE_LOCATION_OFFSET as i32,
                    );
                }
                self.write_place(destination, Lowered::Scalar(address), false)?;
            }
            // The contents move out, and their allocation is freed without dropping them.
            Callee::Builtin(BuiltinFunction::Unbox) => {
                let boxed = arguments
                    .first()
                    .ok_or_else(|| BackendError::new("unbox without a receiver"))?;
                let address = self.operand(boxed, span)?.scalar()?;
                let contents = self.read_location(Location::Memory(address), &result_type)?;
                self.write_place(destination, contents, false)?;
                let layout = self.layout(&result_type)?;
                free_box(self.context, &mut self.builder, address, &layout)?;
            }
            // The equality glue of the instance's type, which every type has (D5 of
            // `library-state`): it compares the two values the borrows reach.
            Callee::Builtin(BuiltinFunction::StructurallyEqual) => {
                let ty = type_arguments.first().ok_or_else(|| {
                    BackendError::new("structurallyEqual without its type argument")
                })?;
                let a = self.argument_value(arguments, 0, span)?.scalar()?;
                let b = self.argument_value(arguments, 1, span)?.scalar()?;
                let glue = self.context.equality(ty)?;
                let reference = self.context.glue_reference(glue, self.builder.func)?;
                let call = self.builder.ins().call(reference, &[a, b]);
                let equal = self.builder.inst_results(call)[0];
                self.write_place(destination, Lowered::Scalar(equal), false)?;
            }
            // The value moves into the compose runtime with its type's record, which drops it
            // when its readers have recomposed (D13 of `library-state`); the record holds no
            // equality glue, which keeping never uses.
            Callee::Builtin(BuiltinFunction::KeepForReaders) => {
                let ty = type_arguments
                    .first()
                    .ok_or_else(|| BackendError::new("keepForReaders without its type argument"))?;
                let slot_type = self.context.type_descriptor(ty, DescriptorEntries::KEPT)?;
                let slot_type = self.data(slot_type);
                let value = self.slot_value(&arguments[0], ty, span)?;
                let record = self.argument_value(arguments, 1, span)?.scalar()?;
                self.call_runtime(
                    "prism_compose_keep_for_readers",
                    &[record, slot_type, value],
                )?;
            }
            Callee::Builtin(
                builtin @ (BuiltinFunction::VarargList | BuiltinFunction::VarargSpread),
            ) => self.vararg_call(*builtin, arguments, destination, span)?,
            // `throw e` (`exceptions-surface`, D2): transfer ownership of the moved `Throwable`
            // object to `prism_rt_throw` BEFORE unwinding so unwinding this frame does not
            // release it a second time.
            Callee::Builtin(BuiltinFunction::Throw) => {
                let argument = arguments
                    .first()
                    .ok_or_else(|| BackendError::new("throw without an operand"))?;
                let object = self.operand(argument, span)?.scalar()?;
                self.clear_moved_operands(arguments)?;
                self.call_runtime("prism_rt_throw", &[object])?;
                return self.finish_call(target);
            }
            Callee::Builtin(BuiltinFunction::MaterializeError) => {
                return self.lower_materialize_error(arguments, destination, target, span);
            }
            Callee::Builtin(BuiltinFunction::ReRaise) => {
                let argument = arguments
                    .first()
                    .ok_or_else(|| BackendError::new("reRaise without an operand"))?;
                let word = self.operand(argument, span)?.scalar()?;
                self.clear_moved_operands(arguments)?;
                crate::errors::unwind(&mut self.builder, self.context, word)?;
                return Ok(());
            }
            Callee::Builtin(other) => {
                return Err(BackendError::new(format!(
                    "built-in '{}' is not handled in call lowering",
                    other.name()
                )))
            }
            Callee::Composer(operation) => {
                self.composer_call(operation, arguments, destination, span)?
            }
        }
        // A built-in's or a composer operation's moved operands are its own once its checks
        // passed (D4 of `error-unwinding`).
        self.clear_moved_operands(arguments)?;
        self.finish_call(target)
    }

    /// A call of a composer operation (D20 of `compose-transform`): a direct call of the compose
    /// runtime's entry point, slot values passed by address and moved into the runtime;
    fn composer_call(
        &mut self,
        operation: &prism_mir::ComposerOperation,
        arguments: &[Operand],
        destination: &Place,
        span: Span,
    ) -> Result<(), BackendError> {
        use prism_mir::ComposerOperation as Operation;
        let word = |lowering: &mut Self, index: usize| -> Result<Value, BackendError> {
            let operand = arguments
                .get(index)
                .ok_or_else(|| BackendError::new("a composer operation without its operand"))?;
            lowering.operand(operand, span)?.scalar()
        };
        let key = |lowering: &mut Self, key: &prism_mir::GroupKey| {
            lowering.builder.ins().iconst(types::I64, key.hash as i64)
        };
        match operation {
            Operation::StartRestartGroup { key: group } | Operation::StartGroup { key: group } => {
                let composer = word(self, 0)?;
                let key = key(self, group);
                let name = match operation {
                    Operation::StartRestartGroup { .. } => "prism_compose_start_restart_group",
                    _ => "prism_compose_start_group",
                };
                self.call_runtime(name, &[composer, key])?;
            }
            Operation::StartMovableGroup { key: group } => {
                let composer = word(self, 0)?;
                let key = key(self, group);
                // `key(value)`'s `Int` is sign-extended to the data key (D11 of `numeric-tower`).
                let data = word(self, 1)?;
                let data = if self.builder.func.dfg.value_type(data) == types::I64 {
                    data
                } else {
                    self.builder.ins().sextend(types::I64, data)
                };
                self.call_runtime("prism_compose_start_movable_group", &[composer, key, data])?;
            }
            Operation::EndGroup => {
                let composer = word(self, 0)?;
                self.call_runtime("prism_compose_end_group", &[composer])?;
            }
            Operation::EndRestartGroup => {
                let composer = word(self, 0)?;
                // The restart function is given as the library's external gives it: its
                // reference, one word.
                let restart = word(self, 1)?;
                self.call_runtime("prism_compose_end_restart_group", &[composer, restart])?;
            }
            Operation::Skipping => {
                let composer = word(self, 0)?;
                let result = self.call_runtime("prism_compose_skipping", &[composer])?;
                self.write_place(destination, Lowered::Scalar(result[0]), false)?;
            }
            Operation::SkipToGroupEnd => {
                let composer = word(self, 0)?;
                self.call_runtime("prism_compose_skip_to_group_end", &[composer])?;
            }
            Operation::Changed(ty) | Operation::SetSlot(ty) => {
                let composer = word(self, 0)?;
                // A remembered value's slot type is written (`compose`, "State Whose Type
                // Changed Is Reset"); its value has the representation.
                let record = self.context.slot_descriptor(ty, DescriptorEntries::SLOT)?;
                let record = self.data(record);
                let representation = ty.lowered_classes();
                let value = self.slot_value(&arguments[1], &representation, span)?;
                if let Operation::Changed(_) = operation {
                    let result =
                        self.call_runtime("prism_compose_changed", &[composer, record, value])?;
                    self.write_place(destination, Lowered::Scalar(result[0]), false)?;
                } else if matches!(
                    destination.ty(self.body, self.types()),
                    Type::Reference { .. }
                ) {
                    // `remember` lends a value that is not `Copy` from its slot (D6 of
                    // `owned-state`), always a new block, so that a kept identity of the old
                    // value never matches it (D19 of `strong-skipping`).
                    let stored = self
                        .call_runtime("prism_compose_remember_slot", &[composer, record, value])?
                        [0];
                    self.write_place(destination, Lowered::Scalar(stored), false)?;
                } else {
                    self.call_runtime("prism_compose_set_slot", &[composer, record, value])?;
                }
            }
            Operation::Keep(ty) => {
                let composer = word(self, 0)?;
                // The slot's type is written; the value has its representation.
                let record = self.context.slot_descriptor(ty, DescriptorEntries::SLOT)?;
                let record = self.data(record);
                let ty = &ty.lowered_classes();
                let value = self.slot_value(&arguments[1], ty, span)?;
                let passed = word(self, 2)?;
                let result =
                    self.call_runtime("prism_compose_keep", &[composer, record, value, passed])?;
                self.write_place(destination, Lowered::Scalar(result[0]), false)?;
            }
            Operation::KeptParameter { index, ty } => {
                let composer = word(self, 0)?;
                // The slot's type is written, as `Keep`'s; the value has its representation.
                let record = self.context.slot_descriptor(ty, DescriptorEntries::SLOT)?;
                let record = self.data(record);
                let ty = &ty.lowered_classes();
                let index = self.builder.ins().iconst(types::I64, i64::from(*index));
                let address =
                    self.call_runtime("prism_compose_kept_slot", &[composer, index, record])?[0];
                let value = self.read_location(Location::Memory(address), ty)?;
                // A kept string is read as another reference to it, which the restarted body
                // owns as its argument (D13 of `strings-as-objects`).
                if ty.is_word() {
                    // A kept word, which an interface value is: retained when it holds an
                    // object.
                    self.retain_word(value.scalar()?)?;
                } else if ty.is_function_value() {
                    let shared = value.scalar()?;
                    self.retain_function_in_place(shared, matches!(ty, Type::Nullable(_)))?;
                } else if ty.is_string_value() || matches!(peeled_nullable(ty), Type::Rc(_)) {
                    let shared = value.scalar()?;
                    if matches!(ty, Type::Nullable(_)) {
                        let retain = self.builder.create_block();
                        let done = self.builder.create_block();
                        self.builder.ins().brif(shared, retain, &[], done, &[]);
                        self.builder.switch_to_block(retain);
                        crate::glue::retain_share(&mut self.builder, shared);
                        self.builder.ins().jump(done, &[]);
                        self.builder.switch_to_block(done);
                    } else {
                        crate::glue::retain_share(&mut self.builder, shared);
                    }
                }
                self.write_place(destination, value, false)?;
            }
            // A value the composition keeps for a call, moved into the slot at the cursor, or
            // dropped when an equal one is kept there; the kept value's address, which does not
            // change while it is kept. A closure object in this frame is promoted only when
            // it is stored (D10 of `composable-arguments-outlive`).
            Operation::KeepValue(ty) => {
                let composer = word(self, 0)?;
                let record = self.context.type_descriptor(ty, DescriptorEntries::SLOT)?;
                let record = self.data(record);
                let framed_local = arguments
                    .get(1)
                    .and_then(Operand::place)
                    .and_then(Place::as_local)
                    .filter(|local| self.counts.is_framed_closure(*local));
                let framed = framed_local.is_some();
                let value = match framed_local {
                    Some(local) => {
                        let reference = self.read_place(&Place::local(local))?.scalar()?;
                        let temporary = self.temporary(ty)?;
                        self.builder.ins().store(aligned(), reference, temporary, 0);
                        temporary
                    }
                    None => self.slot_value(&arguments[1], ty, span)?,
                };
                let framed = self.builder.ins().iconst(types::I8, i64::from(framed));
                let kept = self.call_runtime(
                    "prism_compose_keep_value",
                    &[composer, record, value, framed],
                )?[0];
                // D10: when `KeepValue` memoizes a plain `Type::Fn` argument, dereference the
                // slot address to yield the kept heap closure object directly (lent for the pass).
                let result = if matches!(destination.ty(self.body, self.types()), Type::Fn { .. }) {
                    let pointer = self.pointer();
                    self.builder.ins().load(pointer, aligned(), kept, 0)
                } else {
                    kept
                };
                self.write_place(destination, Lowered::Scalar(result), false)?;
            }
            // A share of the `Rc` the operand borrows, kept in the slot at the cursor: counted
            // only when it is another share than the one kept (D3 of
            // `composable-arguments-outlive`).
            Operation::KeepShare(ty) => {
                let composer = word(self, 0)?;
                let record = self.context.type_descriptor(ty, DescriptorEntries::SLOT)?;
                let record = self.data(record);
                let borrow = word(self, 1)?;
                let pointer = self.pointer();
                let share = self.builder.ins().load(pointer, aligned(), borrow, 0);
                self.call_runtime("prism_compose_keep_share", &[composer, record, share])?;
            }
            Operation::BeginRemember | Operation::EndRemember => {
                let composer = word(self, 0)?;
                let name = match operation {
                    Operation::BeginRemember => "prism_compose_begin_remember",
                    _ => "prism_compose_end_remember",
                };
                self.call_runtime(name, &[composer])?;
            }
        }
        Ok(())
    }

    /// The address of a value given to the runtime by address, moved into it: the memory of a
    /// value in memory, or a stack slot a scalar is spilled to.
    fn slot_value(
        &mut self,
        operand: &Operand,
        ty: &Type,
        span: Span,
    ) -> Result<Value, BackendError> {
        match self.operand(operand, span)? {
            Lowered::Memory(address) => Ok(address),
            Lowered::Scalar(value) => {
                let temporary = self.temporary(ty)?;
                self.builder.ins().store(aligned(), value, temporary, 0);
                Ok(temporary)
            }
            Lowered::Empty => {
                let pointer = self.pointer();
                let slot = self.builder.create_sized_stack_slot(StackSlotData::new(
                    StackSlotKind::ExplicitSlot,
                    pointer.bytes(),
                    pointer.bytes().trailing_zeros() as u8,
                ));
                Ok(self.builder.ins().stack_addr(pointer, slot, 0))
            }
        }
    }

    /// A read of the slot at the composer's cursor (D19 of `compose-transform`): when it holds
    /// a value of `slot_type`, its bytes are copied to `destination`, which only reads it, and
    /// control goes to `found`; otherwise to `missing`.
    fn remembered(
        &mut self,
        composer: &Operand,
        slot_type: &Type,
        destination: &Place,
        found: prism_mir::BlockId,
        missing: prism_mir::BlockId,
        span: Span,
    ) -> Result<(), BackendError> {
        let composer = self.operand(composer, span)?.scalar()?;
        // The slot's type as written, which its record's fingerprint covers; the value has
        // its representation (`compose`, "State Whose Type Changed Is Reset").
        let record = self
            .context
            .slot_descriptor(slot_type, DescriptorEntries::SLOT)?;
        let record = self.data(record);
        let slot_type = &slot_type.lowered_classes();
        let address = self.call_runtime("prism_compose_slot", &[composer, record])?[0];
        let present = self.builder.create_block();
        self.builder
            .ins()
            .brif(address, present, &[], self.blocks[missing.0 as usize], &[]);
        self.builder.switch_to_block(present);
        // A value that is not `Copy` is lent from its slot (D6 of `owned-state`).
        let lent = matches!(
            destination.ty(self.body, self.types()),
            Type::Reference { inner, .. } if inner.as_ref() == slot_type
        );
        if lent {
            self.write_place(destination, Lowered::Scalar(address), false)?;
        } else {
            let value = self.read_location(Location::Memory(address), slot_type)?;
            if slot_type.is_function_value() {
                let shared = value.scalar()?;
                self.retain_function_in_place(shared, matches!(slot_type, Type::Nullable(_)))?;
            }
            self.write_place(destination, value, false)?;
        }
        self.set_record(destination)?;
        self.builder.ins().jump(self.blocks[found.0 as usize], &[]);
        Ok(())
    }

    /// Ends the block of a call: a jump to `target`, or a trap after a callee that returns
    /// `Nothing`.
    fn finish_call(&mut self, target: Option<prism_mir::BlockId>) -> Result<(), BackendError> {
        // The destination holds the result once the call returned, never before: a callee that
        // raised after writing part of it leaves no record here (D4 of `error-unwinding`).
        if let (Some(destination), Some(_)) = (self.pending_destination.take(), target) {
            self.set_record(&destination)?;
        }
        // A call that never returns leaves what it was lent to its frame's records.
        match target {
            Some(_) => self.release_held()?,
            None => self.held.clear(),
        }
        match target {
            Some(target) => self.go_to(target),
            // The callee returns `Nothing`.
            None => {
                self.builder.ins().trap(UNREACHABLE);
            }
        }
        Ok(())
    }

    /// Continues in a new block when `condition` is false; when it is true, runs `failure` in a
    /// cold block, with the words `carried` as values, and ends that block, `failure` having
    /// called a runtime function that never returns, or ended it itself by raising, which it
    /// says by giving `true`.
    ///
    /// The carried words reach the cold block through the frame, stored before the branch, never
    /// as values of the branching block: the single-pass register allocator keeps a value used
    /// in a block placed later live over every block in between, and cold blocks are placed at
    /// the end, so a body of many bounds checks compiled in quadratic time.
    fn fail_if(
        &mut self,
        condition: Value,
        carried: &[Value],
        failure: impl FnOnce(&mut Self, &[Value]) -> Result<bool, BackendError>,
    ) -> Result<(), BackendError> {
        let pointer = self.pointer();
        let slot = match self.failure_words {
            Some(slot) if carried.len() <= FAILURE_WORDS => Some(slot),
            _ if carried.is_empty() => None,
            _ if carried.len() <= FAILURE_WORDS => {
                let slot = self.builder.create_sized_stack_slot(StackSlotData::new(
                    StackSlotKind::ExplicitSlot,
                    FAILURE_WORDS as u32 * pointer.bytes(),
                    pointer.bytes().trailing_zeros() as u8,
                ));
                self.failure_words = Some(slot);
                Some(slot)
            }
            _ => return Err(BackendError::new("too many words for a runtime error")),
        };
        let mut types = Vec::with_capacity(carried.len());
        for (index, value) in carried.iter().enumerate() {
            let slot = slot.expect("a slot for the carried words");
            let offset = index as i32 * pointer.bytes() as i32;
            types.push(self.builder.func.dfg.value_type(*value));
            self.builder
                .ins()
                .stack_store(pointer, *value, slot, offset);
        }
        let failed = self.builder.create_block();
        let success = self.builder.create_block();
        self.builder.set_cold_block(failed);
        self.builder
            .ins()
            .brif(condition, failed, &[], success, &[]);
        self.builder.switch_to_block(failed);
        let received: Vec<Value> = types
            .into_iter()
            .enumerate()
            .map(|(index, ty)| {
                let slot = slot.expect("a slot for the carried words");
                let offset = index as i32 * pointer.bytes() as i32;
                self.builder.ins().stack_load(pointer, ty, slot, offset)
            })
            .collect();
        if !failure(self, &received)? {
            self.builder.ins().trap(UNREACHABLE);
        }
        self.builder.switch_to_block(success);
        Ok(())
    }

    /// Stores zero bytes in the `size` bytes at `address`, which is aligned to a word: a
    /// store per word, then one per narrower rest.
    fn clear(&mut self, address: Value, size: u32) {
        let mut offset = 0;
        for machine in [types::I64, types::I32, types::I16, types::I8] {
            while size - offset >= machine.bytes() {
                let zero = self.builder.ins().iconst(machine, 0);
                self.builder
                    .ins()
                    .store(aligned(), zero, address, offset as i32);
                offset += machine.bytes();
            }
        }
    }

    /// The address of the caller location record a body annotated `@TrackCaller` receives as
    /// its last argument, or `None` for any other body (D6 of `library-state`).
    fn caller_location(&mut self) -> Result<Option<Value>, BackendError> {
        if !self.body.caller_location {
            return Ok(None);
        }
        let local = prism_mir::LocalId(self.body.argument_count as u32);
        Ok(Some(self.read_place(&Place::local(local))?.scalar()?))
    }

    /// Calls the runtime function `name` on `arguments`, giving its results.
    fn call_runtime(
        &mut self,
        name: &'static str,
        arguments: &[Value],
    ) -> Result<Vec<Value>, BackendError> {
        let function = self.runtime_function(name)?;
        let call = self.builder.ins().call(function, arguments);
        Ok(self.builder.inst_results(call).to_vec())
    }

    /// The list a vararg's call passes (D12 of `kotlin-collections`), which the library builds:
    /// `/prism/collections/vararg_list::varargList` makes an `ArrayList` of the number of
    /// words (or gives the shared empty list for none), and the words, every one evaluated
    /// before the call, are moved into its array once it returned; a spread's collection is
    /// lent to `spreadList`, which copies it, and released after the call. Nothing is given
    /// up before a call that can raise: the library's functions are lent what they take, as
    /// every Prism body is (D3 of `count-optimizer`). They are called through their slots, as
    /// any call of another unit's function; their file is linked because `list.prism` imports
    /// it.
    fn vararg_call(
        &mut self,
        builtin: BuiltinFunction,
        arguments: &[Operand],
        destination: &Place,
        span: Span,
    ) -> Result<(), BackendError> {
        let pointer = self.pointer();
        let mut vararg_words = Vec::new();
        let mut frame_moves = Vec::new();
        let (name, value, parameter) = if builtin == BuiltinFunction::VarargList {
            let mut words = Vec::with_capacity(arguments.len());
            for (index, argument) in arguments.iter().enumerate() {
                if let Some(local) = self.owning_frame_move_local(argument) {
                    let reference = self.read_place(&Place::local(local))?.scalar()?;
                    frame_moves.push((index, local));
                    words.push(reference);
                } else {
                    words.push(self.operand(argument, span)?.scalar()?);
                }
            }
            let size = self.builder.ins().iconst(INT, words.len() as i64);
            vararg_words = words;
            ("varargList", size, Type::Int)
        } else {
            let argument = arguments
                .first()
                .ok_or_else(|| BackendError::new("varargSpread without its collection"))?;
            let collection = self.operand(argument, span)?.scalar()?;
            let ty = self
                .operand_type(argument)
                .ok_or_else(|| BackendError::new("varargSpread of an untyped operand"))?;
            ("spreadList", collection, ty)
        };
        let path = DeclarationPath {
            module: VARARG_LIST_MODULE.to_string(),
            receiver: None,
            name: name.to_string(),
            context: None,
            signature: None,
        };
        let symbol = callee_symbol(&Callee::Function(path), &[])
            .ok_or_else(|| BackendError::new("no symbol for the vararg list's builder"))?;
        let target = self.slot_target(&symbol)?;
        let result_type = Type::list_of(Type::Nullable(Box::new(Type::Any)));
        let signature = signature(&[parameter], &result_type, self.context.call_conv, pointer);
        let signature = self.builder.import_signature(signature);
        let call = self
            .builder
            .ins()
            .call_indirect(signature, target, &[value]);
        let list = self.builder.inst_results(call)[0];
        // Move any deferred owning frame closures onto the heap only after `varargList` has
        // returned without raising, so an error during allocation never leaks them.
        for (index, local) in frame_moves {
            let moved = self.call_runtime(crate::glue::MOVE_CLOSURE, &[vararg_words[index]])?[0];
            self.clear_record(local)?;
            vararg_words[index] = moved;
        }
        // What the call moved is given up only now that the library's function returned: an
        // error it raises finds every operand still recorded (D4 of `error-unwinding`).
        self.clear_moved_operands(arguments)?;
        if builtin == BuiltinFunction::VarargList {
            // The words move into the list's array, which the library made of their number.
            if !vararg_words.is_empty() {
                let array = self.builder.ins().load(
                    pointer,
                    aligned(),
                    list,
                    prism_object::ARRAY_LIST_STORAGE_OFFSET as i32,
                );
                for (index, word) in vararg_words.into_iter().enumerate() {
                    let offset = prism_runtime::ARRAY_ELEMENTS_OFFSET + 8 * index;
                    self.builder
                        .ins()
                        .store(aligned(), word, array, offset as i32);
                }
            }
        } else if let Some(Operand::Move(place, _)) = arguments.first() {
            // The collection the spread moved was lent to `spreadList`, which copied it.
            let ty = place.ty(self.body, self.types());
            self.drop_value(place, &ty)?;
        }
        self.write_place(destination, Lowered::Scalar(list), false)
    }

    /// The value of argument `index` of a built-in call.
    fn argument_value(
        &mut self,
        arguments: &[Operand],
        index: usize,
        span: Span,
    ) -> Result<Lowered, BackendError> {
        let argument = arguments.get(index).ok_or_else(|| {
            BackendError::new(format!("a built-in call without argument {}", index))
        })?;
        self.operand(argument, span)
    }

    /// The address of the referent of the receiver borrow that a built-in member receives
    /// first.
    /// A member every enum class has (D9 of `data-enum-sealed`), called with a shared borrow
    /// of an entry, or of the name for `valueOf`: read from the unit's descriptor of the enum
    /// class and its table, inline but for `valueOf`, a call of the runtime.
    fn enum_builtin(
        &mut self,
        builtin: BuiltinFunction,
        arguments: &[Operand],
        parameters: &[Type],
        result_type: &Type,
        span: Span,
    ) -> Result<Value, BackendError> {
        let enum_type = match builtin {
            BuiltinFunction::EnumValueOf => result_type,
            _ => match parameters.first() {
                Some(Type::Reference { inner, .. }) => inner.as_ref(),
                other => other.unwrap_or(result_type),
            },
        };
        let Type::EnumClass(id) = enum_type else {
            return Err(BackendError::new(format!(
                "{} of {}",
                builtin.name(),
                enum_type
            )));
        };
        let id = id.clone();
        let descriptor = self.context.enum_descriptor(&id)?;
        let receiver = self.receiver(arguments, span)?;
        if builtin == BuiltinFunction::EnumValueOf {
            let record = self.location_record(span)?;
            let address = self.data(descriptor);
            let function = self.runtime_function("prism_rt_enum_value_of")?;
            let call = self
                .builder
                .ins()
                .call(function, &[address, receiver, record]);
            return Ok(self.builder.inst_results(call)[0]);
        }
        let ordinal = self.builder.ins().load(types::I32, aligned(), receiver, 0);
        Ok(match builtin {
            BuiltinFunction::EnumOrdinal => ordinal,
            BuiltinFunction::EnumCompare => {
                let other = arguments
                    .get(1)
                    .ok_or_else(|| BackendError::new("compareTo without an argument"))?;
                let other = self.operand(other, span)?.scalar()?;
                self.builder.ins().isub(ordinal, other)
            }
            _ => {
                let count = self.context.file.types.enum_entries(&id).len();
                let (start, width) = match builtin {
                    BuiltinFunction::EnumName => (prism_object::enum_table::NAMES, 8),
                    _ => (prism_object::enum_table::hashes(count), 4),
                };
                let table = self.data(descriptor);
                let index = self.builder.ins().uextend(types::I64, ordinal);
                let offset = self.builder.ins().imul_imm_s(index, width);
                let address = self.builder.ins().iadd(table, offset);
                let at = (prism_object::enum_table::OFFSET + start) as i32;
                let machine = if width == 8 { types::I64 } else { types::I32 };
                // A name is a static string: the reference is owned without a count.
                self.builder.ins().load(machine, aligned(), address, at)
            }
        })
    }

    fn receiver(&mut self, arguments: &[Operand], span: Span) -> Result<Value, BackendError> {
        let receiver = arguments
            .first()
            .ok_or_else(|| BackendError::new("a built-in member without a receiver"))?;
        self.operand(receiver, span)?.scalar()
    }

    /// The value passed for `argument`: a scalar, or the address of memory the callee owns for
    /// the call (D10). A moved whole local is passed in place, being dead after the move; any
    /// other value in memory is copied into a fresh temporary, so a write through another
    /// argument cannot change it.
    fn argument(&mut self, argument: &Operand, span: Span) -> Result<Lowered, BackendError> {
        let value = self.operand(argument, span)?;
        match (value, argument) {
            (Lowered::Memory(_), Operand::Move(place, _)) if place.projections.is_empty() => {
                Ok(value)
            }
            (Lowered::Memory(source), Operand::Copy(place, _) | Operand::Move(place, _)) => {
                let ty = place.ty(self.body, self.types());
                let temporary = self.temporary(&ty)?;
                let layout = self.layout(&ty)?;
                self.copy(temporary, source, &layout, false);
                Ok(Lowered::Memory(temporary))
            }
            _ => Ok(value),
        }
    }

    fn terminator(&mut self, terminator: &TerminatorKind, span: Span) -> Result<(), BackendError> {
        match terminator {
            TerminatorKind::Goto(target) => self.go_to(*target),
            TerminatorKind::SwitchInt {
                value,
                targets,
                otherwise,
            } => {
                let value = self.operand(value, span)?.scalar()?;
                let otherwise = self.blocks[otherwise.0 as usize];
                match targets.as_slice() {
                    [(0, target)] => {
                        let target = self.blocks[target.0 as usize];
                        self.builder.ins().brif(value, otherwise, &[], target, &[]);
                    }
                    [(constant, target)] => {
                        let target = self.blocks[target.0 as usize];
                        let equal =
                            self.builder
                                .ins()
                                .icmp_imm_s(IntCC::Equal, value, *constant as i64);
                        self.builder.ins().brif(equal, target, &[], otherwise, &[]);
                    }
                    targets => {
                        let mut switch = Switch::new();
                        for (constant, target) in targets {
                            let width = self.builder.func.dfg.value_type(value).bits();
                            let mask = if width >= 64 {
                                u64::MAX
                            } else {
                                (1 << width) - 1
                            };
                            switch.set_entry(
                                u128::from(*constant & mask),
                                self.blocks[target.0 as usize],
                            );
                        }
                        switch.emit(&mut self.builder, value, otherwise);
                    }
                }
            }
            TerminatorKind::Call {
                callee,
                arguments,
                parameters,
                type_arguments,
                destination,
                target,
                owned_parameters,
                ..
            } => {
                if self.shadow.is_some() {
                    self.pending_destination = Some(destination.clone());
                }
                self.owned_parameters = *owned_parameters;
                self.call(
                    callee,
                    arguments,
                    parameters,
                    type_arguments,
                    destination,
                    *target,
                    span,
                )?;
                self.pending_destination = None;
            }
            TerminatorKind::ProtectedCall {
                body,
                captures,
                result_slot,
                return_slot,
                normal,
                exits,
                on_error,
            } => {
                self.lower_protected_call(
                    *body,
                    captures,
                    *result_slot,
                    *return_slot,
                    *normal,
                    exits,
                    *on_error,
                    span,
                )?;
            }
            TerminatorKind::Return => {
                // A result in memory is already in the caller's memory.
                let mut values = Vec::new();
                if let Some(Representation::Scalar(_)) =
                    self.representation(self.body.return_type())
                {
                    values.push(self.read_place(&Place::return_place())?.scalar()?);
                }
                // A frame linked at entry is unlinked by the one epilogue.
                if matches!(
                    self.shadow,
                    Some(ShadowSlot {
                        cold_only: false,
                        ..
                    })
                ) {
                    let epilogue = match self.epilogue {
                        Some(epilogue) => epilogue,
                        None => {
                            let epilogue = self.builder.create_block();
                            for value in &values {
                                let ty = self.builder.func.dfg.value_type(*value);
                                self.builder.append_block_param(epilogue, ty);
                            }
                            self.epilogue = Some(epilogue);
                            epilogue
                        }
                    };
                    let arguments: Vec<ir::BlockArg> =
                        values.into_iter().map(ir::BlockArg::Value).collect();
                    self.builder.ins().jump(epilogue, &arguments);
                    return Ok(());
                }
                self.builder.ins().return_(&values);
            }
            // The fall-through of an exhaustive `when` without `else`, the only reachable
            // one, is reached only for an object of a class a reload changed (D12 of
            // `data-enum-sealed`): Kotlin's `NoWhenBranchMatchedException`, raised.
            TerminatorKind::Unreachable => self.raise(PanicKind::NoWhenBranchMatched, "", span)?,
            TerminatorKind::Remembered {
                composer,
                slot_type,
                destination,
                found,
                missing,
            } => self.remembered(composer, slot_type, destination, *found, *missing, span)?,
            // A value that owns storage runs its drop glue; any other drop does nothing (D14 of
            // `codegen-aggregates`). Drop flags are tested before the drop, in the MIR.
            // A lent local holds no count, and a drop paired with a last-use move was handed on:
            // neither releases anything (D2 and R3 of `count-optimizer`).
            TerminatorKind::Drop { place, target }
                if self.counts.skips_drop(self.current_block)
                    || place.as_local().is_some_and(|local| self.is_lent(local)) =>
            {
                self.go_to(*target);
            }
            TerminatorKind::Drop { place, target } => {
                if self.shadow.is_some() {
                    match crate::shadow::owned_local(place) {
                        Some(local) if place.projections.is_empty() => self.clear_record(local)?,
                        // A part of a recorded local is dropped only before the write that
                        // replaces it, with nothing between that could raise (D4).
                        Some(local)
                            if self.record_offset(local).is_some()
                                && !self.replacement_follows(place, *target) =>
                        {
                            return Err(BackendError::new(format!(
                                "a part of the recorded local _{} is dropped without the write that replaces it",
                                local.0
                            )));
                        }
                        _ => {}
                    }
                }
                let ty = place.ty(self.body, self.types());
                if self.replace(place, &ty, *target)? {
                    self.go_to(*target);
                    return Ok(());
                }
                self.drop_value(place, &ty)?;
                self.go_to(*target);
            }
        }
        Ok(())
    }

    /// Lowers `Rvalue::ErrorMatches(place, class)` (`exceptions-surface`, D4): tests whether the
    /// caught `ErrorWord` matches `class` without allocating an exception object.
    fn lower_error_matches(
        &mut self,
        place: &Place,
        class: &prism_typed_tree::NominalId,
    ) -> Result<Lowered, BackendError> {
        let err = self.read_place(place)?.scalar()?;
        let pointer = self.pointer();
        let descriptor = crate::word::descriptor_word(&mut self.builder, pointer, err);
        let rt_desc_id = self
            .context
            .runtime_data(prism_runtime::ERROR_DESCRIPTOR_SYMBOL)?;
        let rt_desc = self.data(rt_desc_id);
        let is_rt_err = self.builder.ins().icmp(IntCC::Equal, descriptor, rt_desc);

        let rt_block = self.builder.create_block();
        let obj_block = self.builder.create_block();
        let pass_block = self.builder.create_block();
        let fail_block = self.builder.create_block();
        let join_block = self.builder.create_block();
        self.builder.append_block_param(join_block, types::I8);
        self.builder
            .ins()
            .brif(is_rt_err, rt_block, &[], obj_block, &[]);

        // RuntimeError record: match by deterministic class id in the runtime table.
        self.builder.switch_to_block(rt_block);
        let class_id = self.context.claimed_type_id(class);
        let id_val = self.builder.ins().iconst(types::I64, class_id as i64);
        let matched = self.call_runtime("prism_rt_error_matches_class", &[err, id_val])?[0];
        self.builder
            .ins()
            .jump(join_block, &[ir::BlockArg::Value(matched)]);

        // Thrown Throwable object: inline class display check (or runtime fallback for depth >= 8).
        self.builder.switch_to_block(obj_block);
        self.display_check(err, descriptor, class, pass_block, fail_block)?;

        self.builder.switch_to_block(pass_block);
        let one = self.builder.ins().iconst(types::I8, 1);
        self.builder
            .ins()
            .jump(join_block, &[ir::BlockArg::Value(one)]);

        self.builder.switch_to_block(fail_block);
        let zero = self.builder.ins().iconst(types::I8, 0);
        self.builder
            .ins()
            .jump(join_block, &[ir::BlockArg::Value(zero)]);

        self.builder.switch_to_block(join_block);
        Ok(Lowered::Scalar(self.builder.block_params(join_block)[0]))
    }

    /// Lowers `Rvalue::ErrorIsFatal(place)` (`exceptions-surface`, D6): true only for fatal
    /// `RuntimeError` kinds (stack overflow, out of memory, etc.), which bypass `catch` and
    /// `finally`.
    fn lower_error_is_fatal(&mut self, place: &Place) -> Result<Lowered, BackendError> {
        let err = self.read_place(place)?.scalar()?;
        let pointer = self.pointer();
        let descriptor = crate::word::descriptor_word(&mut self.builder, pointer, err);
        let rt_desc_id = self
            .context
            .runtime_data(prism_runtime::ERROR_DESCRIPTOR_SYMBOL)?;
        let rt_desc = self.data(rt_desc_id);
        let is_rt_err = self.builder.ins().icmp(IntCC::Equal, descriptor, rt_desc);

        let rt_block = self.builder.create_block();
        let obj_block = self.builder.create_block();
        let join_block = self.builder.create_block();
        self.builder.append_block_param(join_block, types::I8);
        self.builder
            .ins()
            .brif(is_rt_err, rt_block, &[], obj_block, &[]);

        self.builder.switch_to_block(rt_block);
        let fatal = self.call_runtime("prism_rt_error_is_fatal", &[err])?[0];
        self.builder
            .ins()
            .jump(join_block, &[ir::BlockArg::Value(fatal)]);

        self.builder.switch_to_block(obj_block);
        let zero = self.builder.ins().iconst(types::I8, 0);
        self.builder
            .ins()
            .jump(join_block, &[ir::BlockArg::Value(zero)]);

        self.builder.switch_to_block(join_block);
        Ok(Lowered::Scalar(self.builder.block_params(join_block)[0]))
    }

    /// Lowers `BuiltinFunction::MaterializeError` (`exceptions-surface`, D4): moves a thrown
    /// `Throwable` directly, or constructs the exact Kotlin exception class for a `RuntimeError`
    /// via `/prism/core/exceptions::materializeRuntimeError` while keeping `err` recorded across
    /// the call, then releases `err`.
    fn lower_materialize_error(
        &mut self,
        arguments: &[Operand],
        destination: &Place,
        target: Option<prism_mir::BlockId>,
        span: Span,
    ) -> Result<(), BackendError> {
        let argument = arguments
            .first()
            .ok_or_else(|| BackendError::new("materializeError without an operand"))?;
        let err = self.operand(argument, span)?.scalar()?;
        let pointer = self.pointer();
        let descriptor = crate::word::descriptor_word(&mut self.builder, pointer, err);
        let rt_desc_id = self
            .context
            .runtime_data(prism_runtime::ERROR_DESCRIPTOR_SYMBOL)?;
        let rt_desc = self.data(rt_desc_id);
        let is_rt_err = self.builder.ins().icmp(IntCC::Equal, descriptor, rt_desc);

        let slow = self.builder.create_block();
        let fast = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.append_block_param(done, pointer);
        self.builder.ins().brif(is_rt_err, slow, &[], fast, &[]);

        // Fast path: already a thrown `Throwable` object; transfer ownership directly.
        self.builder.switch_to_block(fast);
        self.clear_moved_operands(arguments)?;
        self.builder.ins().jump(done, &[ir::BlockArg::Value(err)]);

        // Slow path: `RuntimeError` record; build the Kotlin exception object while `err` stays
        // recorded in our shadow frame, then clear `err`'s record and release it.
        self.builder.switch_to_block(slow);
        let path = DeclarationPath {
            module: prism_object::THROWABLE_MODULE.to_string(),
            receiver: None,
            name: "materializeRuntimeError".to_string(),
            context: None,
            signature: None,
        };
        let symbol = callee_symbol(&Callee::Function(path), &[])
            .ok_or_else(|| BackendError::new("no symbol for materializeRuntimeError"))?;
        let target_fn = self.slot_target(&symbol)?;
        let ret_ty = Type::Rc(Box::new(Type::Unit));
        let sig = signature(&[Type::Any], &ret_ty, self.context.call_conv, pointer);
        let sig = self.builder.import_signature(sig);
        let call = self.builder.ins().call_indirect(sig, target_fn, &[err]);
        let exc = self.builder.inst_results(call)[0];
        self.clear_moved_operands(arguments)?;
        self.call_runtime("prism_rt_object_release", &[err])?;
        self.builder.ins().jump(done, &[ir::BlockArg::Value(exc)]);

        self.builder.switch_to_block(done);
        let object = self.builder.block_params(done)[0];
        self.write_place(destination, Lowered::Scalar(object), false)?;
        self.finish_call(target)
    }

    /// Lowers `TerminatorKind::ProtectedCall` (`exceptions-surface`, D3): packs capture and
    /// out-slot addresses into a flat stack array (zero heap allocation), calls the outlined
    /// `BodyOwner::Try` function through its reloadable slot and `prism_rt_protected_call`, and
    /// dispatches on error vs normal/exit tag.
    #[allow(clippy::too_many_arguments)]
    fn lower_protected_call(
        &mut self,
        body: BodyId,
        captures: &[Place],
        result_slot: Option<LocalId>,
        return_slot: Option<LocalId>,
        normal: Option<prism_mir::BlockId>,
        exits: &[(u32, prism_mir::BlockId)],
        on_error: prism_mir::BlockId,
        _span: Span,
    ) -> Result<(), BackendError> {
        let pointer = self.pointer();
        let word_bytes = pointer.bytes();
        let word_count = captures.len()
            + usize::from(result_slot.is_some())
            + usize::from(return_slot.is_some());
        let env = if word_count == 0 {
            self.builder.ins().iconst(pointer, 0)
        } else {
            let env_slot = self.builder.create_sized_stack_slot(StackSlotData::new(
                StackSlotKind::ExplicitSlot,
                word_count as u32 * word_bytes,
                word_bytes.trailing_zeros() as u8,
            ));
            let mut idx = 0usize;
            for capture in captures {
                let addr = self.address(capture)?;
                self.builder.ins().stack_store(
                    pointer,
                    addr,
                    env_slot,
                    (idx as u32 * word_bytes) as i32,
                );
                idx += 1;
            }
            if let Some(slot) = result_slot {
                let addr = self.address(&Place::local(slot))?;
                self.builder.ins().stack_store(
                    pointer,
                    addr,
                    env_slot,
                    (idx as u32 * word_bytes) as i32,
                );
                idx += 1;
            }
            if let Some(slot) = return_slot {
                let addr = self.address(&Place::local(slot))?;
                self.builder.ins().stack_store(
                    pointer,
                    addr,
                    env_slot,
                    (idx as u32 * word_bytes) as i32,
                );
            }
            self.builder.ins().stack_addr(pointer, env_slot, 0)
        };

        let symbol = self.context.symbol(body).to_string();
        let target = self.slot_target(&symbol)?;
        let callee_needs_location = self.context.file.bodies[body].caller_location;
        let args = if callee_needs_location {
            let loc = self
                .caller_location()?
                .ok_or_else(|| BackendError::new("try body expects caller_location"))?;
            vec![env, loc]
        } else {
            vec![env]
        };
        let (error, result) =
            crate::errors::protected_call(&mut self.builder, self.context, target, &args)?;
        let error_block = self.blocks[on_error.0 as usize];
        let error_arg = [ir::BlockArg::Value(error)];

        if normal.is_none() && exits.is_empty() {
            let impossible = self.builder.create_block();
            self.builder
                .ins()
                .brif(error, error_block, &error_arg, impossible, &[]);
            self.builder.switch_to_block(impossible);
            self.builder.ins().trap(UNREACHABLE);
        } else if exits.is_empty() {
            let normal_block = self.blocks[normal.unwrap().0 as usize];
            self.builder
                .ins()
                .brif(error, error_block, &error_arg, normal_block, &[]);
        } else if normal.is_none() && exits.len() == 1 {
            let exit_block = self.blocks[exits[0].1 .0 as usize];
            self.builder
                .ins()
                .brif(error, error_block, &error_arg, exit_block, &[]);
        } else {
            let ok_block = self.builder.create_block();
            self.builder
                .ins()
                .brif(error, error_block, &error_arg, ok_block, &[]);
            self.builder.switch_to_block(ok_block);
            let tag = self.builder.ins().ireduce(INT, result);
            let mut switch = Switch::new();
            if let Some(normal) = normal {
                for (exit_tag, target_block) in exits {
                    switch.set_entry(u128::from(*exit_tag), self.blocks[target_block.0 as usize]);
                }
                switch.emit(&mut self.builder, tag, self.blocks[normal.0 as usize]);
            } else {
                for (exit_tag, target_block) in &exits[..exits.len() - 1] {
                    switch.set_entry(u128::from(*exit_tag), self.blocks[target_block.0 as usize]);
                }
                let otherwise = self.blocks[exits.last().unwrap().1 .0 as usize];
                switch.emit(&mut self.builder, tag, otherwise);
            }
        }
        Ok(())
    }

    /// Drops the value of type `ty` at `place`: what a drop of the place runs.
    fn drop_value(&mut self, place: &Place, ty: &Type) -> Result<(), BackendError> {
        // A word is tested where it is dropped: `null` and an immediate own nothing, and a
        // reference is released as a share's is (D10 of `uniform-words`).
        if ty.is_word() {
            let location = self.location(place)?;
            let word = self.read_location(location, ty)?.scalar()?;
            return self.release_word(word);
        }
        // A share, a string or an array is one counted reference, or `null` for its nullable:
        // released in line, through the runtime only when it was the last reference, which
        // destroys the object as its descriptor says (D6 of `object-headers`).
        if let Some(nullable) = counted_pointer(ty) {
            // A local that only ever holds a static closure, a borrowing closure, or an
            // unowning framed closure owns nothing: its release would change nothing (D2 of
            // `shared-function-values`). Return before reading the place so lowering emits no
            // dead load or `use_var`.
            if place
                .as_local()
                .is_some_and(|local| self.counts.is_unowning_closure(local))
            {
                return Ok(());
            }
            let (location, holder) = self.location_with_holder(place)?;
            let reference = self.read_location(location, ty)?.scalar()?;
            if let Some(holder) = holder {
                return self.release_class_function_property(reference, holder, nullable);
            }
            // A described owning closure in this frame gives up the captures it owns when
            // discarded (D2 and D10 of `shared-function-values`).
            if place
                .as_local()
                .is_some_and(|local| self.counts.is_owning_frame_closure(local))
            {
                self.call_runtime(crate::glue::DISCARD_CLOSURE, &[reference])?;
                return Ok(());
            }
            return self.release_counted(reference, nullable);
        }
        if self.context.glue(GlueKind::Drop, ty)?.is_some() {
            // Glue takes the value's address: a box in a variable is spilled first. A share in
            // a variable is released by its reference, without a spill (D6 of
            // `object-headers`).
            let address = match self.location(place)? {
                Location::Memory(address) => address,
                location if matches!(ty, Type::Rc(_)) => {
                    let shared = self.read_location(location, ty)?.scalar()?;
                    self.call_runtime(crate::glue::RELEASE, &[shared])?;
                    return Ok(());
                }
                location => {
                    let value = self.read_location(location, ty)?;
                    let temporary = self.temporary(ty)?;
                    self.write_location(Location::Memory(temporary), ty, value, false)?;
                    temporary
                }
            };
            self.call_glue(GlueKind::Drop, ty, &[address])?;
        }
        Ok(())
    }
}

/// The number of releases and word identities a body lowers in line, each a branch whose paths
/// join again; the others call the runtime. Cranelift's SSA construction looks a variable up
/// through every join between its definition and its use, so a body of thousands of drops (a
/// call of thousands of owned arguments) would compile in quadratic time with a join each.
pub(crate) const IN_LINE_JOINS: usize = 64;

/// Whether a value of `ty` is one counted reference to an object whose release is its whole
/// drop: `Some(false)` for a share, a string, an array or a function value (a reference to a
/// closure object, whose release changes nothing but the count of a static object or of one
/// in a frame, D3 of `shared-function-values`), `Some(true)` for the nullable of one, whose
/// `null` is 0 and owns nothing; `None` for any other type.
fn counted_pointer(ty: &Type) -> Option<bool> {
    let single = |ty: &Type| {
        matches!(
            ty,
            Type::Rc(_) | Type::String | Type::WordArray | Type::IntArray | Type::Fn { .. }
        )
    };
    match ty {
        Type::Nullable(inner) if single(inner) => Some(true),
        other if single(other) => Some(false),
        _ => None,
    }
}

/// The blocks of `body` that no path from `bb0` reaches (D7 of `error-returns`):
/// those not reached from `bb0` through the successors of terminators.
/// For each block of `body`, its edges from reached blocks, and from the entry for `bb0`: the
/// jumps to it that lowering will emit, each from the lowering of its predecessor.
fn unlowered_predecessors(body: &Body, unreached: &[bool]) -> Vec<usize> {
    let mut edges = vec![0; body.blocks.len()];
    if let Some(entry) = edges.first_mut() {
        *entry = 1;
    }
    for (index, (_, block)) in body.blocks.iter().enumerate() {
        if unreached[index] {
            continue;
        }
        for successor in block.terminator.kind.successors() {
            edges[successor.0 as usize] += 1;
        }
    }
    edges
}

fn unreached_blocks(body: &Body) -> Vec<bool> {
    let count = body.blocks.len();
    let mut reached = vec![false; count];
    let mut stack = if count == 0 { Vec::new() } else { vec![0usize] };
    while let Some(block) = stack.pop() {
        if reached[block] {
            continue;
        }
        reached[block] = true;
        for successor in body.blocks[prism_mir::BlockId(block as u32)]
            .terminator
            .kind
            .successors()
        {
            stack.push(successor.0 as usize);
        }
    }
    reached.into_iter().map(|reached| !reached).collect()
}

/// Walks each reached straight-line run (`continued`) of `body` in execution order and returns:
///
/// 1. `block_local`: temporaries wholly assigned once, by a statement or a returning call, and
///    mentioned otherwise only after that assignment within a few blocks of the same run. Their
///    defining Cranelift block dominates every use, so they need no Cranelift variable. Limiting
///    the span keeps long-lived temporaries in `shared_variables` (and in memory when counted),
///    so register allocation never carries thousands of SSA values across a long run of calls.
/// 2. `long_lived_in_run`: locals read more than `LONG_LIVED_RUN_SPAN` blocks after their last
///    whole write within a single run (matching `variables::SHARED_LIVE_BLOCKS`), which are
///    guaranteed to exceed `SHARED_LIVE_BLOCKS` in `shared_variables`. Counted locals among them
///    go straight to a stack slot without entering `shared_variables`.
fn scan_runs(
    body: &Body,
    continued: &[bool],
    unreached: &[bool],
    skipped_drops: &[bool],
) -> (Vec<bool>, Vec<bool>) {
    const MAX_RUN_SPAN: usize = 8;
    const LONG_LIVED_RUN_SPAN: usize = 32;
    #[derive(Clone, Copy, PartialEq)]
    enum Seen {
        Never,
        /// Assigned in straight-line run `run` at `step` blocks from its start.
        Assigned {
            run: usize,
            step: usize,
        },
        Disqualified,
    }
    struct RunScan {
        seen: Vec<Seen>,
        /// The `(run, step)` of each local's most recent whole write.
        last_write: Vec<(usize, usize)>,
        long_lived: Vec<bool>,
    }
    impl RunScan {
        fn mention(&mut self, local: LocalId, run: usize, step: usize, whole_assignment: bool) {
            let index = local.0 as usize;
            if whole_assignment {
                self.last_write[index] = (run, step);
            } else {
                let (write_run, write_step) = self.last_write[index];
                let span = if write_run == run {
                    step.saturating_sub(write_step)
                } else {
                    step
                };
                if span > LONG_LIVED_RUN_SPAN {
                    self.long_lived[index] = true;
                }
            }
            let entry = &mut self.seen[index];
            *entry = match *entry {
                Seen::Never if whole_assignment => Seen::Assigned { run, step },
                Seen::Assigned {
                    run: assigned_run,
                    step: assigned_step,
                } if assigned_run == run
                    && !whole_assignment
                    && step.saturating_sub(assigned_step) <= MAX_RUN_SPAN =>
                {
                    *entry
                }
                _ => Seen::Disqualified,
            };
        }

        fn mention_place(&mut self, place: &Place, run: usize, step: usize) {
            self.mention(place.local, run, step, false);
        }

        fn mention_operand(&mut self, operand: &Operand, run: usize, step: usize) {
            match operand {
                Operand::Copy(place, _) | Operand::Move(place, _) => {
                    self.mention_place(place, run, step)
                }
                Operand::Constant(_) => {}
            }
        }
    }
    let count = body.locals.len();
    let mut scan = RunScan {
        seen: vec![Seen::Never; count],
        last_write: vec![(usize::MAX, 0); count],
        long_lived: vec![false; count],
    };
    for run in 0..body.blocks.len() {
        if continued[run] || unreached[run] {
            continue;
        }
        let mut block = prism_mir::BlockId(run as u32);
        let mut step = 0usize;
        loop {
            let data = &body.blocks[block];
            for statement in &data.statements {
                match &statement.kind {
                    StatementKind::Assign(destination, rvalue) => {
                        match rvalue.as_ref() {
                            Rvalue::Use(operand)
                            | Rvalue::Unary(_, operand)
                            | Rvalue::Convert(operand)
                            | Rvalue::Box(operand)
                            | Rvalue::Unbox(operand)
                            | Rvalue::UnboxOrNull(operand)
                            | Rvalue::IsType(operand, _)
                            | Rvalue::WrapNullable(operand)
                            | Rvalue::Subtype(operand)
                            | Rvalue::Keep(operand) => scan.mention_operand(operand, run, step),
                            Rvalue::Binary(_, left, right) | Rvalue::Bits(_, left, right) => {
                                scan.mention_operand(left, run, step);
                                scan.mention_operand(right, run, step);
                            }
                            Rvalue::Aggregate(_, operands) => {
                                for operand in operands {
                                    scan.mention_operand(operand, run, step);
                                }
                            }
                            Rvalue::Borrow { place, .. }
                            | Rvalue::Discriminant(place)
                            | Rvalue::Share(place)
                            | Rvalue::WeakMake(place)
                            | Rvalue::WeakRead(place)
                            | Rvalue::ErrorMatches(place, _)
                            | Rvalue::ErrorIsFatal(place)
                            | Rvalue::TakeNullable(place) => scan.mention_place(place, run, step),
                            Rvalue::TryResult | Rvalue::CaughtError => {}
                            Rvalue::Closure { captures, .. } => {
                                for place in captures.iter().filter_map(Capture::place) {
                                    scan.mention_place(place, run, step);
                                }
                            }
                            Rvalue::Template(_) => {
                                for operand in rvalue.template_operands() {
                                    scan.mention_operand(operand, run, step);
                                }
                            }
                        }
                        if destination.projections.is_empty() {
                            scan.mention(destination.local, run, step, true);
                        } else {
                            scan.mention_place(destination, run, step);
                        }
                    }
                    StatementKind::Read(place)
                    | StatementKind::KeepShare(place)
                    | StatementKind::CheckInitialized { place, .. } => {
                        scan.mention_place(place, run, step)
                    }
                    StatementKind::Destructure { source, parts, .. } => {
                        scan.mention(*source, run, step, false);
                        for (_, target) in parts {
                            scan.mention(*target, run, step, true);
                        }
                    }
                    StatementKind::StorageLive(_)
                    | StatementKind::StorageDead(_)
                    | StatementKind::GroupStart(_)
                    | StatementKind::GroupEnd(_) => {}
                    StatementKind::BeginAccess { place, record, .. } => {
                        scan.mention_place(place, run, step);
                        scan.mention(*record, run, step, true);
                    }
                    StatementKind::AccessDepth { record, .. } => {
                        scan.mention(*record, run, step, true)
                    }
                    StatementKind::EndAccesses { start, end, .. } => {
                        scan.mention(*start, run, step, false);
                        if let Some(end) = end {
                            scan.mention(*end, run, step, false);
                        }
                    }
                    StatementKind::WriteOut { value, .. } => {
                        scan.mention_operand(value, run, step);
                    }
                }
            }
            match &data.terminator.kind {
                TerminatorKind::SwitchInt { value, .. } => {
                    scan.mention_operand(value, run, step);
                }
                TerminatorKind::Call {
                    callee,
                    arguments,
                    destination,
                    target,
                    ..
                } => {
                    if let Callee::Value(place, _) = callee {
                        scan.mention_place(place, run, step);
                    }
                    for argument in arguments {
                        scan.mention_operand(argument, run, step);
                    }
                    if target.is_some() && destination.projections.is_empty() {
                        scan.mention(destination.local, run, step, true);
                    } else {
                        scan.mention_place(destination, run, step);
                        scan.seen[destination.local.0 as usize] = Seen::Disqualified;
                    }
                }
                TerminatorKind::ProtectedCall {
                    captures,
                    result_slot,
                    return_slot,
                    ..
                } => {
                    for capture in captures {
                        scan.mention_place(capture, run, step);
                        scan.seen[capture.local.0 as usize] = Seen::Disqualified;
                    }
                    if let Some(slot) = result_slot {
                        scan.seen[slot.0 as usize] = Seen::Disqualified;
                    }
                    if let Some(slot) = return_slot {
                        scan.seen[slot.0 as usize] = Seen::Disqualified;
                    }
                }
                TerminatorKind::Drop { place, .. } => {
                    if !skipped_drops
                        .get(block.0 as usize)
                        .copied()
                        .unwrap_or(false)
                    {
                        scan.mention_place(place, run, step);
                    }
                }
                TerminatorKind::Remembered {
                    composer,
                    destination,
                    ..
                } => {
                    scan.mention_operand(composer, run, step);
                    scan.mention_place(destination, run, step);
                    scan.seen[destination.local.0 as usize] = Seen::Disqualified;
                }
                TerminatorKind::Goto(_) | TerminatorKind::Return | TerminatorKind::Unreachable => {}
            }
            match data.terminator.kind.successors().as_slice() {
                [next] if continued[next.0 as usize] => {
                    block = *next;
                    step += 1;
                }
                _ => break,
            }
        }
    }
    let block_local = body
        .locals
        .iter()
        .map(|(local, declaration)| {
            declaration.kind == LocalKind::Temporary
                && matches!(scan.seen[local.0 as usize], Seen::Assigned { .. })
        })
        .collect();
    (block_local, scan.long_lived)
}

/// The locals whose address is taken: a borrow of the local itself, rather than of what it
/// points at, or a capture of it by a closure, whose environment holds its address (D5 of
/// `closures`), and the locals a closure copies, read from memory where it is built.
fn borrowed_locals(body: &Body) -> Vec<bool> {
    let mut borrowed = vec![false; body.locals.len()];
    let mut take_address = |place: &Place| {
        if place.projections.first() != Some(&Projection::Deref) {
            borrowed[place.local.0 as usize] = true;
        }
    };
    for (_, block) in body.blocks.iter() {
        for statement in &block.statements {
            if let StatementKind::Assign(_, rvalue) = &statement.kind {
                match rvalue.as_ref() {
                    Rvalue::Borrow { place, .. } => take_address(place),
                    // A borrowed capture's address is taken. A copied one is read from memory too:
                    // a closure copying many locals defined along a long chain of blocks would
                    // otherwise make Cranelift's SSA construction walk the chain once per local,
                    // quadratic in the body (`lambda-captures` of `compile_timing`).
                    Rvalue::Closure { captures, .. } => {
                        for capture in captures {
                            match capture {
                                Capture::Borrowed(place)
                                | Capture::Owned(Operand::Copy(place, _)) => take_address(place),
                                Capture::Owned(_) => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if let TerminatorKind::ProtectedCall {
            captures,
            result_slot,
            return_slot,
            ..
        } = &block.terminator.kind
        {
            for capture in captures {
                take_address(capture);
            }
            if let Some(slot) = result_slot {
                take_address(&Place::local(*slot));
            }
            if let Some(slot) = return_slot {
                take_address(&Place::local(*slot));
            }
        }
    }
    borrowed
}

fn signed_condition(operator: BinaryOperator) -> Result<IntCC, BackendError> {
    Ok(match operator {
        BinaryOperator::Equal => IntCC::Equal,
        BinaryOperator::NotEqual => IntCC::NotEqual,
        BinaryOperator::Less => IntCC::SignedLessThan,
        BinaryOperator::LessOrEqual => IntCC::SignedLessThanOrEqual,
        BinaryOperator::Greater => IntCC::SignedGreaterThan,
        BinaryOperator::GreaterOrEqual => IntCC::SignedGreaterThanOrEqual,
        other => {
            return Err(BackendError::new(format!(
                "{} is not a comparison",
                other.as_str()
            )))
        }
    })
}

fn unsigned_condition(operator: BinaryOperator) -> Result<IntCC, BackendError> {
    Ok(match operator {
        BinaryOperator::Equal => IntCC::Equal,
        BinaryOperator::NotEqual => IntCC::NotEqual,
        BinaryOperator::Less => IntCC::UnsignedLessThan,
        BinaryOperator::LessOrEqual => IntCC::UnsignedLessThanOrEqual,
        BinaryOperator::Greater => IntCC::UnsignedGreaterThan,
        BinaryOperator::GreaterOrEqual => IntCC::UnsignedGreaterThanOrEqual,
        other => {
            return Err(BackendError::new(format!(
                "{} is not a comparison",
                other.as_str()
            )))
        }
    })
}

/// The IEEE comparison of `operator`: ordered, except `!=`, which is true for NaN (D11).
fn float_condition(operator: BinaryOperator) -> Result<FloatCC, BackendError> {
    Ok(match operator {
        BinaryOperator::Equal => FloatCC::Equal,
        BinaryOperator::NotEqual => FloatCC::NotEqual,
        BinaryOperator::Less => FloatCC::LessThan,
        BinaryOperator::LessOrEqual => FloatCC::LessThanOrEqual,
        BinaryOperator::Greater => FloatCC::GreaterThan,
        BinaryOperator::GreaterOrEqual => FloatCC::GreaterThanOrEqual,
        other => {
            return Err(BackendError::new(format!(
                "{} is not a comparison",
                other.as_str()
            )))
        }
    })
}

/// `ty` without its nullable layer.
fn peeled_nullable(ty: &Type) -> &Type {
    match ty {
        Type::Nullable(inner) => inner,
        other => other,
    }
}
