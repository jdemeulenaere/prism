//! Instances of generic bodies: substitution over elaborated MIR (D6 of `monomorphization`).
//!
//! [`instantiate`] copies a generic body with its type arguments substituted for its type
//! parameters in every local, aggregate, `null` constant and call type argument. A call of a
//! generic keeps its callee's declared parameter types, which mention the callee's own
//! parameters; the call's now concrete type arguments are substituted into them where an
//! operand's type is needed. The parameter types of any other call (a built-in's, such as
//! `clone()`'s `&T`, or a function value's) mention the body's own parameters, and are
//! substituted. A
//! drop whose type no longer needs one becomes a jump. Where a type parameter `T` has a nullable
//! argument `U?`, `T?` is `U?` itself (D4 of `generics`), so the body is **flattened**: wrapping a
//! `T` into a `T?` becomes a plain use, and the payload of a `T?` place is the place itself. Only
//! a type parameter can become nullable by substitution, and a nullable is formed only by `?`
//! around a type, so no other construct flattens. The instance is never borrow-checked again:
//! the polymorphic check is exact for every instantiation (D7 of `generics`). One pass over the
//! body.

use crate::mir::{
    AggregateKind, BasicBlock, BlockId, Body, Callee, Capture, Constant, LocalId, Operand, Place,
    Projection, Rvalue, Statement, StatementKind, TemplatePart, Terminator, TerminatorKind,
};
use crate::types::{needs_drop, projection_type};
use prism_typed_tree::{Arena, ArenaId, BuiltinFunction, Type, TypeTable};

/// The instance of the generic `body` for `type_arguments`, one per type parameter of the body,
/// over `types`, a table holding the definitions of the body's types and of its arguments'.
pub fn instantiate(body: &Body, type_arguments: &[Type], types: &TypeTable) -> Body {
    let instance = Instance {
        body,
        arguments: type_arguments,
        types,
    };
    let mut result = body.clone();
    for (_, local) in result.locals.iter_mut() {
        local.ty = local.ty.substitute(type_arguments);
    }
    if let Some(ty) = &mut result.try_result_type {
        *ty = ty.substitute(type_arguments);
    }
    if let Some(ty) = &mut result.try_return_type {
        *ty = ty.substitute(type_arguments);
    }
    if let Some(written) = &mut result.written_signature {
        let is_closure = result.owner.is_closure();
        for (index, ty) in written.iter_mut().enumerate() {
            if is_closure && index == 0 && matches!(ty, Type::Fn { .. }) {
                *ty = substitute_written_closure_type(ty, type_arguments);
            } else {
                *ty = ty.map_parameters(&|parameter| {
                    if parameter.is_class_parameter() || parameter.is_star() {
                        None
                    } else {
                        type_arguments.get(parameter.index as usize).cloned()
                    }
                });
            }
        }
    }
    let blocks: Vec<BasicBlock> = body
        .blocks
        .iter()
        .map(|(_, block)| BasicBlock {
            statements: block
                .statements
                .iter()
                .map(|statement| Statement {
                    kind: instance.statement(&statement.kind),
                    span: statement.span,
                })
                .collect(),
            terminator: Terminator {
                kind: instance.terminator(&block.terminator.kind, &result),
                span: block.terminator.span,
            },
        })
        .collect();
    for ((_, block), instantiated) in result.blocks.iter_mut().zip(blocks) {
        *block = instantiated;
    }
    result.type_parameters = Vec::new();
    result.type_arguments = type_arguments.to_vec();
    if type_arguments.iter().any(mentions_nothing) {
        normalize_nothing(&mut result, types);
    }
    result
}

struct Instance<'a> {
    /// The polymorphic body.
    body: &'a Body,
    arguments: &'a [Type],
    types: &'a TypeTable,
}

impl Instance<'_> {
    fn substitute(&self, ty: &Type) -> Type {
        ty.substitute(self.arguments)
    }

    /// Whether the polymorphic type `ty` is a type parameter whose argument is nullable, so that
    /// `ty?` flattens to the argument.
    fn flattens(&self, ty: &Type) -> bool {
        match ty {
            Type::Parameter(parameter) => matches!(
                self.arguments.get(parameter.index as usize),
                Some(Type::Nullable(_))
            ),
            _ => false,
        }
    }

    /// `place` with the payload projections of flattened nullables removed.
    fn place(&self, place: &Place) -> Place {
        if place.projections.is_empty() {
            return place.clone();
        }
        let mut ty = self
            .body
            .locals
            .get(place.local)
            .map(|local| local.ty.clone());
        let mut projections = Vec::with_capacity(place.projections.len());
        for projection in &place.projections {
            let next = ty
                .as_ref()
                .and_then(|base| projection_type(base, *projection, self.types));
            let flattened = *projection == Projection::Payload
                && matches!(&ty, Some(Type::Nullable(inner)) if self.flattens(inner));
            if !flattened {
                projections.push(*projection);
            }
            ty = next;
        }
        Place {
            local: place.local,
            projections,
        }
    }

    fn operand(&self, operand: &Operand) -> Operand {
        match operand {
            Operand::Copy(place, span) => Operand::Copy(self.place(place), *span),
            Operand::Move(place, span) => Operand::Move(self.place(place), *span),
            Operand::Constant(Constant::Null(ty)) => {
                Operand::Constant(Constant::Null(self.substitute(ty)))
            }
            Operand::Constant(constant) => Operand::Constant(constant.clone()),
        }
    }

    /// The polymorphic type of `operand`, if it reads a place.
    fn polymorphic_type(&self, operand: &Operand) -> Option<Type> {
        operand.place()?.try_ty(self.body, self.types)
    }

    fn rvalue(&self, rvalue: &Rvalue) -> Rvalue {
        match rvalue {
            Rvalue::Use(operand) => Rvalue::Use(self.operand(operand)),
            Rvalue::Borrow {
                mutable,
                origin,
                place,
            } => Rvalue::Borrow {
                mutable: *mutable,
                origin: *origin,
                place: self.place(place),
            },
            Rvalue::Binary(operator, left, right) => {
                Rvalue::Binary(*operator, self.operand(left), self.operand(right))
            }
            Rvalue::Bits(operator, left, right) => {
                Rvalue::Bits(*operator, self.operand(left), self.operand(right))
            }
            Rvalue::Unary(operator, operand) => Rvalue::Unary(*operator, self.operand(operand)),
            Rvalue::Convert(operand) => Rvalue::Convert(self.operand(operand)),
            Rvalue::Keep(operand) => Rvalue::Keep(self.operand(operand)),
            Rvalue::Discriminant(place) => Rvalue::Discriminant(self.place(place)),
            // A word type parameter is shared where its argument is (D10 of
            // `generic-classes`), and copied where its argument is `Copy`.
            Rvalue::Share(place) => {
                let copied = place
                    .try_ty(self.body, self.types)
                    .map(|ty| self.substitute(&ty))
                    .is_some_and(|ty| self.types.is_copy(&ty));
                if copied {
                    Rvalue::Use(Operand::Copy(self.place(place), prism_ast::Span::dummy()))
                } else {
                    Rvalue::Share(self.place(place))
                }
            }
            Rvalue::Aggregate(kind, operands) => Rvalue::Aggregate(
                match kind {
                    AggregateKind::Struct { id, arguments } => AggregateKind::Struct {
                        id: id.clone(),
                        arguments: arguments.iter().map(|ty| self.substitute(ty)).collect(),
                    },
                    AggregateKind::Variant {
                        enum_id,
                        index,
                        arguments,
                    } => AggregateKind::Variant {
                        enum_id: enum_id.clone(),
                        index: *index,
                        arguments: arguments.iter().map(|ty| self.substitute(ty)).collect(),
                    },
                },
                operands
                    .iter()
                    .map(|operand| self.operand(operand))
                    .collect(),
            ),
            Rvalue::WrapNullable(operand) => {
                // Wrapping a `T` whose argument is nullable is the value itself.
                let flattens = self
                    .polymorphic_type(operand)
                    .is_some_and(|ty| self.flattens(&ty));
                if flattens {
                    Rvalue::Use(self.operand(operand))
                } else {
                    Rvalue::WrapNullable(self.operand(operand))
                }
            }
            Rvalue::Subtype(operand) => Rvalue::Subtype(self.operand(operand)),
            Rvalue::Box(operand) => Rvalue::Box(self.operand(operand)),
            Rvalue::Unbox(operand) => Rvalue::Unbox(self.operand(operand)),
            Rvalue::UnboxOrNull(operand) => Rvalue::UnboxOrNull(self.operand(operand)),
            // The tested type has the instance's type arguments (D8 of `uniform-words`).
            Rvalue::IsType(operand, ty) => {
                Rvalue::IsType(self.operand(operand), self.substitute(ty))
            }
            Rvalue::Closure { body, captures } => Rvalue::Closure {
                body: *body,
                captures: captures
                    .iter()
                    .map(|capture| match capture {
                        Capture::Borrowed(place) => Capture::Borrowed(self.place(place)),
                        Capture::Owned(operand) => Capture::Owned(self.operand(operand)),
                        Capture::Pointer(place) => Capture::Pointer(self.place(place)),
                    })
                    .collect(),
            },
            Rvalue::Template(parts) => Rvalue::Template(
                parts
                    .iter()
                    .map(|part| match part {
                        TemplatePart::Text(text) => TemplatePart::Text(text.clone()),
                        TemplatePart::Value(operand) => TemplatePart::Value(self.operand(operand)),
                    })
                    .collect(),
            ),
            Rvalue::TryResult => Rvalue::TryResult,
            Rvalue::CaughtError => Rvalue::CaughtError,
            Rvalue::ErrorMatches(place, class) => {
                Rvalue::ErrorMatches(self.place(place), class.clone())
            }
            Rvalue::ErrorIsFatal(place) => Rvalue::ErrorIsFatal(self.place(place)),
            Rvalue::TakeNullable(place) => Rvalue::TakeNullable(self.place(place)),
        }
    }

    fn statement(&self, statement: &StatementKind) -> StatementKind {
        match statement {
            StatementKind::Assign(place, rvalue) => {
                StatementKind::assign(self.place(place), self.rvalue(rvalue))
            }
            StatementKind::WriteOut { slot, value } => StatementKind::WriteOut {
                slot: *slot,
                value: self.operand(value),
            },
            StatementKind::Read(place) => StatementKind::Read(self.place(place)),
            StatementKind::KeepShare(place) => StatementKind::KeepShare(self.place(place)),
            StatementKind::CheckInitialized {
                place,
                property,
                class,
            } => StatementKind::CheckInitialized {
                place: self.place(place),
                property: property.clone(),
                class: class.clone(),
            },
            StatementKind::BeginAccess {
                place,
                exclusive,
                record,
                holder,
            } => StatementKind::BeginAccess {
                place: self.place(place),
                exclusive: *exclusive,
                record: *record,
                holder: *holder,
            },
            StatementKind::AccessDepth { .. }
            | StatementKind::EndAccesses { .. }
            | StatementKind::StorageLive(_)
            | StatementKind::StorageDead(_)
            | StatementKind::Destructure { .. }
            | StatementKind::GroupStart(_)
            | StatementKind::GroupEnd(_) => statement.clone(),
        }
    }

    /// The instance of a composer operation: its slot type substituted.
    fn operation(
        &self,
        operation: &crate::mir::ComposerOperation,
    ) -> crate::mir::ComposerOperation {
        use crate::mir::ComposerOperation as Operation;
        match operation {
            Operation::Changed(ty) => Operation::Changed(self.substitute(ty)),
            Operation::SetSlot(ty) => Operation::SetSlot(self.substitute(ty)),
            Operation::Keep(ty) => Operation::Keep(self.substitute(ty)),
            Operation::KeptParameter { index, ty } => Operation::KeptParameter {
                index: *index,
                ty: self.substitute(ty),
            },
            Operation::KeepValue(ty) => Operation::KeepValue(self.substitute(ty)),
            Operation::KeepShare(ty) => Operation::KeepShare(self.substitute(ty)),
            other => other.clone(),
        }
    }

    /// The instance of `terminator`, where `instance` holds the substituted locals.
    fn terminator(&self, terminator: &TerminatorKind, instance: &Body) -> TerminatorKind {
        match terminator {
            TerminatorKind::SwitchInt {
                value,
                targets,
                otherwise,
            } => TerminatorKind::SwitchInt {
                value: self.operand(value),
                targets: targets.clone(),
                otherwise: *otherwise,
            },
            TerminatorKind::Call {
                callee,
                arguments,
                parameters,
                parameter_kinds,
                inline_parameters,
                type_arguments,
                destination,
                target,
                is_compose,
                owned_parameters,
            } => TerminatorKind::Call {
                owned_parameters: *owned_parameters,
                parameter_kinds: parameter_kinds.clone(),
                inline_parameters: inline_parameters.clone(),
                callee: match callee {
                    Callee::Value(place, span) => Callee::Value(self.place(place), *span),
                    // A composed generic's slot types mention its type parameters (D21 of
                    // `compose-transform`).
                    Callee::Composer(operation) => Callee::Composer(self.operation(operation)),
                    other => other.clone(),
                },
                arguments: arguments
                    .iter()
                    .map(|operand| self.operand(operand))
                    .collect(),
                // A generic callee's declared types mention its own parameters, which the call's
                // type arguments stand for. Any other callee's parameter types (a built-in's or
                // a function value's) are the caller's own, so they are substituted.
                parameters: if type_arguments.is_empty() {
                    parameters.iter().map(|ty| self.substitute(ty)).collect()
                } else {
                    parameters.clone()
                },
                type_arguments: type_arguments
                    .iter()
                    .map(|ty| self.substitute(ty))
                    .collect(),
                destination: self.place(destination),
                target: *target,
                is_compose: *is_compose,
            },
            TerminatorKind::Drop { place, target } => {
                let place = self.place(place);
                let drops = place
                    .try_ty(instance, self.types)
                    .is_none_or(|ty| needs_drop(&ty, self.types));
                if drops {
                    TerminatorKind::Drop {
                        place,
                        target: *target,
                    }
                } else {
                    TerminatorKind::Goto(*target)
                }
            }
            TerminatorKind::Remembered {
                composer,
                slot_type,
                destination,
                found,
                missing,
            } => TerminatorKind::Remembered {
                composer: self.operand(composer),
                slot_type: self.substitute(slot_type),
                destination: self.place(destination),
                found: *found,
                missing: *missing,
            },
            TerminatorKind::ProtectedCall {
                body,
                captures,
                result_slot,
                return_slot,
                normal,
                exits,
                on_error,
            } => TerminatorKind::ProtectedCall {
                body: *body,
                captures: captures.iter().map(|place| self.place(place)).collect(),
                result_slot: *result_slot,
                return_slot: *return_slot,
                normal: *normal,
                exits: exits.clone(),
                on_error: *on_error,
            },
            TerminatorKind::Goto(_) | TerminatorKind::Return | TerminatorKind::Unreachable => {
                terminator.clone()
            }
        }
    }
}

/// Substitutes type arguments into a closure's written function type (`written_signature[0]`)
/// without forging an erased `Any` signature: a type argument that mentions `Type::Any` may have
/// been lowered from an interface (such as `Foo -> Any` or `List<String> -> Any`), so keeping its
/// `Type::Parameter` un-substituted prevents the closure's runtime descriptor from falsely
/// matching `is (Any) -> ...` or any unrelated interface.
fn substitute_written_closure_type(ty: &Type, arguments: &[Type]) -> Type {
    ty.map_parameters(&|parameter| {
        if parameter.is_class_parameter() || parameter.is_star() {
            return None;
        }
        let argument = arguments.get(parameter.index as usize)?;
        if mentions_any(argument) {
            None
        } else {
            Some(argument.clone())
        }
    })
}

fn mentions_any(ty: &Type) -> bool {
    match ty {
        Type::Any => true,
        Type::Reference { inner, .. }
        | Type::Nullable(inner)
        | Type::Heap(inner)
        | Type::Rc(inner) => mentions_any(inner),
        Type::Struct { arguments, .. }
        | Type::Enum { arguments, .. }
        | Type::Class { arguments, .. }
        | Type::Interface { arguments, .. } => arguments.iter().any(mentions_any),
        Type::Fn { params, ret, .. } => params.iter().any(mentions_any) || mentions_any(ret),
        _ => false,
    }
}

fn mentions_nothing(ty: &Type) -> bool {
    match ty {
        Type::Nothing => true,
        Type::Reference { inner, .. }
        | Type::Nullable(inner)
        | Type::Heap(inner)
        | Type::Rc(inner) => mentions_nothing(inner),
        Type::Struct { arguments, .. }
        | Type::Enum { arguments, .. }
        | Type::Class { arguments, .. }
        | Type::Interface { arguments, .. } => arguments.iter().any(mentions_nothing),
        Type::Fn { params, ret, .. } => {
            params.iter().any(mentions_nothing) || mentions_nothing(ret)
        }
        _ => false,
    }
}

/// Normalizes an instantiated body when a type argument mentions `Nothing` (e.g. `xs.map { throw
/// ... }`, `runIt { throw ... }`, `opt(c) { throw ... }`):
///
/// 1. Calls whose destination became `Nothing` now diverge (`target: None`), and any statement or
///    terminator that reads or writes an uninhabited `Nothing` value truncates its block to
///    `TerminatorKind::Unreachable`.
/// 2. `Remembered` terminators for a `Nothing` slot jump straight to `missing`.
/// 3. Blocks made unreachable by those divergences (such as boxing the `Nothing` result of a
///    diverging callback into `Any?`, or wrapping it into `Nothing?`) are pruned and the remaining
///    blocks are compacted so `MirFile::validate`, `counts`, and codegen see only valid MIR.
fn normalize_nothing(body: &mut Body, types: &TypeTable) {
    if body.blocks.is_empty() {
        return;
    }
    // A body taking a parameter of uninhabited type `Nothing` can never be entered at runtime.
    let uninhabited_parameter = (1..=body.argument_count).any(|index| {
        body.locals
            .get(LocalId(index as u32))
            .is_some_and(|local| local.ty == Type::Nothing)
    });
    if uninhabited_parameter {
        let span = body.blocks[BlockId(0)].terminator.span;
        let mut compacted = Arena::new();
        compacted.alloc(BasicBlock {
            statements: Vec::new(),
            terminator: Terminator {
                kind: TerminatorKind::Unreachable,
                span,
            },
        });
        body.blocks = compacted;
        body.requests_instances = false;
        return;
    }

    enum BlockEdit {
        Keep,
        TruncateUnreachable(usize),
        SetUnreachable,
        SetGoto(BlockId),
        ClearCallTarget,
    }

    let return_is_nothing = body
        .locals
        .get(LocalId::RETURN)
        .is_some_and(|local| local.ty == Type::Nothing);

    let edits: Vec<BlockEdit> = body
        .blocks
        .iter()
        .map(|(_, block)| {
            if let Some(cut) = block
                .statements
                .iter()
                .position(|stmt| statement_uses_nothing(&stmt.kind, body, types))
            {
                return BlockEdit::TruncateUnreachable(cut);
            }
            match &block.terminator.kind {
                TerminatorKind::Call {
                    callee,
                    arguments,
                    destination,
                    target,
                    ..
                } => {
                    let callee_is_nothing = matches!(
                        callee,
                        Callee::Value(place, _) if place_is_nothing(place, body, types)
                    );
                    let arg_is_nothing = arguments
                        .iter()
                        .any(|op| operand_is_nothing(op, body, types));
                    let dest_is_nothing = place_is_nothing(destination, body, types);
                    if callee_is_nothing
                        || arg_is_nothing
                        || (dest_is_nothing
                            && matches!(
                                callee,
                                Callee::Builtin(BuiltinFunction::Clone) | Callee::Composer(_)
                            ))
                    {
                        BlockEdit::SetUnreachable
                    } else if dest_is_nothing && target.is_some() {
                        BlockEdit::ClearCallTarget
                    } else {
                        BlockEdit::Keep
                    }
                }
                TerminatorKind::Remembered {
                    slot_type,
                    destination,
                    missing,
                    ..
                } if *slot_type == Type::Nothing || place_is_nothing(destination, body, types) => {
                    BlockEdit::SetGoto(*missing)
                }
                TerminatorKind::Return if return_is_nothing => BlockEdit::SetUnreachable,
                TerminatorKind::SwitchInt { value, .. }
                    if operand_is_nothing(value, body, types) =>
                {
                    BlockEdit::SetUnreachable
                }
                _ => BlockEdit::Keep,
            }
        })
        .collect();

    for ((_, block), edit) in body.blocks.iter_mut().zip(edits) {
        match edit {
            BlockEdit::Keep => {}
            BlockEdit::TruncateUnreachable(cut) => {
                block.statements.truncate(cut);
                block.terminator.kind = TerminatorKind::Unreachable;
            }
            BlockEdit::SetUnreachable => {
                block.terminator.kind = TerminatorKind::Unreachable;
            }
            BlockEdit::SetGoto(target) => {
                block.terminator.kind = TerminatorKind::Goto(target);
            }
            BlockEdit::ClearCallTarget => {
                if let TerminatorKind::Call { target, .. } = &mut block.terminator.kind {
                    *target = None;
                }
            }
        }
    }

    // Prune blocks made unreachable so invalid dead uses of `Nothing` (such as boxing `Nothing`
    // after a diverging callback) are removed before validation and codegen.
    let count = body.blocks.len();
    let mut reachable = vec![false; count];
    let mut worklist = vec![BlockId(0)];
    reachable[0] = true;
    while let Some(id) = worklist.pop() {
        for next in body.blocks[id].terminator.kind.successors() {
            if !reachable[next.index()] {
                reachable[next.index()] = true;
                worklist.push(next);
            }
        }
    }
    if !reachable.iter().all(|&seen| seen) {
        let mut remap: Vec<Option<BlockId>> = vec![None; count];
        let mut next_id = 0u32;
        for (index, &seen) in reachable.iter().enumerate() {
            if seen {
                remap[index] = Some(BlockId(next_id));
                next_id += 1;
            }
        }
        let mut compacted = Arena::new();
        for (id, block) in body.blocks.iter() {
            if !reachable[id.index()] {
                continue;
            }
            let mut block = block.clone();
            for successor in block.terminator.kind.successors_mut() {
                *successor =
                    remap[successor.index()].expect("successor of reachable block is reachable");
            }
            compacted.alloc(block);
        }
        body.blocks = compacted;
    }
    body.requests_instances = body.scan_requests_instances();
}

fn place_is_nothing(place: &Place, body: &Body, types: &TypeTable) -> bool {
    place.try_ty(body, types) == Some(Type::Nothing)
}

fn operand_is_nothing(operand: &Operand, body: &Body, types: &TypeTable) -> bool {
    operand.try_ty(body, types) == Some(Type::Nothing)
}

fn rvalue_uses_nothing(rvalue: &Rvalue, body: &Body, types: &TypeTable) -> bool {
    match rvalue {
        Rvalue::Use(op)
        | Rvalue::Unary(_, op)
        | Rvalue::Convert(op)
        | Rvalue::Keep(op)
        | Rvalue::WrapNullable(op)
        | Rvalue::Subtype(op)
        | Rvalue::Box(op)
        | Rvalue::Unbox(op)
        | Rvalue::UnboxOrNull(op)
        | Rvalue::IsType(op, _) => operand_is_nothing(op, body, types),
        Rvalue::Binary(_, left, right) | Rvalue::Bits(_, left, right) => {
            operand_is_nothing(left, body, types) || operand_is_nothing(right, body, types)
        }
        Rvalue::Borrow { place, .. } | Rvalue::Discriminant(place) | Rvalue::Share(place) => {
            place_is_nothing(place, body, types)
        }
        Rvalue::Aggregate(_, operands) => operands
            .iter()
            .any(|op| operand_is_nothing(op, body, types)),
        Rvalue::Closure { captures, .. } => captures.iter().any(|capture| match capture {
            Capture::Borrowed(place) | Capture::Pointer(place) => {
                place_is_nothing(place, body, types)
            }
            Capture::Owned(op) => operand_is_nothing(op, body, types),
        }),
        Rvalue::Template(parts) => parts.iter().any(
            |part| matches!(part, TemplatePart::Value(op) if operand_is_nothing(op, body, types)),
        ),
        Rvalue::TryResult | Rvalue::CaughtError => false,
        Rvalue::ErrorMatches(place, _)
        | Rvalue::ErrorIsFatal(place)
        | Rvalue::TakeNullable(place) => place_is_nothing(place, body, types),
    }
}

fn statement_uses_nothing(statement: &StatementKind, body: &Body, types: &TypeTable) -> bool {
    match statement {
        StatementKind::Assign(place, rvalue) => {
            place_is_nothing(place, body, types) || rvalue_uses_nothing(rvalue, body, types)
        }
        StatementKind::WriteOut { value, .. } => operand_is_nothing(value, body, types),
        StatementKind::Read(place)
        | StatementKind::KeepShare(place)
        | StatementKind::CheckInitialized { place, .. }
        | StatementKind::BeginAccess { place, .. } => place_is_nothing(place, body, types),
        StatementKind::Destructure { source, parts, .. } => {
            body.locals
                .get(*source)
                .is_some_and(|local| local.ty == Type::Nothing)
                || parts.iter().any(|(_, target)| {
                    body.locals
                        .get(*target)
                        .is_some_and(|local| local.ty == Type::Nothing)
                })
        }
        StatementKind::StorageLive(_)
        | StatementKind::StorageDead(_)
        | StatementKind::AccessDepth { .. }
        | StatementKind::EndAccesses { .. }
        | StatementKind::GroupStart(_)
        | StatementKind::GroupEnd(_) => false,
    }
}
