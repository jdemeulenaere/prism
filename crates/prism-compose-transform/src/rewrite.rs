//! Composing one body (D3 to D5, D8, D11 to D15 of `compose-transform`).
//!
//! The body's blocks are replayed in order into new blocks. A composable body first gets the
//! composer and its change words as arguments after its declared ones, every later local
//! renumbered. Then:
//!
//! - region markers become group starts and ends with their keys;
//! - composable calls get the composer and change words, each argument's two bits computed from
//!   a block-local map of what each local copies: a constant, or a parameter of the body, whose
//!   own bits are forwarded (D4), or a value the composition keeps, which is different when it
//!   can never be kept equal;
//! - values the composition keeps for a call and shares it keeps become keep operations (D10 of
//!   `composable-arguments-outlive`);
//! - `remember` and `key` become slot reads and writes and movable groups, and
//!   `currentComposer` a copy of the composer (D12, D13; D3 of `compose-library-in-prism`);
//! - every return goes to one end block, which ends the body group.
//!
//! The prologue that starts the body group, and for a skippable body keeps and compares the
//! arguments and decides whether to skip (D8, D11), is built last and becomes `bb0`. The new
//! temporaries are live from `bb0` to the return. One walk of the body, with constant work per
//! statement, argument and group.

use crate::stability::is_skippable;
use crate::{Appended, BodyKeys};
use prism_ast::Span;
use prism_mir::{
    BasicBlock, BitOperator, BlockId, Body, BodyId, BorrowOrigin, Callee, Capture,
    ComposerOperation, Constant, GroupId, GroupKey, LocalDeclaration, LocalId, LocalKind, MirFile,
    Operand, Place, Projection, Rvalue, Statement, StatementKind, Terminator, TerminatorKind,
};
use prism_typed_tree::ParameterKind;
use prism_typed_tree::{Arena, ArenaId, BuiltinFunction, Type, TypeTable};
use std::collections::HashMap;

/// How many parameters one change word describes (D4).
pub(crate) const PARAMETERS_PER_WORD: usize = 31;

/// The change bits of a parameter, uncertain being `0`.
pub(crate) const SAME: i64 = 1;
pub(crate) const DIFFERENT: i64 = 2;
pub(crate) const STATIC: i64 = 3;
/// The force bit, bit 0 of the first change word.
pub(crate) const FORCE: i64 = 1;
/// Added to the result of `keep` when the kept value changed (D8).
pub(crate) const KEEP_CHANGED: i64 = 4;

/// The number of change words of a composable with `parameters` parameters.
pub(crate) fn word_count(parameters: usize) -> usize {
    parameters.div_ceil(PARAMETERS_PER_WORD).max(1)
}

/// The word and the shift of parameter `index`'s two bits.
pub(crate) fn bit_position(index: usize) -> (usize, i64) {
    (
        index / PARAMETERS_PER_WORD,
        1 + 2 * (index % PARAMETERS_PER_WORD) as i64,
    )
}

/// The `(Int) -> Unit` type of restart functions.
pub(crate) fn word_function() -> Type {
    Type::Fn {
        is_compose: false,
        receiver: false,
        params: vec![Type::Long],
        kinds: vec![ParameterKind::Plain],
        ret: Box::new(Type::Unit),
    }
}

/// What a local holds a copy of, in the block being replayed (D4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    /// A constant or a value of a top-level `val`.
    Static,
    /// A shared borrow of a top-level `val`, whose referent copied out is static.
    TopLevelReference,
    /// Declared parameter `index` of the body (0-based), the receiver and context included.
    Parameter(usize),
    /// A reference to a value the composition keeps for this call that is never equal to the
    /// one it kept before, so always new (D8 of `composable-arguments-outlive`).
    Different,
}

/// The composed form of body `id` of `file`.
pub(crate) fn compose_body(
    file: &MirFile,
    id: BodyId,
    keys: &BodyKeys,
    appended: &mut Appended,
) -> Body {
    let original = &file.bodies[id];
    let mut rewriter = Rewriter::new(file, id, keys, appended);
    if original.is_compose {
        rewriter.add_composer_arguments();
    }
    rewriter.replay();
    rewriter.finish()
}

pub(crate) struct Rewriter<'a> {
    file: &'a MirFile,
    types: &'a TypeTable,
    id: BodyId,
    keys: &'a BodyKeys,
    appended: &'a mut Appended,
    body: Body,
    /// The original blocks, as the borrow checker left them, their locals renumbered.
    original: Vec<BasicBlock>,
    blocks: Vec<BasicBlock>,
    current: BlockId,
    pending: Vec<Statement>,
    /// The locals this rewrite adds, live from the entry to the return.
    temporaries: Vec<LocalId>,
    /// The number of declared parameters, the context and the receiver included.
    declared: usize,
    composer: Option<LocalId>,
    changed: Vec<LocalId>,
    /// Per declared parameter, the local holding what the body knows of it, once needed.
    bits: Vec<Option<LocalId>>,
    skippable: bool,
    /// The block every return of a composable body goes to.
    end: Option<BlockId>,
    /// The block that starts the replayed entry block.
    entry: BlockId,
    span: Span,
    /// What each local of the block being replayed copies.
    sources: HashMap<LocalId, Source>,
    /// The regions open in the block being replayed, innermost last.
    regions: Vec<GroupId>,
    /// The next ordinal of `key` calls, per region.
    key_ordinals: HashMap<Option<GroupId>, u32>,
    /// The next ordinal of call-site groups, per loop that a `continue` targets (D26).
    call_site_ordinals: HashMap<GroupId, u32>,
    /// A `Unit` temporary that operations without a result write.
    unit: Option<LocalId>,
}

impl<'a> Rewriter<'a> {
    fn new(file: &'a MirFile, id: BodyId, keys: &'a BodyKeys, appended: &'a mut Appended) -> Self {
        let body = file.bodies[id].clone();
        let declared = body.argument_count;
        let skippable = is_skippable(&body, &file.types);
        Rewriter {
            file,
            types: &file.types,
            id,
            keys,
            appended,
            span: body.span,
            original: Vec::new(),
            blocks: Vec::new(),
            current: BlockId(0),
            pending: Vec::new(),
            temporaries: Vec::new(),
            declared,
            composer: None,
            changed: Vec::new(),
            bits: vec![None; declared],
            skippable,
            end: None,
            entry: BlockId(0),
            body,
            sources: HashMap::new(),
            regions: Vec::new(),
            key_ordinals: HashMap::new(),
            call_site_ordinals: HashMap::new(),
            unit: None,
        }
    }

    /// Inserts `$composer` and the change words after the declared arguments, renumbering
    /// every later local (D19).
    fn add_composer_arguments(&mut self) {
        let words = word_count(self.declared);
        let added = 1 + words;
        let first = self.declared + 1;
        renumber_locals(&mut self.body, first, added);
        let old = std::mem::take(&mut self.body.locals).into_vec();
        let mut locals = Arena::new();
        let mut old = old.into_iter();
        for _ in 0..first {
            locals.alloc(old.next().expect("the return place and the arguments"));
        }
        let argument = |name: String| LocalDeclaration {
            ty: Type::Long,
            kind: LocalKind::Argument,
            mutable: false,
            is_cell: false,
            name: Some(name),
            binding: None,
            parameter_kind: ParameterKind::Plain,
            is_inline_parameter: false,
            span: self.span,
            scope_rank: 0,
        };
        self.composer = Some(locals.alloc(argument("$composer".to_string())));
        for word in 0..words {
            let name = if word == 0 {
                "$changed".to_string()
            } else {
                format!("$changed{}", word)
            };
            self.changed.push(locals.alloc(argument(name)));
        }
        for local in old {
            locals.alloc(local);
        }
        self.body.locals = locals;
        self.body.argument_count += added;
    }

    // Blocks.

    fn new_block(&mut self) -> BlockId {
        self.blocks.push(BasicBlock {
            statements: Vec::new(),
            terminator: Terminator {
                kind: TerminatorKind::Unreachable,
                span: self.span,
            },
        });
        BlockId((self.blocks.len() - 1) as u32)
    }

    /// Ends the current block with `kind`; the caller sets the next current block.
    fn terminate(&mut self, kind: TerminatorKind, span: Span) {
        let block = &mut self.blocks[self.current.index()];
        block.statements = std::mem::take(&mut self.pending);
        block.terminator = Terminator { kind, span };
    }

    fn push(&mut self, kind: StatementKind, span: Span) {
        self.pending.push(Statement { kind, span });
    }

    fn assign(&mut self, local: LocalId, rvalue: Rvalue, span: Span) {
        self.push(StatementKind::assign(Place::local(local), rvalue), span);
    }

    fn goto(&mut self, target: BlockId, span: Span) {
        self.terminate(TerminatorKind::Goto(target), span);
    }

    /// Ends the current block with a switch on `value` and continues nowhere.
    fn switch(&mut self, value: Operand, targets: Vec<(u64, BlockId)>, otherwise: BlockId) {
        let span = self.span;
        self.terminate(
            TerminatorKind::SwitchInt {
                value,
                targets,
                otherwise,
            },
            span,
        );
    }

    /// Ends the current block with a call writing `destination`, and continues in a new block.
    fn call(
        &mut self,
        callee: Callee,
        arguments: Vec<Operand>,
        parameters: Vec<Type>,
        destination: Place,
        span: Span,
    ) {
        self.call_with(callee, arguments, parameters, Vec::new(), destination, span)
    }

    /// [`Self::call`] with type arguments.
    fn call_with(
        &mut self,
        callee: Callee,
        arguments: Vec<Operand>,
        parameters: Vec<Type>,
        type_arguments: Vec<Type>,
        destination: Place,
        span: Span,
    ) {
        let next = self.new_block();
        let parameter_kinds = vec![ParameterKind::Plain; parameters.len()];
        self.terminate(
            TerminatorKind::Call {
                callee,
                arguments,
                parameters,
                parameter_kinds,
                inline_parameters: prism_mir::InlineParameters::NONE,
                type_arguments,
                destination,
                target: Some(next),
                is_compose: false,
                owned_parameters: prism_mir::OwnedParameters::None,
            },
            span,
        );
        self.current = next;
    }

    /// Ends the current block with a call of the function value at `callee`, read in place,
    /// whose error continues through a drop of that value at the error block of the intrinsic
    /// being expanded (D7 of `error-returns`), and continues in a new block.
    fn call_in_place(
        &mut self,
        callee: LocalId,
        arguments: Vec<Operand>,
        parameters: Vec<Type>,
        destination: Place,
        span: Span,
    ) {
        self.call(
            Callee::Value(Place::local(callee), span),
            arguments,
            parameters,
            destination,
            span,
        );
    }

    /// A call of a composer operation.
    fn operation(
        &mut self,
        operation: ComposerOperation,
        arguments: Vec<Operand>,
        parameters: Vec<Type>,
        destination: Place,
        span: Span,
    ) {
        self.call(
            Callee::Composer(operation),
            arguments,
            parameters,
            destination,
            span,
        );
    }

    // Locals.

    fn temporary(&mut self, ty: Type) -> LocalId {
        let local = self.body.locals.alloc(LocalDeclaration {
            ty,
            kind: LocalKind::Temporary,
            mutable: false,
            is_cell: false,
            name: None,
            binding: None,
            parameter_kind: ParameterKind::Plain,
            is_inline_parameter: false,
            span: self.span,
            scope_rank: 0,
        });
        self.temporaries.push(local);
        local
    }

    fn unit(&mut self) -> Place {
        let local = match self.unit {
            Some(local) => local,
            None => {
                let local = self.temporary(Type::Unit);
                self.unit = Some(local);
                local
            }
        };
        Place::local(local)
    }

    fn composer(&self) -> Operand {
        Operand::Copy(
            Place::local(self.composer.expect("a composable body has a composer")),
            self.span,
        )
    }

    fn copy(&self, local: LocalId) -> Operand {
        Operand::Copy(Place::local(local), self.span)
    }

    /// A word constant: a composer word, a change word or a mask of one.
    fn int(value: i64) -> Operand {
        Operand::Constant(Constant::Long(value))
    }

    /// A shift's count, an `Int` (D7 of `numeric-tower`).
    fn count(value: i64) -> Operand {
        Operand::Constant(Constant::Int(value))
    }

    fn declared_type(&self, index: usize) -> Type {
        self.body.locals[LocalId((index + 1) as u32)].ty.clone()
    }

    /// The local holding what the body knows of declared parameter `index` (D4): the bits it
    /// was passed, or in a skippable body same or different after its comparison.
    fn parameter_bits(&mut self, index: usize) -> LocalId {
        if let Some(local) = self.bits[index] {
            return local;
        }
        let local = self.temporary(Type::Long);
        self.bits[index] = Some(local);
        local
    }

    // Replaying the body.

    fn replay(&mut self) {
        let original = &self.file.bodies[self.id];
        // The regions open at each block's entry, whose nesting the validator checked.
        let open = prism_mir::open_regions(original).unwrap_or_else(|message| {
            panic!(
                "internal error: the regions of {} are not nested: {}",
                self.file.body_name(self.id),
                message
            )
        });
        self.original = std::mem::take(&mut self.body.blocks).into_vec();
        for _ in 0..self.original.len() {
            self.new_block();
        }
        if self.body.is_compose
            && (self.skippable
                || self
                    .original
                    .iter()
                    .any(|block| matches!(block.terminator.kind, TerminatorKind::Return)))
        {
            self.end = Some(self.new_block());
        }
        for (index, open) in open.into_iter().enumerate() {
            self.current = BlockId(index as u32);
            self.sources.clear();
            self.regions = open.unwrap_or_default();
            self.pending.clear();
            let block = std::mem::replace(
                &mut self.original[index],
                BasicBlock {
                    statements: Vec::new(),
                    terminator: Terminator {
                        kind: TerminatorKind::Unreachable,
                        span: self.span,
                    },
                },
            );
            for statement in block.statements {
                self.statement(statement);
            }
            self.terminator(block.terminator);
        }
        self.pending.clear();
    }

    fn statement(&mut self, statement: Statement) {
        let span = statement.span;
        match statement.kind {
            StatementKind::GroupStart(group) => {
                let key = GroupKey {
                    hash: self.keys.region_or_body(self.id, Some(group)),
                    label: self.file.bodies[self.id].groups[group].step.describe(),
                };
                let composer = self.composer();
                let unit = self.unit();
                self.operation(
                    ComposerOperation::StartGroup { key },
                    vec![composer],
                    vec![Type::Long],
                    unit,
                    span,
                );
                self.regions.push(group);
            }
            StatementKind::GroupEnd(_) => {
                let composer = self.composer();
                let unit = self.unit();
                self.operation(
                    ComposerOperation::EndGroup,
                    vec![composer],
                    vec![Type::Long],
                    unit,
                    span,
                );
                self.regions.pop();
            }
            // A value the composition keeps for a call, in the slot at the cursor of the group
            // open here (D10 of `composable-arguments-outlive`).
            StatementKind::Assign(place, rvalue) if matches!(*rvalue, Rvalue::Keep(_)) => {
                let Rvalue::Keep(operand) = *rvalue else {
                    unreachable!("matched above")
                };
                let value_type = match &operand {
                    Operand::Move(moved, _) | Operand::Copy(moved, _) => {
                        moved.ty(&self.body, self.types)
                    }
                    Operand::Constant(_) => panic!("internal error: a kept constant"),
                };
                if let Some(local) = place.as_local() {
                    // A value that never compares equal is always new. A kept reference to
                    // an object compares as one word, by identity: the same object keeps
                    // its slot, so the callee sees the same address (D22 of `classes`).
                    // A string compares by `==` (D13 of `strings-as-objects`).
                    if self.types.is_copy(&value_type)
                        || value_type.is_function_value()
                        || self.types.is_object_reference(&value_type)
                        || value_type.is_string_value()
                    {
                        self.sources.remove(&local);
                    } else {
                        self.sources.insert(local, Source::Different);
                    }
                }
                let composer = self.composer();
                self.operation(
                    ComposerOperation::KeepValue(value_type.clone()),
                    vec![composer, operand],
                    vec![Type::Long, value_type],
                    place,
                    span,
                );
            }
            StatementKind::Assign(place, rvalue) => {
                self.note_assignment(&place, &rvalue);
                self.pending.push(Statement {
                    kind: StatementKind::Assign(place, rvalue),
                    span,
                });
            }
            // A share of an `Rc` the call after it is given a place through (D3 of
            // `composable-arguments-outlive`).
            StatementKind::KeepShare(shared) => {
                let share_type = shared.ty(&self.body, self.types);
                let reference = Type::Reference {
                    mutable: false,
                    inner: Box::new(share_type.clone()),
                };
                let borrow = self.temporary(reference.clone());
                self.assign(
                    borrow,
                    Rvalue::Borrow {
                        mutable: false,
                        origin: BorrowOrigin::Argument,
                        place: shared,
                    },
                    span,
                );
                let composer = self.composer();
                let unit = self.unit();
                self.operation(
                    ComposerOperation::KeepShare(share_type),
                    vec![composer, Operand::Move(Place::local(borrow), span)],
                    vec![Type::Long, reference],
                    unit,
                    span,
                );
            }
            StatementKind::Destructure {
                source,
                variant,
                parts,
            } => {
                for (_, target) in &parts {
                    self.sources.remove(target);
                }
                self.pending.push(Statement {
                    kind: StatementKind::Destructure {
                        source,
                        variant,
                        parts,
                    },
                    span,
                });
            }
            kind => self.pending.push(Statement { kind, span }),
        }
    }

    /// Records what the assigned local copies, for the change bits of a later call (D4).
    fn note_assignment(&mut self, place: &Place, rvalue: &Rvalue) {
        // A local borrowed mutably, by a borrow or a closure, may be written through that
        // borrow later in the block, so what it copied is forgotten.
        match rvalue {
            Rvalue::Borrow {
                mutable: true,
                place: borrowed,
                ..
            } => {
                self.sources.remove(&borrowed.local);
            }
            Rvalue::Closure { captures, .. } => {
                for capture in captures {
                    if let Capture::Borrowed(borrowed) = capture {
                        self.sources.remove(&borrowed.local);
                    }
                }
            }
            _ => {}
        }
        let Some(local) = place.as_local() else {
            self.sources.remove(&place.local);
            return;
        };
        let source = match rvalue {
            Rvalue::Use(Operand::Constant(Constant::TopLevelValue(_))) => {
                Some(Source::TopLevelReference)
            }
            Rvalue::Use(Operand::Constant(_)) => Some(Source::Static),
            Rvalue::Use(Operand::Copy(source, _) | Operand::Move(source, _))
            | Rvalue::WrapNullable(Operand::Copy(source, _) | Operand::Move(source, _))
            | Rvalue::Subtype(Operand::Copy(source, _) | Operand::Move(source, _)) => {
                self.place_source(source)
            }
            // A borrow of a top-level value, or of a part of it named by fields alone, is
            // static, and a reborrow of a whole borrowed parameter forwards its bits (D10 of
            // `strong-skipping`). An element chosen by an index is another place whenever the
            // index changes, so it is uncertain.
            Rvalue::Borrow {
                mutable: false,
                place: borrowed,
                ..
            } if borrowed.projections.first() == Some(&Projection::Deref) => {
                // A part reached through a `var` field may be written through any reference
                // (D10 of `mutable-fields-through-references`).
                if self.sources.get(&borrowed.local) == Some(&Source::TopLevelReference)
                    && !crosses_var_field(&self.body, self.types, borrowed)
                {
                    Some(Source::Static)
                } else if borrowed.projections.len() == 1
                    && borrowed.local.index() >= 1
                    && borrowed.local.index() <= self.declared
                {
                    Some(Source::Parameter(borrowed.local.index() - 1))
                } else {
                    None
                }
            }
            _ => None,
        };
        match source {
            Some(source) => {
                self.sources.insert(local, source);
            }
            None => {
                self.sources.remove(&local);
            }
        }
    }

    /// What reading `place` gives a copy of, when the transform knows it.
    fn place_source(&self, place: &Place) -> Option<Source> {
        match place.projections.as_slice() {
            [] if place.local.index() >= 1 && place.local.index() <= self.declared => {
                Some(Source::Parameter(place.local.index() - 1))
            }
            [] => self
                .sources
                .get(&place.local)
                .copied()
                .filter(|source| *source != Source::TopLevelReference),
            [Projection::Deref] => (self.sources.get(&place.local)
                == Some(&Source::TopLevelReference))
            .then_some(Source::Static),
            _ => None,
        }
    }

    fn terminator(&mut self, terminator: Terminator) {
        let span = terminator.span;
        match terminator.kind {
            TerminatorKind::Return => match self.end {
                Some(end) => self.goto(end, span),
                None => self.terminate(TerminatorKind::Return, span),
            },
            TerminatorKind::Call {
                callee: Callee::Builtin(builtin),
                arguments,
                parameters,
                parameter_kinds,
                inline_parameters,
                type_arguments,
                destination,
                target,
                is_compose,
                owned_parameters,
            } if builtin.is_compose_runtime() => {
                let call = IntrinsicCall {
                    builtin,
                    arguments,
                    parameters,
                    type_arguments,
                    destination,
                    target,
                    span,
                };
                if builtin == BuiltinFunction::Remember && self.body.is_compose {
                    if let Some(target) = call.target {
                        if self.start_call_site_group(span) {
                            let after = self.new_block();
                            self.intrinsic(IntrinsicCall {
                                target: Some(after),
                                ..call
                            });
                            self.current = after;
                            self.end_call_site_group(target, span);
                        } else {
                            self.intrinsic(call);
                        }
                    } else {
                        // A `remember` whose calculation diverges (`T = Nothing`) leaves any
                        // call-site group open as a diverging composable call does; the pass
                        // driver closes open groups on unwind.
                        self.start_call_site_group(span);
                        self.intrinsic(call);
                    }
                } else if self.body.is_compose {
                    self.intrinsic(call);
                } else {
                    // A composable intrinsic outside a composable body never type-checks.
                    let IntrinsicCall {
                        arguments,
                        parameters,
                        type_arguments,
                        destination,
                        target,
                        ..
                    } = call;
                    self.terminate(
                        TerminatorKind::Call {
                            callee: Callee::Builtin(builtin),
                            arguments,
                            parameters,
                            parameter_kinds,
                            inline_parameters,
                            type_arguments,
                            destination,
                            target,
                            is_compose,
                            owned_parameters,
                        },
                        span,
                    );
                }
            }
            TerminatorKind::Call {
                callee,
                mut arguments,
                mut parameters,
                mut parameter_kinds,
                inline_parameters,
                type_arguments,
                destination,
                target,
                is_compose: true,
                owned_parameters,
            } if self.body.is_compose => {
                let wrapped = self.start_call_site_group(span);
                let words = self.change_words(&arguments, span);
                arguments.push(self.composer());
                parameters.push(Type::Long);
                parameter_kinds.push(ParameterKind::Plain);
                for word in words {
                    arguments.push(word);
                    parameters.push(Type::Long);
                    parameter_kinds.push(ParameterKind::Plain);
                }
                if let Some(local) = destination.as_local() {
                    self.sources.remove(&local);
                }
                // A call-site group ends when the call returns; a call that never returns
                // leaves it open, as it leaves its caller's groups.
                let (call_target, after) = match target {
                    Some(target) if wrapped => {
                        let after = self.new_block();
                        (Some(after), Some((after, target)))
                    }
                    target => (target, None),
                };
                self.terminate(
                    TerminatorKind::Call {
                        callee,
                        arguments,
                        parameters,
                        parameter_kinds,
                        inline_parameters,
                        type_arguments,
                        destination,
                        target: call_target,
                        is_compose: true,
                        owned_parameters,
                    },
                    span,
                );
                if let Some((after, target)) = after {
                    self.current = after;
                    self.end_call_site_group(target, span);
                }
            }
            kind => {
                match &kind {
                    TerminatorKind::Call { destination, .. } => {
                        if let Some(local) = destination.as_local() {
                            self.sources.remove(&local);
                        }
                    }
                    TerminatorKind::ProtectedCall {
                        captures,
                        result_slot,
                        return_slot,
                        ..
                    } => {
                        for capture in captures {
                            self.sources.remove(&capture.local);
                        }
                        if let Some(slot) = result_slot {
                            self.sources.remove(slot);
                        }
                        if let Some(slot) = return_slot {
                            self.sources.remove(slot);
                        }
                    }
                    _ => {}
                }
                self.terminate(kind, span)
            }
        }
    }

    /// Starts the call-site group of a composable call or `remember` made directly in a loop
    /// that a `continue` targets, and returns whether it did (D26). A `continue` can skip a
    /// call in one iteration and not in another, so without it calls of one composable at two
    /// call sites, or two `remember`s, could match each other's groups and slots, and trust
    /// change bits meant for another call. The key is the call's ordinal among the loop's
    /// direct calls in block order.
    fn start_call_site_group(&mut self, span: Span) -> bool {
        let Some(&region) = self.regions.last() else {
            return false;
        };
        if !self.file.bodies[self.id].groups[region].continued {
            return false;
        }
        let ordinal = self.call_site_ordinals.entry(region).or_insert(0);
        let key = GroupKey {
            hash: crate::keys::call_site_key(
                self.keys.region_or_body(self.id, Some(region)),
                *ordinal,
            ),
            label: format!("call {}", ordinal),
        };
        *ordinal += 1;
        let composer = self.composer();
        let unit = self.unit();
        self.operation(
            ComposerOperation::StartGroup { key },
            vec![composer],
            vec![Type::Long],
            unit,
            span,
        );
        true
    }

    /// Ends a call-site group in the current block, then continues at `target`.
    fn end_call_site_group(&mut self, target: BlockId, span: Span) {
        let composer = self.composer();
        let unit = self.unit();
        self.operation(
            ComposerOperation::EndGroup,
            vec![composer],
            vec![Type::Long],
            unit,
            span,
        );
        self.goto(target, span);
    }

    /// The change words of a composable call with `arguments`, in the callee's parameter order
    /// (D4): static for a constant or a value of a top-level `val`, the caller's own bits for a
    /// copy of its parameter, uncertain otherwise. A word with no forwarded bits is a constant.
    fn change_words(&mut self, arguments: &[Operand], span: Span) -> Vec<Operand> {
        let words = word_count(arguments.len());
        let mut constants = vec![0i64; words];
        let mut forwarded: Vec<Vec<(LocalId, i64)>> = vec![Vec::new(); words];
        for (index, argument) in arguments.iter().enumerate() {
            let (word, shift) = bit_position(index);
            let source = match argument {
                Operand::Constant(_) => Some(Source::Static),
                Operand::Copy(place, _) | Operand::Move(place, _) => self.place_source(place),
            };
            match source {
                Some(Source::Static) => constants[word] |= STATIC << shift,
                Some(Source::Different) => constants[word] |= DIFFERENT << shift,
                Some(Source::Parameter(parameter)) => {
                    let bits = self.parameter_bits(parameter);
                    forwarded[word].push((bits, shift));
                }
                Some(Source::TopLevelReference) | None => {}
            }
        }
        let mut operands = Vec::with_capacity(words);
        for (constant, forwarded) in constants.into_iter().zip(forwarded) {
            if forwarded.is_empty() {
                operands.push(Self::int(constant));
                continue;
            }
            let word = self.temporary(Type::Long);
            self.assign(word, Rvalue::Use(Self::int(constant)), span);
            for (bits, shift) in forwarded {
                let part = self.temporary(Type::Long);
                self.assign(
                    part,
                    Rvalue::Bits(BitOperator::ShiftLeft, self.copy(bits), Self::count(shift)),
                    span,
                );
                self.assign(
                    word,
                    Rvalue::Bits(BitOperator::Or, self.copy(word), self.copy(part)),
                    span,
                );
            }
            operands.push(self.copy(word));
        }
        operands
    }

    // The intrinsics of `/prism/compose/runtime` (D12, D13, D15).

    fn intrinsic(&mut self, call: IntrinsicCall) {
        let IntrinsicCall {
            builtin,
            arguments,
            parameters,
            type_arguments,
            destination,
            target,
            span,
        } = call;
        match builtin {
            // The body's own composer (D3 of `compose-library-in-prism`).
            BuiltinFunction::CurrentComposer => {
                let target = target.expect("currentComposer returns");
                let composer = self.composer();
                self.push(
                    StatementKind::assign(destination, Rvalue::Use(composer)),
                    span,
                );
                self.goto(target, span);
            }
            BuiltinFunction::Remember => self.remember(
                arguments,
                parameters,
                type_arguments,
                destination,
                target,
                span,
            ),
            BuiltinFunction::Key => {
                let target = target.expect("key returns");
                self.key(arguments, target, span);
            }
            other => panic!("internal error: {} is no compose intrinsic", other.name()),
        }
    }

    /// `remember(keys..., calculation)` (D12): each key compared with its slot, which always
    /// advances the cursor; when none changed, the slot of the value read; when it is missing
    /// or a key changed, the calculation run and its result stored, forgetting the old value.
    fn remember(
        &mut self,
        mut arguments: Vec<Operand>,
        parameters: Vec<Type>,
        type_arguments: Vec<Type>,
        destination: Place,
        target: Option<BlockId>,
        span: Span,
    ) {
        let value_type = type_arguments[0].clone();
        // The value's type as written, after the keys' types, where it names a class or an
        // interface: the slot's type, whose fingerprint tells `MutableState<Int>` from
        // `MutableState<String>` (`compose`, "State Whose Type Changed Is Reset").
        let slot_type = type_arguments
            .get(arguments.len())
            .cloned()
            .unwrap_or_else(|| value_type.clone());
        let calculation = arguments.pop().expect("a calculation");
        let calculation = self.held_in_local(calculation, parameters.last().unwrap(), span);
        let Some(target) = target else {
            // A diverging `remember` (`T = Nothing`, e.g. `remember { throw ... }`) has no slot
            // value to read or store: still consume any key operands via `Changed`, open the
            // creation window, and call `calculation` as a diverging terminator.
            for (index, key) in arguments.into_iter().enumerate() {
                let key_type = parameters[index].substitute(&type_arguments);
                let result = self.temporary(Type::Bool);
                let composer = self.composer();
                self.operation(
                    ComposerOperation::Changed(key_type.clone()),
                    vec![composer, key],
                    vec![Type::Long, key_type],
                    Place::local(result),
                    span,
                );
            }
            let calculation_type = self.body.locals[calculation].ty.clone();
            let calculation_parameters = match &calculation_type {
                Type::Fn { params, .. } => params.clone(),
                _ => Vec::new(),
            };
            let composer = self.composer();
            let unit = self.unit();
            self.operation(
                ComposerOperation::BeginRemember,
                vec![composer],
                vec![Type::Long],
                unit,
                span,
            );
            self.terminate(
                TerminatorKind::Call {
                    callee: Callee::Value(Place::local(calculation), span),
                    arguments: Vec::new(),
                    parameters: calculation_parameters,
                    parameter_kinds: Vec::new(),
                    inline_parameters: prism_mir::InlineParameters::NONE,
                    type_arguments: Vec::new(),
                    destination,
                    target: None,
                    is_compose: false,
                    owned_parameters: prism_mir::OwnedParameters::default(),
                },
                span,
            );
            return;
        };
        let changed = self.temporary(Type::Bool);
        self.assign(
            changed,
            Rvalue::Use(Operand::Constant(Constant::Bool(false))),
            span,
        );
        for (index, key) in arguments.into_iter().enumerate() {
            let key_type = parameters[index].substitute(&type_arguments);
            let result = self.temporary(Type::Bool);
            let composer = self.composer();
            self.operation(
                ComposerOperation::Changed(key_type.clone()),
                vec![composer, key],
                vec![Type::Long, key_type],
                Place::local(result),
                span,
            );
            let set = self.new_block();
            let next = self.new_block();
            self.switch(self.copy(result), vec![(0, next)], set);
            self.current = set;
            self.assign(
                changed,
                Rvalue::Use(Operand::Constant(Constant::Bool(true))),
                span,
            );
            self.goto(next, span);
            self.current = next;
        }
        let read = self.new_block();
        let compute = self.new_block();
        let done = self.new_block();
        self.switch(self.copy(changed), vec![(0, read)], compute);
        self.current = read;
        let composer = self.composer();
        self.terminate(
            TerminatorKind::Remembered {
                composer,
                slot_type: slot_type.clone(),
                destination: destination.clone(),
                found: done,
                missing: compute,
            },
            span,
        );
        self.current = compute;
        let value = self.temporary(value_type.clone());
        let calculation_type = self.body.locals[calculation].ty.clone();
        let calculation_parameters = match &calculation_type {
            Type::Fn { params, .. } => params.clone(),
            _ => Vec::new(),
        };
        // The window in which the calculation may create states (D15 of `owned-state`).
        let composer = self.composer();
        let unit = self.unit();
        self.operation(
            ComposerOperation::BeginRemember,
            vec![composer],
            vec![Type::Long],
            unit,
            span,
        );
        self.call_in_place(
            calculation,
            Vec::new(),
            calculation_parameters,
            Place::local(value),
            span,
        );
        // A `Copy` value is given by copy; a function value is given as an owned share (matching
        // the `found` path's retain); any other is moved into its slot and lent from there, the
        // same borrow the found path gives (D6 of `owned-state`).
        let copied = self.types.is_copy(&value_type);
        let shared_fn = value_type.is_function_value();
        let stored = if copied {
            self.push(
                StatementKind::assign(destination, Rvalue::Use(self.copy(value))),
                span,
            );
            self.unit()
        } else if shared_fn {
            let extra = self.temporary(value_type.clone());
            self.assign(extra, Rvalue::Share(Place::local(value)), span);
            self.push(
                StatementKind::assign(
                    destination,
                    Rvalue::Use(Operand::Move(Place::local(extra), span)),
                ),
                span,
            );
            self.unit()
        } else {
            destination
        };
        let composer = self.composer();
        let operand = if copied {
            self.copy(value)
        } else {
            Operand::Move(Place::local(value), span)
        };
        self.operation(
            ComposerOperation::SetSlot(slot_type),
            vec![composer, operand],
            vec![Type::Long, value_type],
            stored,
            span,
        );
        let composer = self.composer();
        let unit = self.unit();
        self.operation(
            ComposerOperation::EndRemember,
            vec![composer],
            vec![Type::Long],
            unit,
            span,
        );
        self.goto(done, span);
        self.current = done;
        // The calculation was moved into the call, which would have dropped it.
        self.drop_then(Place::local(calculation), target, span);
    }

    /// `key(value) { content }` (D13): the content called in a movable group of the region's
    /// next `key` key, whose data key is `value`.
    fn key(&mut self, mut arguments: Vec<Operand>, target: BlockId, span: Span) {
        let content_type = match &arguments[1] {
            Operand::Copy(place, _) | Operand::Move(place, _) => place.ty(&self.body, self.types),
            Operand::Constant(_) => panic!("internal error: a constant content"),
        };
        let content = arguments.pop().expect("the content");
        let content = self.held_in_local(content, &content_type, span);
        let value = arguments.pop().expect("the key's value");
        let region = self.regions.last().copied();
        let ordinal = self.key_ordinals.entry(region).or_insert(0);
        let key = GroupKey {
            hash: crate::keys::movable_key(self.keys.region_or_body(self.id, region), *ordinal),
            label: format!("key {}", ordinal),
        };
        *ordinal += 1;
        let composer = self.composer();
        let unit = self.unit();
        self.operation(
            ComposerOperation::StartMovableGroup { key },
            vec![composer, value],
            vec![Type::Long, Type::Int],
            unit.clone(),
            span,
        );
        let words = self.change_words(&[], span);
        let mut call_arguments = vec![self.composer()];
        call_arguments.extend(words);
        let call_parameters = vec![Type::Long; call_arguments.len()];
        let calling = self.current;
        self.call_in_place(content, call_arguments, call_parameters, unit.clone(), span);
        // The call of a composable function value is composable.
        if let TerminatorKind::Call { is_compose, .. } =
            &mut self.blocks[calling.index()].terminator.kind
        {
            *is_compose = true;
        }
        let composer = self.composer();
        self.operation(
            ComposerOperation::EndGroup,
            vec![composer],
            vec![Type::Long],
            unit,
            span,
        );
        self.drop_then(Place::local(content), target, span);
    }

    /// `operand`, of type `ty`, in a whole local: its own when it moves one, else a temporary.
    fn held_in_local(&mut self, operand: Operand, ty: &Type, span: Span) -> LocalId {
        match &operand {
            Operand::Move(place, _) | Operand::Copy(place, _) if place.projections.is_empty() => {
                place.local
            }
            _ => {
                let local = self.temporary(ty.clone());
                self.assign(local, Rvalue::Use(operand), span);
                local
            }
        }
    }

    /// Drops `place` when its type needs a drop, then goes to `target`.
    fn drop_then(&mut self, place: Place, target: BlockId, span: Span) {
        let ty = place.ty(&self.body, self.types);
        if prism_mir::needs_drop(&ty, self.types) {
            self.terminate(TerminatorKind::Drop { place, target }, span);
        } else {
            self.goto(target, span);
        }
    }

    // The prologue and the end.

    fn finish(mut self) -> Body {
        if self.body.is_compose {
            self.composable_prologue_and_end();
        }
        // Every new temporary is live from the entry to every return.
        let lives: Vec<Statement> = self
            .temporaries
            .iter()
            .map(|local| Statement {
                kind: StatementKind::StorageLive(*local),
                span: self.span,
            })
            .collect();
        let deads: Vec<Statement> = self
            .temporaries
            .iter()
            .rev()
            .map(|local| Statement {
                kind: StatementKind::StorageDead(*local),
                span: self.span,
            })
            .collect();
        for block in &mut self.blocks {
            if matches!(block.terminator.kind, TerminatorKind::Return) {
                block.statements.extend(deads.iter().cloned());
            }
        }
        let entry = &mut self.blocks[0].statements;
        let rest = std::mem::take(entry);
        entry.extend(lives);
        entry.extend(rest);
        let mut arena = Arena::new();
        for block in self.blocks {
            arena.alloc(block);
        }
        self.body.blocks = arena;
        self.body.groups = Arena::new();
        prism_mir::merge_goto_blocks(&mut self.body);
        self.body
    }

    /// Builds the entry and the end of a composable body: the replayed entry block moves out of
    /// `bb0`, which becomes the prologue starting the body group (D11).
    fn composable_prologue_and_end(&mut self) {
        // The replayed entry moves to a block of its own; nothing jumps to `bb0`.
        let moved = self.new_block();
        self.blocks.swap(0, moved.index());
        self.entry = moved;
        for block in &mut self.blocks {
            for successor in block.terminator.kind.successors_mut() {
                if *successor == BlockId(0) {
                    *successor = moved;
                }
            }
        }
        let (key, label) = self.keys.body(self.id);
        let key = GroupKey {
            hash: key,
            label: label.to_string(),
        };
        self.current = BlockId(0);
        let end = self.end;
        let ret = end.map(|_| self.new_block());
        if self.body.explicit_groups {
            // No group of its own: the body runs in its caller's group, at the call's position
            // (D5 of `compose-library-in-prism`).
            self.compute_passed_bits();
            self.goto(self.entry, self.span);
            if let (Some(end), Some(ret)) = (end, ret) {
                self.current = end;
                self.goto(ret, self.span);
            }
        } else if self.skippable {
            self.skippable_prologue(key);
            self.skippable_end(
                end.expect("a skippable composable has an end"),
                ret.expect("a skippable composable has a return"),
            );
        } else {
            self.compute_passed_bits();
            let composer = self.composer();
            let unit = self.unit();
            self.operation(
                ComposerOperation::StartGroup { key },
                vec![composer],
                vec![Type::Long],
                unit.clone(),
                self.span,
            );
            self.goto(self.entry, self.span);
            if let (Some(end), Some(ret)) = (end, ret) {
                self.current = end;
                let composer = self.composer();
                self.operation(
                    ComposerOperation::EndGroup,
                    vec![composer],
                    vec![Type::Long],
                    unit,
                    self.span,
                );
                self.goto(ret, self.span);
            }
        }
        if let Some(ret) = ret {
            self.current = ret;
            self.terminate(TerminatorKind::Return, self.span);
        }
    }

    /// Assigns, in the current block, each parameter's bits as the body was passed them, for
    /// the parameters whose bits a call forwards.
    fn compute_passed_bits(&mut self) {
        for index in 0..self.declared {
            let Some(bits) = self.bits[index] else {
                continue;
            };
            let (word, shift) = bit_position(index);
            let word = self.changed[word];
            self.assign(
                bits,
                Rvalue::Bits(BitOperator::ShiftRight, self.copy(word), Self::count(shift)),
                self.span,
            );
            self.assign(
                bits,
                Rvalue::Bits(BitOperator::And, self.copy(bits), Self::int(3)),
                self.span,
            );
        }
    }

    /// The prologue of a skippable body (D7, D8, D11), from the current block: the restart
    /// group; each argument kept by its bits; the skip decision.
    fn skippable_prologue(&mut self, key: GroupKey) {
        let span = self.span;
        for index in 0..self.declared {
            self.parameter_bits(index);
        }
        let composer = self.composer();
        let unit = self.unit();
        self.operation(
            ComposerOperation::StartRestartGroup { key },
            vec![composer],
            vec![Type::Long],
            unit.clone(),
            span,
        );
        // `KEEP_CHANGED` is or-ed into `dirty` for each argument that changed.
        let dirty = self.temporary(Type::Long);
        self.assign(dirty, Rvalue::Use(Self::int(0)), span);
        for index in 0..self.declared {
            self.keep_parameter(index, dirty);
        }
        self.assign(
            dirty,
            Rvalue::Bits(BitOperator::And, self.copy(dirty), Self::int(KEEP_CHANGED)),
            span,
        );
        // Skip when nothing forces the body, nothing changed and the scope is valid.
        let body = self.new_block();
        let check = self.new_block();
        let ask = self.new_block();
        let skip = self.new_block();
        let force = self.temporary(Type::Long);
        self.assign(
            force,
            Rvalue::Bits(
                BitOperator::And,
                self.copy(self.changed[0]),
                Self::int(FORCE),
            ),
            span,
        );
        self.switch(self.copy(force), vec![(0, check)], body);
        self.current = check;
        self.switch(self.copy(dirty), vec![(0, ask)], body);
        self.current = ask;
        let skipping = self.temporary(Type::Bool);
        let composer = self.composer();
        self.operation(
            ComposerOperation::Skipping,
            vec![composer],
            vec![Type::Long],
            Place::local(skipping),
            span,
        );
        self.switch(self.copy(skipping), vec![(0, body)], skip);
        self.current = skip;
        let composer = self.composer();
        self.operation(
            ComposerOperation::SkipToGroupEnd,
            vec![composer],
            vec![Type::Long],
            unit,
            span,
        );
        // A skipped body still releases the parameters it owns, strings, which its own drops
        // at the end of the body would have (D13 of `strings-as-objects`).
        for index in 0..self.declared {
            let parameter = Place::local(LocalId((index + 1) as u32));
            let next = self.new_block();
            self.drop_then(parameter, next, span);
            self.current = next;
        }
        let end = self.end.expect("an end");
        self.goto(end, span);
        self.current = body;
        self.goto(self.entry, span);
    }

    /// Keeps declared parameter `index` in the next slot of the restart group by its bits
    /// (D8), by one call of the runtime's `keep`: uncertain compares it, different stores it,
    /// same and static read past the kept slot, storing it only when there is none. A `Copy`
    /// value is kept by copy and compared by `==`, a reference by its address (D8 of
    /// `composable-arguments-outlive`). Sets its bits to what the body now knows, and or-s
    /// `KEEP_CHANGED` into `dirty` when it changed.
    fn keep_parameter(&mut self, index: usize, dirty: LocalId) {
        let span = self.span;
        let ty = self.declared_type(index);
        let bits = self.parameter_bits(index);
        let (word, shift) = bit_position(index);
        let word = self.changed[word];
        let passed = self.temporary(Type::Long);
        self.assign(
            passed,
            Rvalue::Bits(BitOperator::ShiftRight, self.copy(word), Self::count(shift)),
            span,
        );
        self.assign(
            passed,
            Rvalue::Bits(BitOperator::And, self.copy(passed), Self::int(3)),
            span,
        );
        let result = self.temporary(Type::Long);
        // A string is kept as another reference to it, which the slot owns: the body keeps
        // its own (D13 of `strings-as-objects`).
        let parameter = Place::local(LocalId((index + 1) as u32));
        let kept = if crate::stability::is_kept_by_share(&ty) {
            let share = self.temporary(ty.clone());
            self.assign(share, Rvalue::Share(parameter), span);
            Operand::Move(Place::local(share), span)
        } else {
            Operand::Copy(parameter, span)
        };
        // The slot's type as written, which its record names and fingerprints (`compose`,
        // "State Whose Type Changed Is Reset").
        let slot_type = crate::restart::written_argument(&self.body, index).unwrap_or(&ty);
        let composer = self.composer();
        self.operation(
            ComposerOperation::Keep(slot_type.clone()),
            vec![composer, kept, self.copy(passed)],
            vec![Type::Long, ty, Type::Long],
            Place::local(result),
            span,
        );
        self.assign(
            bits,
            Rvalue::Bits(BitOperator::And, self.copy(result), Self::int(3)),
            span,
        );
        self.assign(
            dirty,
            Rvalue::Bits(BitOperator::Or, self.copy(dirty), self.copy(result)),
            span,
        );
    }

    /// The end of a skippable body: its restart group ended with its restart function.
    fn skippable_end(&mut self, end: BlockId, ret: BlockId) {
        let span = self.span;
        let restart = self.appended.reserve();
        let restart_body = crate::restart::restart_body(
            &self.file.bodies[self.id],
            self.id,
            &self.body,
            self.declared,
            span,
        );
        self.appended.fill(restart, restart_body);
        self.current = end;
        let function = self.temporary(word_function());
        self.assign(
            function,
            Rvalue::Closure {
                body: restart,
                captures: Vec::new(),
            },
            span,
        );
        let composer = self.composer();
        let unit = self.unit();
        self.operation(
            ComposerOperation::EndRestartGroup,
            vec![composer, Operand::Move(Place::local(function), span)],
            vec![Type::Long, word_function()],
            unit,
            span,
        );
        self.goto(ret, span);
    }
}

/// A call of a compose intrinsic, taken apart.
struct IntrinsicCall {
    builtin: BuiltinFunction,
    arguments: Vec<Operand>,
    parameters: Vec<Type>,
    type_arguments: Vec<Type>,
    destination: Place,
    target: Option<BlockId>,
    span: Span,
}

/// Whether `place` of `body` is reached through a `var` field, which any reference may write
/// (D10 of `mutable-fields-through-references`).
fn crosses_var_field(body: &Body, types: &TypeTable, place: &Place) -> bool {
    let Some(mut ty) = body.locals.get(place.local).map(|local| local.ty.clone()) else {
        return false;
    };
    for projection in &place.projections {
        if let (Projection::Field(index), Type::Struct { id, .. }) = (projection, &ty) {
            if types
                .struct_fields(id)
                .and_then(|fields| fields.get(*index))
                .is_some_and(|(_, is_var, _)| *is_var)
            {
                return true;
            }
        }
        match prism_mir::projection_type(&ty, *projection, types) {
            Some(next) => ty = next,
            None => return false,
        }
    }
    false
}

/// Renumbers every local of `body` from `first` on by `by`, in its blocks: places, operands,
/// indices, storage markers, destructurings and captures. Linear in the body.
pub(crate) fn renumber_locals(body: &mut Body, first: usize, by: usize) {
    let shift = |local: &mut LocalId| {
        if local.index() >= first {
            *local = LocalId((local.index() + by) as u32);
        }
    };
    fn place(place: &mut Place, shift: &impl Fn(&mut LocalId)) {
        shift(&mut place.local);
    }
    fn operand(operand: &mut Operand, shift: &impl Fn(&mut LocalId)) {
        match operand {
            Operand::Copy(p, _) | Operand::Move(p, _) => place(p, shift),
            Operand::Constant(_) => {}
        }
    }
    for (_, block) in body.blocks.iter_mut() {
        for statement in &mut block.statements {
            match &mut statement.kind {
                StatementKind::Assign(target, rvalue) => {
                    place(target, &shift);
                    match rvalue.as_mut() {
                        Rvalue::Use(o)
                        | Rvalue::Unary(_, o)
                        | Rvalue::Convert(o)
                        | Rvalue::Box(o)
                        | Rvalue::Unbox(o)
                        | Rvalue::UnboxOrNull(o)
                        | Rvalue::IsType(o, _)
                        | Rvalue::WrapNullable(o)
                        | Rvalue::Subtype(o)
                        | Rvalue::Keep(o) => operand(o, &shift),
                        Rvalue::Binary(_, a, b) | Rvalue::Bits(_, a, b) => {
                            operand(a, &shift);
                            operand(b, &shift);
                        }
                        Rvalue::Borrow { place: p, .. }
                        | Rvalue::Discriminant(p)
                        | Rvalue::Share(p)
                        | Rvalue::ErrorMatches(p, _)
                        | Rvalue::ErrorIsFatal(p)
                        | Rvalue::TakeNullable(p) => place(p, &shift),
                        Rvalue::TryResult | Rvalue::CaughtError => {}
                        Rvalue::Aggregate(_, operands) => {
                            operands.iter_mut().for_each(|o| operand(o, &shift))
                        }
                        Rvalue::Closure { captures, .. } => {
                            for capture in captures {
                                match capture {
                                    Capture::Borrowed(p) | Capture::Pointer(p) => place(p, &shift),
                                    Capture::Owned(o) => operand(o, &shift),
                                }
                            }
                        }
                        Rvalue::Template(parts) => {
                            for part in parts {
                                if let prism_mir::TemplatePart::Value(o) = part {
                                    operand(o, &shift);
                                }
                            }
                        }
                    }
                }
                StatementKind::StorageLive(local) | StatementKind::StorageDead(local) => {
                    shift(local)
                }
                StatementKind::Read(p)
                | StatementKind::KeepShare(p)
                | StatementKind::CheckInitialized { place: p, .. } => place(p, &shift),
                StatementKind::Destructure { source, parts, .. } => {
                    shift(source);
                    for (_, target) in parts {
                        shift(target);
                    }
                }
                StatementKind::GroupStart(_) | StatementKind::GroupEnd(_) => {}
                StatementKind::BeginAccess {
                    place: p,
                    record,
                    holder,
                    ..
                } => {
                    place(p, &shift);
                    shift(record);
                    if let Some(holder) = holder {
                        shift(holder);
                    }
                }
                StatementKind::AccessDepth { record, holder } => {
                    shift(record);
                    if let Some(holder) = holder {
                        shift(holder);
                    }
                }
                StatementKind::EndAccesses { start, end, .. } => {
                    shift(start);
                    if let Some(end) = end {
                        shift(end);
                    }
                }
                StatementKind::WriteOut { value, .. } => operand(value, &shift),
            }
        }
        match &mut block.terminator.kind {
            TerminatorKind::SwitchInt { value, .. } => operand(value, &shift),
            TerminatorKind::Call {
                callee,
                arguments,
                destination,
                ..
            } => {
                if let Callee::Value(p, _) = callee {
                    place(p, &shift);
                }
                arguments.iter_mut().for_each(|o| operand(o, &shift));
                place(destination, &shift);
            }
            TerminatorKind::ProtectedCall {
                captures,
                result_slot,
                return_slot,
                ..
            } => {
                for capture in captures {
                    place(capture, &shift);
                }
                if let Some(slot) = result_slot {
                    shift(slot);
                }
                if let Some(slot) = return_slot {
                    shift(slot);
                }
            }
            TerminatorKind::Drop { place: p, .. } => place(p, &shift),
            TerminatorKind::Remembered {
                composer,
                destination,
                ..
            } => {
                operand(composer, &shift);
                place(destination, &shift);
            }
            TerminatorKind::Goto(_) | TerminatorKind::Return | TerminatorKind::Unreachable => {}
        }
    }
}
