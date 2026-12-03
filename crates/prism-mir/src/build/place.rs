//! Places, operands, straight-line expressions and statements (D5, D6 and D7 of
//! `mir-lowering`).

use super::{Builder, Preallocated};
use crate::mir::{
    AggregateKind, Callee, Constant, LocalDeclaration, LocalId, LocalKind, Operand, Place,
    Projection, Rvalue, StatementKind,
};
use prism_ast::{Literal, Span};
use prism_typed_tree::{
    Argument, BuiltinFunction, CoercionKind, ConstructKind, ExpressionId, ExpressionKind,
    ForIteration, NominalId, StatementId, StatementKind as TreeStatementKind, TemplatePart, Type,
};

impl Builder<'_> {
    /// Lowers the expression `id` into `destination`, or for its effects only when its value is
    /// discarded (`None`). A discarded value that needs a drop is held in a temporary of the
    /// innermost scope, which drops it.
    pub(super) fn expression_into(&mut self, destination: Option<&Place>, id: ExpressionId) {
        if self.current.is_none() {
            return;
        }
        let expression = self.expression(id);
        let span = expression.span;
        let ty = expression.ty.clone();
        if destination.is_some()
            && matches!(
                expression.kind,
                ExpressionKind::If { .. }
                    | ExpressionKind::When { .. }
                    | ExpressionKind::Elvis { .. }
                    | ExpressionKind::Block { .. }
            )
        {
            self.preallocate_extended_temporaries(id);
        }
        match &expression.kind {
            ExpressionKind::Error { .. } => {
                panic!("internal error: an error node in a tree without type errors")
            }
            ExpressionKind::Literal(literal) => {
                if let Some(destination) = destination {
                    let constant = Self::constant(literal, &ty);
                    self.assign(
                        destination.clone(),
                        Rvalue::Use(Operand::Constant(constant)),
                        span,
                    );
                }
            }
            ExpressionKind::PropertyDescriptor { module, id, name } => {
                if let Some(destination) = destination {
                    self.assign(
                        destination.clone(),
                        Rvalue::Use(Operand::Constant(Constant::KProperty {
                            module: module.clone(),
                            id: *id,
                            name: name.clone(),
                        })),
                        span,
                    );
                }
            }
            ExpressionKind::FunctionReference(_) | ExpressionKind::VariantConstructor { .. } => {
                self.lower_adapter(destination, id, id, &ty, span)
            }
            kind if kind.is_place() => {
                if let Some(destination) = destination {
                    if self.is_copy(&ty) {
                        if let Some(operand) = self.borrowed_cast_read(id, &ty, span) {
                            self.assign(destination.clone(), Rvalue::Use(operand), span);
                            return;
                        }
                    }
                }
                let place = self.place(id);
                match destination {
                    None => self.push_statement(StatementKind::Read(place), span),
                    Some(destination) => {
                        if !self.is_copy(&ty) {
                            panic!(
                                "internal error: a {} place read in place is used as a value",
                                ty
                            );
                        }
                        let operand = Operand::Copy(place, span);
                        self.assign(destination.clone(), Rvalue::Use(operand), span);
                    }
                }
            }
            ExpressionKind::Move { .. } | ExpressionKind::Copy { .. } => {
                let operand = self.operand(id);
                let destination = self.destination_or_temporary(destination, &ty, span);
                self.assign(destination, Rvalue::Use(operand), span);
            }
            // Another reference to the object the place refers to (D3 of `classes`).
            ExpressionKind::Share { place } => {
                let place = self.place(*place);
                let destination = self.destination_or_temporary(destination, &ty, span);
                self.share_into(destination, place, span);
            }
            ExpressionKind::WeakMake { value } => {
                let value = *value;
                let destination = self.destination_or_temporary(destination, &ty, span);
                if matches!(
                    self.expression(value).kind,
                    ExpressionKind::Literal(prism_ast::Literal::Null)
                ) {
                    self.assign(
                        destination,
                        Rvalue::Use(Operand::Constant(Constant::Null(ty))),
                        span,
                    );
                } else {
                    let place = self.place(value);
                    self.assign(destination, Rvalue::WeakMake(place), span);
                }
            }
            ExpressionKind::WeakRead { storage } => {
                let place = self.place(*storage);
                let destination = self.destination_or_temporary(destination, &ty, span);
                self.assign(destination, Rvalue::WeakRead(place), span);
            }
            ExpressionKind::Borrow {
                mutable,
                origin,
                place,
            } => {
                let (mutable, origin, place) = (*mutable, (*origin).into(), *place);
                let place = self.place(place);
                let destination = self.destination_or_temporary(destination, &ty, span);
                let rvalue = Rvalue::Borrow {
                    mutable,
                    origin,
                    place,
                };
                // A borrow initializing a binding holds its accesses for the binding's block
                // (D3 of `mutable-fields-through-references`).
                self.pending_access_scope = self.extended_accesses.remove(&id);
                self.assign(destination, rvalue, span);
                self.pending_access_scope = None;
            }
            ExpressionKind::Coerce { value, kind } => {
                self.lower_coercion(destination, id, *value, *kind, &ty, span)
            }
            // A type test reads the word through a shared borrow; a negated one is the test
            // followed by a negation (D8 of `uniform-words`).
            ExpressionKind::TypeTest {
                value,
                target,
                negated,
            } => {
                let (target, negated) = (target.clone(), *negated);
                let operand = self.word_operand(*value);
                let destination = self.destination_or_temporary(destination, &ty, span);
                if negated {
                    let test = self.new_temporary(Type::Bool, span);
                    self.assign(Place::local(test), Rvalue::IsType(operand, target), span);
                    let tested = Operand::Move(Place::local(test), span);
                    let negation = Rvalue::Unary(prism_typed_tree::UnaryOperator::Not, tested);
                    self.assign(destination, negation, span);
                } else {
                    self.assign(destination, Rvalue::IsType(operand, target), span);
                }
            }
            ExpressionKind::Construct {
                kind,
                fields,
                evaluation_order,
            } => {
                // A construction leaving fields out calls their generators after its written
                // values (D2 of `struct-field-defaults`).
                if let (ConstructKind::Struct(structure), true) = (
                    kind,
                    fields
                        .iter()
                        .any(|field| matches!(field.value, Argument::Default(_))),
                ) {
                    let (structure, fields) = (structure.clone(), fields.clone());
                    let order = evaluation_order.clone();
                    self.lower_construction_with_defaults(
                        destination,
                        &structure,
                        &fields,
                        &order,
                        &ty,
                        span,
                    );
                    return;
                }
                let mut order: Vec<usize> = evaluation_order.clone();
                order.extend((0..fields.len()).filter(|index| !evaluation_order.contains(index)));
                let values: Vec<ExpressionId> = order
                    .iter()
                    .map(|&index| match fields[index].value {
                        Argument::Written(value) => value,
                        Argument::Default(_) => {
                            panic!("internal error: a payload left out of a construction")
                        }
                    })
                    .collect();
                let mut operands: Vec<Option<Operand>> = vec![None; fields.len()];
                for (index, operand) in order.into_iter().zip(self.ordered_operands(&values)) {
                    operands[index] = Some(operand);
                }
                // The construction's type gives a generic type's arguments.
                let arguments = match &ty {
                    Type::Struct { arguments, .. } | Type::Enum { arguments, .. } => {
                        arguments.clone()
                    }
                    _ => Vec::new(),
                };
                // An entry of an enum class is its ordinal (D9 of `data-enum-sealed`).
                if let (Type::EnumClass(enum_id), ConstructKind::Variant { index, .. }) =
                    (&ty, kind)
                {
                    let destination = self.destination_or_temporary(destination, &ty, span);
                    let entry = Constant::Entry {
                        enum_id: enum_id.clone(),
                        ordinal: *index as u32,
                    };
                    self.assign(destination, Rvalue::Use(Operand::Constant(entry)), span);
                    return;
                }
                let kind = match kind {
                    ConstructKind::Struct(id) => AggregateKind::Struct {
                        id: id.clone(),
                        arguments,
                    },
                    ConstructKind::Variant { enum_id, index, .. } => AggregateKind::Variant {
                        enum_id: enum_id.clone(),
                        index: *index,
                        arguments,
                    },
                };
                let operands = operands.into_iter().flatten().collect();
                let destination = self.destination_or_temporary(destination, &ty, span);
                self.assign(destination, Rvalue::Aggregate(kind, operands), span);
            }
            ExpressionKind::Range {
                start,
                end,
                end_inclusive,
            } => {
                let mut bounds = self.ordered_operands(&[*start, *end]).into_iter();
                let (start, end) = (bounds.next().unwrap(), bounds.next().unwrap());
                let end_inclusive = Operand::Constant(Constant::Bool(*end_inclusive));
                let destination = self.destination_or_temporary(destination, &ty, span);
                let rvalue = Rvalue::Aggregate(
                    AggregateKind::plain_struct(NominalId::builtin_range()),
                    vec![start, end, end_inclusive],
                );
                self.assign(destination, rvalue, span);
            }
            ExpressionKind::Binary {
                operator,
                left,
                right,
            } => {
                let (operator, left, right) = (*operator, *left, *right);
                self.lower_binary(destination, operator, left, right, &ty, span);
            }
            ExpressionKind::Template { parts } => self.lower_template(destination, parts, span),
            ExpressionKind::Unary { operator, operand } => {
                let operator = *operator;
                let operand = self.operand(*operand);
                let destination = self.destination_or_temporary(destination, &ty, span);
                self.assign(destination, Rvalue::Unary(operator, operand), span);
            }
            ExpressionKind::Block {
                statements,
                tail,
                close_brace,
            } => self.lower_block(destination, statements, *tail, *close_brace, span),
            ExpressionKind::Return { value } => self.lower_return(*value, span),
            ExpressionKind::Throw { value } => self.lower_throw(*value, span),
            ExpressionKind::Call(call) => {
                // A call initializing a binding holds what its callee leaves held for the
                // binding's block (D5 of `mutable-fields-through-references`).
                let access_scope = self.extended_accesses.remove(&id);
                self.lower_call(destination, call, &ty, access_scope, span)
            }
            ExpressionKind::SafeNavigation { chain, .. } => {
                self.lower_chain(destination, *chain, &ty, false, span)
            }
            ExpressionKind::Logical {
                operator,
                left,
                right,
            } => self.lower_logical(destination, *operator, *left, *right, span),
            ExpressionKind::Elvis { nullable, fallback } => {
                self.lower_elvis(destination, *nullable, *fallback, &ty, span)
            }
            ExpressionKind::If {
                condition,
                then_branch,
                else_branch,
            } => self.lower_if(destination, *condition, *then_branch, *else_branch, span),
            ExpressionKind::When {
                subject,
                branches,
                exhaustive,
            } => self.lower_when(destination, *subject, branches, *exhaustive, &ty, span),
            ExpressionKind::Try {
                body,
                catches,
                finally,
            } => self.lower_try(destination, *body, catches, *finally, &ty, span),
            ExpressionKind::Break { target } => self.lower_break(*target, span),
            ExpressionKind::Continue { target } => self.lower_continue(*target, span),
            ExpressionKind::Closure { .. } => {
                // A closure initializing a binding holds its captures' accesses for the
                // binding's block (D3 of `mutable-fields-through-references`).
                self.pending_access_scope = self.extended_accesses.remove(&id);
                self.lower_closure(destination, id);
                self.pending_access_scope = None;
            }
            ExpressionKind::Local(_)
            | ExpressionKind::TopLevelValue(_)
            | ExpressionKind::Field { .. }
            | ExpressionKind::Deref { .. }
            | ExpressionKind::NonNullPayload { .. }
            | ExpressionKind::SmartCast { .. }
            | ExpressionKind::PropertyPayload { .. }
            | ExpressionKind::Temporary { .. } => unreachable!("places are handled above"),
        }
    }

    /// `destination`, or a new temporary of type `ty` for a discarded value.
    pub(super) fn destination_or_temporary(
        &mut self,
        destination: Option<&Place>,
        ty: &Type,
        span: Span,
    ) -> Place {
        match destination {
            Some(destination) => destination.clone(),
            None => Place::local(self.new_temporary(ty.clone(), span)),
        }
    }

    /// The place of the expression `id`: a place node's MIR place (D5), or for any other value a
    /// temporary of the innermost scope holding it.
    pub(super) fn place(&mut self, id: ExpressionId) -> Place {
        let expression = self.expression(id);
        let span = expression.span;
        let ty = expression.ty.clone();
        match &expression.kind {
            ExpressionKind::Local(binding) => match self.bindings.get(binding) {
                Some(place) => place.clone(),
                None => panic!("internal error: binding {} has no MIR place", binding),
            },
            ExpressionKind::TopLevelValue(path) => {
                let reference = Type::Reference {
                    mutable: false,
                    inner: Box::new(ty),
                };
                let pointer = self.new_temporary(reference, span);
                let constant = Constant::TopLevelValue(path.clone());
                self.assign(
                    Place::local(pointer),
                    Rvalue::Use(Operand::Constant(constant)),
                    span,
                );
                Self::deref(Place::local(pointer))
            }
            ExpressionKind::Field { .. }
            | ExpressionKind::Deref { .. }
            | ExpressionKind::SmartCast { .. }
            | ExpressionKind::PropertyPayload { .. } => self.chain_place(id),
            ExpressionKind::NonNullPayload { nullable } => self.lower_payload(*nullable, span),
            ExpressionKind::Temporary { value } => {
                let value = *value;
                match self.preallocated.get(&id).cloned() {
                    Some(Preallocated::Local(local)) => {
                        self.expression_into(Some(&Place::local(local)), value);
                        Place::local(local)
                    }
                    Some(Preallocated::Slot(slot)) => self.fill_slot(slot, value, &ty, span),
                    None => {
                        let local = self.new_temporary(ty, span);
                        self.expression_into(Some(&Place::local(local)), value);
                        Place::local(local)
                    }
                }
            }
            ExpressionKind::Error { .. } => {
                panic!("internal error: an error node in a tree without type errors")
            }
            _ => {
                let local_ty = if ty.is_function_value() && ty.mentions_class() {
                    ty.lowered_classes()
                } else {
                    ty
                };
                let local = self.new_temporary(local_ty, span);
                self.expression_into(Some(&Place::local(local)), id);
                Place::local(local)
            }
        }
    }

    /// The place of the chain of fields and dereferences topped by `id`, lowered in one walk: its
    /// bottom's place projected by each step, or, for a binding a closure captures paths of, the
    /// captured prefix's capture local projected by the rest (D7 of `path-captures`).
    fn chain_place(&mut self, id: ExpressionId) -> Place {
        let mut projections = Vec::new();
        let mut current = id;
        loop {
            match &self.expression(current).kind {
                ExpressionKind::Field { base, index, .. } => {
                    projections.push(Projection::Field(*index));
                    current = *base;
                }
                ExpressionKind::Deref { pointer } => {
                    projections.push(Projection::Deref);
                    current = *pointer;
                }
                // The payload of the nullable place, with no test: the checker proved it is
                // there (D3 of `smart-casts`).
                ExpressionKind::SmartCast { place } => {
                    projections.push(Projection::Payload);
                    current = *place;
                }
                // The payload of a property's storage, which the initialization pass proved
                // is there (D13 of `classes`).
                ExpressionKind::PropertyPayload {
                    storage,
                    checked: false,
                } => {
                    if self.expression(*storage).ty != self.expression(current).ty {
                        projections.push(Projection::Payload);
                    }
                    current = *storage;
                }
                // The same after a test of the storage, which ends the program when the
                // property is not initialized yet. When the payload type is a class type
                // parameter, both `D` and `D?` lower to `Any?`: the check still runs and the
                // place stays `Any?` without an extra `Projection::Payload`.
                ExpressionKind::PropertyPayload {
                    storage,
                    checked: true,
                } => {
                    let storage = *storage;
                    let same_ty = self.expression(storage).ty == self.expression(current).ty;
                    let mut place = self.checked_storage(storage);
                    if !same_ty {
                        place.projections.push(Projection::Payload);
                    }
                    projections.reverse();
                    place.projections.extend(projections);
                    return place;
                }
                _ => break,
            }
        }
        projections.reverse();
        if let ExpressionKind::Local(binding) = self.expression(current).kind {
            if !self.bindings.contains_key(&binding) && self.path_captured.contains(&binding) {
                return self.captured_place(binding, &projections);
            }
        }
        let mut place = self.place(current);
        place.projections.extend(projections);
        place
    }

    /// The place of `storage`, the field holding the nullable storage of a checked property,
    /// after the statement that tests it (D13 of `classes`).
    fn checked_storage(&mut self, storage: ExpressionId) -> Place {
        let expression = self.expression(storage);
        let span = expression.span;
        let (property, class) = match &expression.kind {
            ExpressionKind::Field { base, name, .. } => {
                let class = match &self.expression(*base).ty {
                    Type::Struct { id, .. } => format!("{}::{}", id.module, id.name),
                    other => other.to_string(),
                };
                // The backing field of a property with accessors is `<name>#field` and the hidden
                // delegate of a delegated property is `<name>#delegate`; the error names the
                // property as written.
                let property = name
                    .strip_suffix("#field")
                    .or_else(|| name.strip_suffix("#delegate"))
                    .unwrap_or(name);
                (property.to_string(), class)
            }
            _ => panic!("internal error: the storage of a property is a field of its object"),
        };
        let place = self.place(storage);
        if self.current.is_some() {
            self.push_statement(
                StatementKind::CheckInitialized {
                    place: place.clone(),
                    property,
                    class,
                },
                span,
            );
        }
        place
    }

    /// The operand of the expression `id` where its value is consumed or read: a constant for a
    /// literal, the move or copy of a consumed place, the copy of a `Copy` place
    /// read in place, or the move out of a temporary holding any other value (D5).
    pub(super) fn operand(&mut self, id: ExpressionId) -> Operand {
        let expression = self.expression(id);
        let span = expression.span;
        let ty = expression.ty.clone();
        match &expression.kind {
            ExpressionKind::Literal(literal) => Operand::Constant(Self::constant(literal, &ty)),
            ExpressionKind::PropertyDescriptor { module, id, name } => {
                Operand::Constant(Constant::KProperty {
                    module: module.clone(),
                    id: *id,
                    name: name.clone(),
                })
            }
            ExpressionKind::Move { place } => {
                if let Some(cap) = self.move_capture_for(*place) {
                    let tmp = self.new_temporary(ty, span);
                    self.assign(
                        Place::local(tmp),
                        Rvalue::TakeNullable(Place::local(cap)),
                        span,
                    );
                    return Operand::Move(Place::local(tmp), span);
                }
                Operand::Move(self.place(*place), span)
            }
            ExpressionKind::Copy { place } => {
                let place = *place;
                if let Some(operand) = self.borrowed_cast_read(place, &ty, span) {
                    return operand;
                }
                Operand::Copy(self.place(place), span)
            }
            ExpressionKind::Coerce {
                value,
                kind: CoercionKind::Subtype,
            } if self.is_null_literal(*value) => Operand::Constant(Constant::Null(ty)),
            kind if kind.is_place() && !matches!(kind, ExpressionKind::Error { .. }) => {
                let is_optional_mutable_reference = matches!(
                    &ty,
                    Type::Nullable(inner)
                        if matches!(inner.as_ref(), Type::Reference { mutable: true, .. })
                );
                if is_optional_mutable_reference {
                    // A `(&mut T)?` lent as a `(&mut T)?` is reborrowed, not moved (D13 of
                    // `borrowck-elision`).
                    let place = self.place(id);
                    let local = self.new_temporary(ty, span);
                    self.lower_optional_reborrow(&Place::local(local), place, span);
                    return Operand::Move(Place::local(local), span);
                }
                if !self.is_copy(&ty) {
                    panic!(
                        "internal error: a {} place read in place is used as a value",
                        ty
                    );
                }
                if let Some(operand) = self.borrowed_cast_read(id, &ty, span) {
                    return operand;
                }
                Operand::Copy(self.place(id), span)
            }
            _ => {
                let local_ty = if ty.is_function_value() && ty.mentions_class() {
                    ty.lowered_classes()
                } else {
                    ty
                };
                let local = self.new_temporary(local_ty, span);
                self.expression_into(Some(&Place::local(local)), id);
                Operand::Move(Place::local(local), span)
            }
        }
    }

    /// `(x as C).p`, a `Copy` property `p` (or a field path of one) read out of the object a
    /// cast to the class `C` gives, where `x` is a binding or the referent of a shared borrow a
    /// binding holds: the cast is a borrow (owner's decision 1 of `kotlin-collections` after its
    /// tasks 5.1 to 5.3). The word is tested in place through a shared borrow of `x`, which
    /// gives a `&C` (`Rvalue::Unbox` into a reference), and the property is copied out of the
    /// object at once into a temporary, so the cast takes no share and has no drop: one class
    /// test where a share, the test and a release were. It is valid because nothing runs
    /// between the test and the copy (the borrow, the test, then the load), so whatever holds
    /// `x` holds the object for the read; a raise of the test releases nothing the cast took.
    /// Any other use of a cast's result (stored, returned, passed, a receiver of a call, a
    /// property that is not `Copy`) takes its share as before. `None` when `id` is not that
    /// shape.
    fn borrowed_cast_read(&mut self, id: ExpressionId, ty: &Type, span: Span) -> Option<Operand> {
        let mut fields = Vec::new();
        let mut current = id;
        while let ExpressionKind::Field { base, index, .. } = &self.expression(current).kind {
            fields.push(*index);
            current = *base;
        }
        if fields.is_empty() || self.current.is_none() {
            return None;
        }
        let ExpressionKind::Deref { pointer: temporary } = self.expression(current).kind else {
            return None;
        };
        let ExpressionKind::Temporary { value: cast } = self.expression(temporary).kind else {
            return None;
        };
        if self.preallocated.contains_key(&temporary) {
            return None;
        }
        let cast_expression = self.expression(cast);
        let (class, cast_span) = (cast_expression.ty.clone(), cast_expression.span);
        let ExpressionKind::Coerce {
            value: shared,
            kind: CoercionKind::Unbox,
        } = cast_expression.kind
        else {
            return None;
        };
        if !matches!(class, Type::Rc(_)) || !self.is_object_reference(&class) {
            return None;
        }
        let ExpressionKind::Share { place: source } = self.expression(shared).kind else {
            return None;
        };
        // A binding, or what a binding of a shared borrow refers to: no path through a field,
        // whose guards and accesses this rule does not take part in.
        let source_expression = self.expression(source);
        let binding = match &source_expression.kind {
            ExpressionKind::Local(_) => true,
            ExpressionKind::Deref { pointer } => {
                let pointer = self.expression(*pointer);
                matches!(pointer.kind, ExpressionKind::Local(_))
                    && matches!(pointer.ty, Type::Reference { mutable: false, .. })
            }
            _ => false,
        };
        if !binding {
            return None;
        }
        let word_type = source_expression.ty.clone();
        let source_place = self.place(source);
        let borrow = self.new_temporary(
            Type::Reference {
                mutable: false,
                inner: Box::new(word_type),
            },
            cast_span,
        );
        self.assign(
            Place::local(borrow),
            Rvalue::Borrow {
                mutable: false,
                origin: crate::mir::BorrowOrigin::Operator,
                place: source_place,
            },
            cast_span,
        );
        let reference = self.new_temporary(
            Type::Reference {
                mutable: false,
                inner: Box::new(class),
            },
            cast_span,
        );
        self.assign(
            Place::local(reference),
            Rvalue::Unbox(Operand::Copy(Place::local(borrow), cast_span)),
            cast_span,
        );
        let mut place = Self::deref(Self::deref(Place::local(reference)));
        for index in fields.into_iter().rev() {
            place = place.project(Projection::Field(index));
        }
        let value = self.new_temporary(ty.clone(), span);
        self.assign(
            Place::local(value),
            Rvalue::Use(Operand::Copy(place, span)),
            span,
        );
        Some(Operand::Copy(Place::local(value), span))
    }

    /// The operands of `values`, evaluated in this order (D5). An operand reading a place that
    /// a later value may write (a call, or a block running statements, follows it) is first
    /// copied or moved into a temporary, so that each operand holds the value its place had
    /// when it was evaluated, as rustc's operands do (`n + inc(&mut n)` adds the old `n`).
    pub(super) fn ordered_operands(&mut self, values: &[ExpressionId]) -> Vec<Operand> {
        let later_may_write = self.later_may_write(values);
        let mut operands = Vec::with_capacity(values.len());
        for (position, &value) in values.iter().enumerate() {
            let operand = self.operand(value);
            if later_may_write[position] {
                let expression = self.expression(value);
                let (ty, span) = (expression.ty.clone(), expression.span);
                operands.push(self.stabilize(operand, ty, span));
            } else {
                operands.push(operand);
            }
        }
        operands
    }

    /// For each of `values`, whether one of the values after it may write a place
    /// ([`Self::may_write`]), found in one backward pass, so that ordering many operands stays
    /// linear in their number.
    pub(super) fn later_may_write(&self, values: &[ExpressionId]) -> Vec<bool> {
        let mut later = vec![false; values.len()];
        let mut any = false;
        for (position, &value) in values.iter().enumerate().rev() {
            later[position] = any;
            any = any || self.may_write(value);
        }
        later
    }

    /// `operand`, or, when it reads a place that code running before its use could write (a
    /// place not rooted at a temporary of the lowering, or reached through a reference), a move
    /// out of a temporary holding its current value.
    pub(super) fn stabilize(&mut self, operand: Operand, ty: Type, span: Span) -> Operand {
        let Some(place) = operand.place() else {
            return operand;
        };
        let rooted_at_temporary = self.locals[place.local].kind == LocalKind::Temporary
            && !place.projections.contains(&Projection::Deref);
        if rooted_at_temporary || self.current.is_none() {
            return operand;
        }
        let local = self.new_temporary(ty, span);
        self.assign(Place::local(local), Rvalue::Use(operand), span);
        Operand::Move(Place::local(local), span)
    }

    /// Whether evaluating `id` may write a place: whether it calls a function or runs a
    /// statement (assignments are statements). Creating a closure runs nothing.
    pub(super) fn may_write(&self, id: ExpressionId) -> bool {
        let any = |ids: &[ExpressionId]| ids.iter().any(|&child| self.may_write(child));
        match &self.expression(id).kind {
            ExpressionKind::Call(_) => true,
            ExpressionKind::Block {
                statements, tail, ..
            } => !statements.is_empty() || tail.is_some_and(|tail| self.may_write(tail)),
            ExpressionKind::Literal(_)
            | ExpressionKind::PropertyDescriptor { .. }
            | ExpressionKind::Local(_)
            | ExpressionKind::TopLevelValue(_)
            | ExpressionKind::FunctionReference(_)
            | ExpressionKind::VariantConstructor { .. }
            | ExpressionKind::Closure { .. }
            | ExpressionKind::Break { .. }
            | ExpressionKind::Continue { .. }
            | ExpressionKind::Error { .. } => false,
            ExpressionKind::Field { base: value, .. }
            | ExpressionKind::Deref { pointer: value }
            | ExpressionKind::NonNullPayload { nullable: value }
            | ExpressionKind::SmartCast { place: value }
            | ExpressionKind::Temporary { value }
            | ExpressionKind::PropertyPayload { storage: value, .. }
            | ExpressionKind::Move { place: value }
            | ExpressionKind::Copy { place: value }
            | ExpressionKind::Share { place: value }
            | ExpressionKind::WeakMake { value }
            | ExpressionKind::WeakRead { storage: value }
            | ExpressionKind::Borrow { place: value, .. }
            | ExpressionKind::SafeNavigation { chain: value, .. }
            | ExpressionKind::Coerce { value, .. }
            | ExpressionKind::TypeTest { value, .. }
            | ExpressionKind::Unary { operand: value, .. } => self.may_write(*value),
            ExpressionKind::Construct { fields, .. } => {
                // A default's generator is a call, which may write.
                fields.iter().any(|field| match field.value {
                    Argument::Written(value) => self.may_write(value),
                    Argument::Default(_) => true,
                })
            }
            ExpressionKind::Range { start, end, .. } => any(&[*start, *end]),
            ExpressionKind::Binary { left, right, .. }
            | ExpressionKind::Logical { left, right, .. } => any(&[*left, *right]),
            ExpressionKind::Elvis { nullable, fallback } => any(&[*nullable, *fallback]),
            ExpressionKind::Template { parts } => parts.iter().any(|part| match part {
                TemplatePart::Value(value) => self.may_write(*value),
                TemplatePart::Text(_) => false,
            }),
            ExpressionKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                any(&[*condition, *then_branch])
                    || else_branch.is_some_and(|branch| self.may_write(branch))
            }
            ExpressionKind::When {
                subject, branches, ..
            } => {
                subject.is_some_and(|subject| self.may_write(subject))
                    || branches.iter().any(|branch| {
                        self.may_write(branch.body)
                            || branch.guard.is_some_and(|guard| self.may_write(guard))
                            || branch
                                .patterns
                                .iter()
                                .any(|pattern| self.pattern_may_write(pattern))
                    })
            }
            ExpressionKind::Return { value } => value.is_some_and(|value| self.may_write(value)),
            ExpressionKind::Throw { value } => self.may_write(*value),
            ExpressionKind::Try {
                body,
                catches,
                finally,
            } => {
                self.may_write(*body)
                    || catches.iter().any(|c| self.may_write(c.body))
                    || finally.is_some_and(|f| self.may_write(f))
            }
        }
    }

    /// Whether evaluating `value` may re-point a reference that the place expression `target`
    /// is reached through (D2 of `compound-assignment`): whether `value`, a closure in it
    /// included, assigns or mutably borrows a place that holds such a reference, which is a
    /// prefix of the pointer of one of `target`'s dereferences (`r` for `*r` or `r.n`, `c` or
    /// `c.r` for `c.r.n`). A write through the reference (`*r = 1`) does not re-point it.
    pub(super) fn may_repoint(&self, target: ExpressionId, value: ExpressionId) -> bool {
        let mut pointers = Vec::new();
        let mut current = target;
        loop {
            match &self.expression(current).kind {
                ExpressionKind::Field { base, .. } => current = *base,
                ExpressionKind::SmartCast { place } => current = *place,
                ExpressionKind::PropertyPayload { storage, .. } => current = *storage,
                ExpressionKind::Deref { pointer } => {
                    pointers.extend(self.place_path(*pointer));
                    current = *pointer;
                }
                _ => break,
            }
        }
        if pointers.is_empty() {
            return false;
        }
        let mut written = Vec::new();
        self.collect_written_paths(value, &mut written);
        written.iter().any(|(local, steps)| {
            pointers.iter().any(|(pointer_local, pointer_steps)| {
                local == pointer_local && pointer_steps.starts_with(steps)
            })
        })
    }

    /// The place expression `id` as its binding and the projections applied to it, from the
    /// binding outwards (`None` for an index, or a place rooted at a temporary or a top-level
    /// value, which the user cannot assign).
    fn place_path(&self, id: ExpressionId) -> Option<(prism_typed_tree::LocalId, Vec<Projection>)> {
        match &self.expression(id).kind {
            ExpressionKind::Local(local) => Some((*local, Vec::new())),
            ExpressionKind::Field { base, index, .. } => {
                let (local, mut steps) = self.place_path(*base)?;
                steps.push(Projection::Field(*index));
                Some((local, steps))
            }
            ExpressionKind::Deref { pointer } => {
                let (local, mut steps) = self.place_path(*pointer)?;
                steps.push(Projection::Deref);
                Some((local, steps))
            }
            ExpressionKind::SmartCast { place } => {
                let (local, mut steps) = self.place_path(*place)?;
                steps.push(Projection::Payload);
                Some((local, steps))
            }
            ExpressionKind::PropertyPayload { storage, .. } => {
                let (local, mut steps) = self.place_path(*storage)?;
                if self.expression(*storage).ty != self.expression(id).ty {
                    steps.push(Projection::Payload);
                }
                Some((local, steps))
            }
            _ => None,
        }
    }

    /// Pushes onto `written` the paths of the places that evaluating `id` assigns, compound
    /// assigns or borrows mutably, closures' bodies included.
    fn collect_written_paths(
        &self,
        id: ExpressionId,
        written: &mut Vec<(prism_typed_tree::LocalId, Vec<Projection>)>,
    ) {
        let kind = &self.expression(id).kind;
        if let ExpressionKind::Borrow {
            mutable: true,
            place,
            ..
        } = kind
        {
            written.extend(self.place_path(*place));
        }
        let mut statements = Vec::new();
        for child in kind.children(&mut statements) {
            self.collect_written_paths(child, written);
        }
        for statement in statements {
            let statement = &self.tree.statements[statement].kind;
            if let TreeStatementKind::Assign { target, .. }
            | TreeStatementKind::CompoundAssign { target, .. } = statement
            {
                written.extend(self.place_path(*target));
            }
            for child in statement.children() {
                self.collect_written_paths(child, written);
            }
        }
    }

    /// Whether testing `pattern` may write a place.
    pub(super) fn pattern_may_write(&self, pattern: &prism_typed_tree::Pattern) -> bool {
        let mut expressions = Vec::new();
        pattern.expressions(&mut expressions);
        expressions.into_iter().any(|value| self.may_write(value))
    }

    pub(super) fn constant(literal: &Literal, ty: &Type) -> Constant {
        match literal {
            // An unsuffixed literal has the type it was given (D3 of `numeric-tower`); its
            // value is wrapped to that type, which for the magnitude a negation applies to is
            // the value the negation turns into the one written.
            Literal::Int(v) => match ty {
                Type::Byte => Constant::Byte(*v as i8),
                Type::Short => Constant::Short(*v as i16),
                Type::Long => Constant::Long(*v),
                _ => Constant::Int(prism_ast::wrap_int(*v)),
            },
            Literal::Long(v) => Constant::Long(*v),
            Literal::Float(v) => Constant::Float(*v),
            Literal::Double(v) => Constant::Double(*v),
            Literal::String(v) => Constant::String(v.clone()),
            Literal::Char(v) => Constant::Char(*v),
            Literal::Bool(v) => Constant::Bool(*v),
            Literal::Null => Constant::Null(ty.clone()),
        }
    }

    /// Whether `id` is the `null` literal.
    pub(super) fn is_null_literal(&self, id: ExpressionId) -> bool {
        matches!(
            self.expression(id).kind,
            ExpressionKind::Literal(Literal::Null)
        )
    }

    /// Whether `id` is the `null` literal, possibly under its coercion.
    pub(super) fn is_null(&self, id: ExpressionId) -> bool {
        match &self.expression(id).kind {
            ExpressionKind::Coerce { value, .. } => self.is_null(*value),
            ExpressionKind::Literal(Literal::Null) => true,
            _ => false,
        }
    }

    fn lower_coercion(
        &mut self,
        destination: Option<&Place>,
        coercion_id: ExpressionId,
        value: ExpressionId,
        kind: CoercionKind,
        ty: &Type,
        span: Span,
    ) {
        match kind {
            CoercionKind::Diverge => self.expression_into(None, value),
            // A number converted for a mixed operation (D5 of `numeric-tower`).
            CoercionKind::Number => {
                let Some(destination) = destination else {
                    return self.expression_into(None, value);
                };
                let operand = self.operand(value);
                self.assign(destination.clone(), Rvalue::Convert(operand), span);
            }
            CoercionKind::WrapNullable => {
                let Some(destination) = destination else {
                    return self.expression_into(None, value);
                };
                let operand = self.operand(value);
                if self.expression(value).ty == *ty {
                    self.assign(destination.clone(), Rvalue::Use(operand), span);
                } else {
                    self.assign(destination.clone(), Rvalue::WrapNullable(operand), span);
                }
            }
            CoercionKind::Subtype => {
                let value_kind = &self.expression(value).kind;
                if matches!(
                    value_kind,
                    ExpressionKind::FunctionReference(_)
                        | ExpressionKind::VariantConstructor { .. }
                ) {
                    // The adapter converts the function's parameters and result (D7 of
                    // `closures`).
                    self.lower_adapter(destination, value, coercion_id, ty, span);
                } else if self.is_null_literal(value) {
                    if let Some(destination) = destination {
                        let constant = Constant::Null(ty.clone());
                        self.assign(
                            destination.clone(),
                            Rvalue::Use(Operand::Constant(constant)),
                            span,
                        );
                    }
                } else if value_kind.is_place() {
                    self.lower_reborrow(destination, value, ty, span);
                } else {
                    // Types that the later stages give one form (a function giving a `List<R>`
                    // for one giving an `Iterable<R>`: an interface is an `Any`) convert by a
                    // plain use.
                    let same = self.expression(value).ty.lowered_classes() == ty.lowered_classes();
                    let operand = self.operand(value);
                    let destination = self.destination_or_temporary(destination, ty, span);
                    let rvalue = if same {
                        Rvalue::Use(operand)
                    } else {
                        Rvalue::Subtype(operand)
                    };
                    self.assign(destination, rvalue, span);
                }
            }
            // The same reference or word, of the supertype (D2 of
            // `interfaces-and-inheritance`): a plain use where the two types lower alike, as
            // an interface and `Any` do.
            CoercionKind::Upcast => {
                let same = self.expression(value).ty == *ty;
                let operand = self.operand(value);
                let destination = self.destination_or_temporary(destination, ty, span);
                let rvalue = if same {
                    Rvalue::Use(operand)
                } else {
                    Rvalue::Subtype(operand)
                };
                self.assign(destination, rvalue, span);
            }
            // The converted value is consumed: copied or moved into the word (D6 of
            // `uniform-words`).
            CoercionKind::Box => {
                let operand = self.operand(value);
                let destination = self.destination_or_temporary(destination, ty, span);
                self.assign(destination, Rvalue::Box(operand), span);
            }
            CoercionKind::AdaptFunction { borrowing } => {
                self.lower_function_adapter(destination, value, coercion_id, ty, borrowing, span);
            }
            // The word is read in place, through a shared borrow, when the cast's type is
            // `Copy`, and consumed otherwise (D7 of `uniform-words`).
            CoercionKind::Unbox | CoercionKind::UnboxOrNull => {
                // A word read into a type parameter is read in place in every instance, which
                // takes a reference when its argument is shared (D3 of `generic-classes`).
                let parameter = match ty {
                    Type::Parameter(_) => true,
                    Type::Nullable(inner) => matches!(inner.as_ref(), Type::Parameter(_)),
                    _ => false,
                };
                let operand = if self.is_copy(ty) || parameter {
                    self.word_operand(value)
                } else {
                    self.operand(value)
                };
                let rvalue = match kind {
                    CoercionKind::Unbox => Rvalue::Unbox(operand),
                    _ => Rvalue::UnboxOrNull(operand),
                };
                // A cast to an interface or a function type mentioning a class/interface tests
                // for the written type, which its destination's lowered type no longer names: it
                // unboxes into a temporary of the written type first (D16 of
                // `interfaces-and-inheritance`, D1 of `shared-function-values`).
                let unlowered = match ty {
                    Type::Interface { .. } => true,
                    Type::Fn { .. } if ty.mentions_class() => true,
                    Type::Nullable(inner) => {
                        matches!(inner.as_ref(), Type::Interface { .. })
                            || (matches!(inner.as_ref(), Type::Fn { .. }) && inner.mentions_class())
                    }
                    _ => false,
                };
                if let (true, Some(destination)) = (unlowered, destination) {
                    let temporary = self.new_temporary(ty.clone(), span);
                    self.assign(Place::local(temporary), rvalue, span);
                    let destination = destination.clone();
                    self.assign(
                        destination,
                        Rvalue::Use(Operand::Move(Place::local(temporary), span)),
                        span,
                    );
                } else {
                    let destination = self.destination_or_temporary(destination, ty, span);
                    self.assign(destination, rvalue, span);
                }
            }
        }
    }

    /// The operand that reads the word `id`, an `Any` or an `Any?`, in place: a shared
    /// `Operator` borrow of it, as a comparison borrows an operand that is not `Copy`. A place
    /// is borrowed where it lives, and any other value in a temporary of the statement. The
    /// whole word is borrowed, `null` included: what reads it tests it.
    pub(super) fn word_operand(&mut self, id: ExpressionId) -> Operand {
        let expression = self.expression(id);
        let (ty, span) = (expression.ty.clone(), expression.span);
        let place = self.place(id);
        let borrow_ty = Type::Reference {
            mutable: false,
            inner: Box::new(ty),
        };
        let borrow = self.new_temporary(borrow_ty, span);
        let rvalue = Rvalue::Borrow {
            mutable: false,
            origin: crate::mir::BorrowOrigin::Operator,
            place,
        };
        self.assign(Place::local(borrow), rvalue, span);
        Operand::Move(Place::local(borrow), span)
    }

    /// A block: its statements in a block scope, then its tail in its own temporary scope, which
    /// ends before the block's locals are dropped (D7), at its closing brace `close_brace`.
    pub(super) fn lower_block(
        &mut self,
        destination: Option<&Place>,
        statements: &[StatementId],
        tail: Option<ExpressionId>,
        close_brace: Span,
        span: Span,
    ) {
        self.push_block_scope(close_brace);
        for &statement in statements {
            if self.current.is_none() {
                break;
            }
            self.statement(statement);
        }
        match tail {
            Some(tail) => {
                let tail_span = self.expression(tail).span;
                self.push_scope(tail_span);
                self.expression_into(destination, tail);
                self.pop_scope_into(destination);
            }
            None => {
                if let Some(destination) = destination {
                    self.assign_unit(destination, span);
                }
            }
        }
        self.pop_scope_into(destination);
    }

    /// Gives a `Unit` destination its value.
    pub(super) fn assign_unit(&mut self, destination: &Place, span: Span) {
        if self.current.is_some() && self.place_type(destination) == Type::Unit {
            let unit = Rvalue::Use(Operand::Constant(Constant::Unit));
            self.assign(destination.clone(), unit, span);
        }
    }

    /// `return`: the value into the return place, then the exit of every scope but the
    /// arguments', then a jump to the return block.
    fn lower_return(&mut self, value: Option<ExpressionId>, span: Span) {
        if self.try_context.is_some() {
            self.lower_try_return(value, span);
            return;
        }
        match value {
            Some(value) => self.expression_into(Some(&Place::return_place()), value),
            None => self.assign_unit(&Place::return_place(), span),
        }
        if self.current.is_none() {
            return;
        }
        self.exit_scopes_returning(1, span);
        let mut block = self.return_block.take();
        self.goto_lazy(&mut block, span);
        self.return_block = block;
    }

    fn lower_throw(&mut self, value: ExpressionId, span: Span) {
        let operand = self.operand(value);
        if self.current.is_none() {
            return;
        }
        let operand_ty = self.expression(value).ty.lowered_classes();
        let destination = Place::local(self.new_temporary(Type::Nothing, span));
        self.emit_call(
            Callee::Builtin(BuiltinFunction::Throw),
            vec![operand],
            vec![operand_ty],
            Vec::new(),
            destination,
            false,
            false,
            span,
        );
    }

    /// Lowers a statement in its own temporary scope.
    pub(super) fn statement(&mut self, id: StatementId) {
        let statement = &self.tree.statements[id];
        let span = statement.span;
        match &statement.kind {
            TreeStatementKind::Let { local, initializer } => {
                self.lower_let(*local, *initializer, span)
            }
            TreeStatementKind::Assign {
                target,
                value,
                initializing,
            } => {
                self.push_scope(span);
                if *initializing {
                    self.lower_initialization(*target, *value);
                } else {
                    self.lower_assign(*target, *value, span);
                }
                self.pop_scope();
            }
            TreeStatementKind::CompoundAssign {
                operator,
                target,
                value,
                function,
            } => {
                self.push_scope(span);
                match function {
                    Some(function) => {
                        self.lower_compound_through_function(function, *target, *value, span)
                    }
                    None => self.lower_compound_assign(*operator, *target, *value, span),
                }
                self.pop_scope();
            }
            TreeStatementKind::Expression { value } => {
                self.push_scope(span);
                self.expression_into(None, *value);
                self.pop_scope();
            }
            TreeStatementKind::While { condition, body } => {
                self.push_scope(span);
                self.open_loop_region(id, span);
                self.lower_while(id, *condition, *body, span);
                self.pop_scope();
            }
            TreeStatementKind::DoWhile { body, condition } => {
                self.push_scope(span);
                self.open_loop_region(id, span);
                self.lower_do_while(id, *body, *condition, span);
                self.pop_scope();
            }
            TreeStatementKind::For {
                variable,
                iterable,
                iteration,
                body,
            } => {
                self.push_scope(span);
                self.open_loop_region(id, span);
                match iteration {
                    ForIteration::Range => self.lower_for(id, *variable, *iterable, *body, span),
                    ForIteration::String => {
                        self.lower_string_for(id, *variable, *iterable, *body, span)
                    }
                    ForIteration::Cursor(protocol) => {
                        self.lower_cursor_for(id, *variable, *iterable, protocol, *body, span)
                    }
                    ForIteration::Protocol(protocol) => {
                        self.lower_protocol_for(id, *variable, *iterable, protocol, *body, span)
                    }
                }
                self.pop_scope();
            }
            TreeStatementKind::Destructure { pattern, value } => {
                self.lower_destructure(pattern, *value, span)
            }
        }
    }

    /// Makes the loop statement `id`, whose scope was just opened, a region around all its
    /// iterations when it contains a composable call (D5 of `compose-transform`).
    fn open_loop_region(&mut self, id: StatementId, span: Span) {
        if self.statement_composes(id) {
            let ordinal = self.region_ordinal(super::groups::RegionKind::Loop);
            self.open_loop_region_of(id, crate::mir::GroupStep::Loop { ordinal }, span);
        }
    }

    /// A user binding for the typed-tree binding `binding`, owned by the innermost scope and
    /// marked live.
    pub(super) fn declare_binding(
        &mut self,
        binding: prism_typed_tree::LocalId,
        span: Span,
    ) -> LocalId {
        let local = &self.tree.locals[binding];
        let is_cell = local.is_cell;
        let ty = if is_cell {
            Type::Rc(Box::new(local.ty.clone()))
        } else {
            local.ty.clone()
        };
        let id = self.add_local(LocalDeclaration {
            ty,
            kind: LocalKind::User,
            mutable: local.mutable && !is_cell,
            is_cell,
            is_weak: local.is_weak,
            name: Some(local.name.clone()),
            binding: Some(binding),
            is_inline_parameter: false,
            span: local.span,
            scope_rank: 0,
        });
        self.schedule(id, span);
        let place = if is_cell {
            Place::local(id).project(Projection::Deref)
        } else {
            Place::local(id)
        };
        self.bindings.insert(binding, place);
        id
    }

    /// `val (a, b) = e` (D15 of `payload-patterns`): the bindings and the temporaries of the
    /// unbound non-`Copy` fields belong to the block; the value is evaluated once, as a place,
    /// then bound as an irrefutable struct pattern: copies and borrows first, then the
    /// destructuring of a value taken apart.
    fn lower_destructure(
        &mut self,
        pattern: &prism_typed_tree::Pattern,
        value: ExpressionId,
        span: Span,
    ) {
        let ty = self.expression(value).ty.clone();
        let whole = !matches!(
            self.expression(value).kind,
            ExpressionKind::SmartCast { .. }
        ) && self
            .move_capture_for(value)
            .is_none_or(|cap| self.local_type(cap) == &ty);
        let locals = self.declare_branch_locals(&[pattern], &ty, whole);
        self.mark_branch_locals(&locals, true, span);
        let place = self.place(value);
        self.bind_copies_and_borrows(&place, &ty, pattern, span);
        let move_span = self.first_move_span(pattern).unwrap_or(span);
        let temporaries = locals.temporaries[0].clone();
        self.take_apart(place, &ty, pattern, &mut temporaries.iter(), move_span);
    }

    /// `val x = e`: the binding belongs to the block, the initializer is evaluated into it in
    /// the statement's temporary scope. The temporaries whose written borrow the initializer's
    /// value may be (see [`Self::extended_temporaries`]) belong to the block too, created just
    /// before the binding (D7 of `mir-lowering`, D20 of `borrowck-exclusivity`).
    fn lower_let(
        &mut self,
        binding: prism_typed_tree::LocalId,
        initializer: ExpressionId,
        span: Span,
    ) {
        self.preallocate_extended_temporaries(initializer);
        if self.tree.locals[binding].is_cell {
            let value_ty = self.tree.locals[binding].ty.clone();
            let init_span = self.expression(initializer).span;
            let cell = self.declare_binding(binding, span);
            self.push_scope(span);
            let initial = self.new_temporary(value_ty.clone(), init_span);
            self.expression_into(Some(&Place::local(initial)), initializer);
            if self.current.is_some() {
                let operand = if self.is_copy(&value_ty) {
                    Operand::Copy(Place::local(initial), init_span)
                } else {
                    Operand::Move(Place::local(initial), init_span)
                };
                self.emit_call(
                    Callee::Builtin(BuiltinFunction::CellAllocate),
                    vec![operand],
                    vec![value_ty.clone()],
                    vec![value_ty],
                    Place::local(cell),
                    false,
                    true,
                    span,
                );
            }
            self.pop_scope();
            return;
        }
        let local = self.declare_binding(binding, span);
        if super::call::may_hold_borrow(&self.locals[local].ty, self.types) {
            self.extend_accesses(initializer);
        }
        self.push_scope(span);
        self.expression_into(Some(&Place::local(local)), initializer);
        self.pop_scope();
    }

    /// Creates in the innermost scope, before `value` is evaluated, each temporary whose written
    /// borrow may be `value`'s value and that has no local yet, so that the temporary lives as
    /// long as the value instead of ending with the branch that creates it (D20 of
    /// `borrowck-exclusivity`). Lowering the `Temporary` node assigns that local.
    pub(super) fn preallocate_extended_temporaries(&mut self, value: ExpressionId) {
        for temporary in self.extended_temporaries(value) {
            if self.preallocated.contains_key(&temporary) {
                continue;
            }
            let expression = self.expression(temporary);
            let local = self.new_temporary(expression.ty.clone(), expression.span);
            self.preallocated
                .insert(temporary, Preallocated::Local(local));
        }
    }

    /// The `Temporary` nodes at the root of the places of the written borrows that may be the
    /// value of `value`: `value` itself, or, through coercions, a branch of an `if` with `else`
    /// or of a `when` with a value, the fallback of a `?:` and the tail of a block, at any
    /// depth.
    pub(super) fn extended_temporaries(&self, value: ExpressionId) -> Vec<ExpressionId> {
        let mut temporaries = Vec::new();
        let mut pending = vec![value];
        while let Some(id) = pending.pop() {
            let expression = self.expression(id);
            match &expression.kind {
                ExpressionKind::Coerce { value, .. } => pending.push(*value),
                ExpressionKind::Borrow {
                    origin: prism_typed_tree::BorrowOrigin::Written,
                    place,
                    ..
                } => temporaries.extend(self.temporary_root(*place)),
                ExpressionKind::If {
                    then_branch,
                    else_branch: Some(else_branch),
                    ..
                } => {
                    pending.push(*else_branch);
                    pending.push(*then_branch);
                }
                ExpressionKind::When { branches, .. } if expression.ty != Type::Unit => {
                    pending.extend(branches.iter().rev().map(|branch| branch.body));
                }
                // A left side that cannot be null is the value; the fallback never runs.
                ExpressionKind::Elvis { nullable, .. } if !self.is_nullable(*nullable) => {
                    pending.push(*nullable)
                }
                ExpressionKind::Elvis { fallback, .. } => pending.push(*fallback),
                ExpressionKind::Block {
                    tail: Some(tail), ..
                } => pending.push(*tail),
                _ => {}
            }
        }
        temporaries
    }

    /// The `Temporary` node at the root of the place `id`, reached through fields.
    pub(super) fn temporary_root(&self, mut id: ExpressionId) -> Option<ExpressionId> {
        loop {
            match self.expression(id).kind {
                ExpressionKind::Field { base, .. } => id = base,
                ExpressionKind::Temporary { .. } => return Some(id),
                _ => return None,
            }
        }
    }

    /// `target = value`: the value, then a drop of the target's old value when its type needs
    /// one, then the write (D6). A value that moves a place the source names is moved into a
    /// temporary before the drop, so that the drop cannot destroy it (`s = s`). The write is at
    /// the target's span, so a write to a field of a moved value points at the field. A whole
    /// local that needs no drop is written directly; when the value is a straight-line operand
    /// or operator, that write is at the target's span too, so a write while borrowed points at
    /// the variable (D6 of `borrowck-exclusivity`).
    fn lower_assign(&mut self, target: ExpressionId, value: ExpressionId, span: Span) {
        if let Some(cap) = self.move_capture_for(target) {
            let target_ty = self.expression(target).ty.clone();
            let value_span = self.expression(value).span;
            let tmp = self.new_temporary(target_ty.clone(), value_span);
            self.expression_into(Some(&Place::local(tmp)), value);
            if self.current.is_none() {
                return;
            }
            let cap_ty = self.local_type(cap).clone();
            if self.needs_drop(&cap_ty) {
                self.emit_drop(Place::local(cap), span);
            }
            if self.current.is_none() {
                return;
            }
            let op = if self.is_copy(&target_ty) {
                Operand::Copy(Place::local(tmp), value_span)
            } else {
                Operand::Move(Place::local(tmp), value_span)
            };
            let rv = if cap_ty == target_ty {
                Rvalue::Use(op)
            } else {
                Rvalue::WrapNullable(op)
            };
            self.assign(Place::local(cap), rv, span);
            return;
        }
        let target_expression = self.expression(target);
        let (target_ty, target_span) = (target_expression.ty.clone(), target_expression.span);
        if !self.needs_drop(&target_ty) && self.is_binding(target) {
            let place = self.place(target);
            // A value in memory is computed in a temporary and copied, so that a call never
            // writes its result over memory that holds a value: a callee that raises leaves
            // its result unspecified (ER-D3 of `error-unwinding`).
            if is_in_memory(&target_ty) {
                let value_span = self.expression(value).span;
                let temporary = self.new_temporary(target_ty.clone(), value_span);
                self.expression_into(Some(&Place::local(temporary)), value);
                self.assign(
                    place,
                    Rvalue::Use(Operand::Copy(Place::local(temporary), value_span)),
                    target_span,
                );
                return;
            }
            self.expression_into(Some(&place), value);
            self.relocate_last_write(&place, target_span);
            return;
        }
        let mut operand = self.write_value(target, value);
        let place = self.place(target);
        let mut access = None;
        if self.needs_drop(&target_ty) {
            let value = self.expression(value);
            let (value_ty, value_span) = (value.ty.clone(), value.span);
            operand = self.stabilize(operand, value_ty, value_span);
            // A write that may free what a borrow of another holds is an exclusive access,
            // which the old value's drop is part of (D3 of
            // `mutable-fields-through-references`).
            if self.current.is_some() {
                access = self.begin_write_access(&place, target_span);
            }
            // A property or an element that holds an object is written before its old object
            // is released (D4 of `classes`): the statement keeps a reference to the old one,
            // so the drop below only gives up the place's, and the object is destroyed when
            // the statement's temporaries are, after the write.
            if self.current.is_some()
                && (self.is_object_reference(&target_ty)
                    || (self.locals[place.local].is_cell
                        && !place.projections.is_empty()
                        && (target_ty.is_counted_reference() || target_ty.is_word_value())))
            {
                let old = self.new_temporary(target_ty.clone(), target_span);
                self.assign(Place::local(old), Rvalue::Share(place.clone()), target_span);
            }
            self.emit_drop(place.clone(), span);
        }
        self.assign(place, Rvalue::Use(operand), target_span);
        self.end_write_access(access, target_span);
    }

    /// The first write of a property of an object under construction (D13 of `classes`): the
    /// place holds no value, so nothing is dropped and no access is taken.
    fn lower_initialization(&mut self, target: ExpressionId, value: ExpressionId) {
        let target_span = self.expression(target).span;
        let operand = self.operand(value);
        let place = self.place(target);
        self.assign(place, Rvalue::Use(operand), target_span);
    }

    /// Whether a value of type `ty` is a reference to an object of a class, or `null`: the
    /// share of a class's contents or its nullable (D2 of `classes`).
    pub(super) fn is_object_reference(&self, ty: &Type) -> bool {
        self.types.is_object_reference(ty)
    }

    /// The operand of the value `value` written to `target`: evaluated in a scope of its own,
    /// whose accesses end before the write, when the target is reached through a guarded field
    /// and the value holds no borrow (D6 of `mutable-fields-through-references`), so
    /// `r.items = r.items.filter { it > 0 }` writes after its reads.
    fn write_value(&mut self, target: ExpressionId, value: ExpressionId) -> Operand {
        let expression = self.expression(value);
        let (ty, span) = (expression.ty.clone(), expression.span);
        let isolated = self.needs_drop(&self.expression(target).ty)
            && super::call::holds_no_borrow(&ty)
            && self.writes_through_shared_layer(target)
            && self.borrows_guarded_field(target);
        if !isolated || self.current.is_none() {
            return self.operand(value);
        }
        let local = self.new_temporary(ty, span);
        self.push_scope(span);
        self.expression_into(Some(&Place::local(local)), value);
        self.pop_scope();
        Operand::Move(Place::local(local), span)
    }

    /// Gives the current block's last statement the span `span` when it writes `place` an
    /// operand or an operator's result, whose operands carry their own spans.
    fn relocate_last_write(&mut self, place: &Place, span: Span) {
        let Some(block) = self.current else {
            return;
        };
        if let Some(statement) = self.blocks[block.0 as usize].statements.last_mut() {
            if let StatementKind::Assign(written, rvalue) = &statement.kind {
                let operand_only = matches!(
                    rvalue.as_ref(),
                    Rvalue::Use(_)
                        | Rvalue::Binary(..)
                        | Rvalue::Template(_)
                        | Rvalue::Unary(..)
                        | Rvalue::Convert(..)
                        | Rvalue::WrapNullable(_)
                        | Rvalue::Subtype(_)
                );
                if written == place && operand_only {
                    statement.span = span;
                }
            }
        }
    }

    /// Whether `id` has a nullable type.
    pub(super) fn is_nullable(&self, id: ExpressionId) -> bool {
        matches!(self.expression(id).ty, Type::Nullable(_))
    }

    /// Whether the place `id` is a binding, whose lowering evaluates nothing.
    fn is_binding(&self, id: ExpressionId) -> bool {
        matches!(self.expression(id).kind, ExpressionKind::Local(_))
    }
}

/// Whether values of `ty` live in memory in generated code, so that a call writes its result
/// through an address: a struct, an enum, a function value, or a nullable of any of them or of
/// a scalar (D10 of `codegen-aggregates`). The backend's representation follows from the type's
/// form alone, as this does.
fn is_in_memory(ty: &Type) -> bool {
    match ty {
        Type::Struct { .. } | Type::Enum { .. } | Type::Fn { .. } | Type::String => true,
        Type::Nullable(inner) => !matches!(
            inner.as_ref(),
            Type::Reference { .. } | Type::Heap(_) | Type::Rc(_) | Type::Any
        ),
        _ => false,
    }
}
