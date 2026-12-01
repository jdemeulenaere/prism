//! Closures (D13 of `mir-lowering`).
//!
//! Each closure is a body of its own, lowered from the closure's subtree in its parent's
//! arenas: its parameters are its arguments, and each binding it captures is a capture local,
//! which stands for the binding itself and is never marked or dropped. The enclosing body builds
//! the closure value from a move or copy of each binding the typed tree records as owned, the
//! place of each other one, whose borrow's kind is left to the borrow checker (D2 of
//! `escaping-closures`), and the place each pointer capture points at, whose address the
//! closure value holds (D7 of `composable-arguments-outlive`).
//!
//! A function name or variant constructor read as a value is an adapter: a closure without
//! captures that calls the function or builds the variant (D7 of `closures`).

use super::Builder;
use crate::mir::{
    AggregateKind, BodyOwner, Callee, Capture as MirCapture, LocalDeclaration, LocalId, LocalKind,
    Operand, Place, Projection, Rvalue,
};
use prism_ast::Span;
use prism_typed_tree::ParameterKind;
use prism_typed_tree::{
    CaptureMode as TreeCaptureMode, CaptureProjection, DeclarationPath, ExpressionId,
    ExpressionKind, NominalId, Type, WrittenOf,
};

/// The MIR projection of a step of a captured path.
fn projection(step: &CaptureProjection) -> Projection {
    match step {
        CaptureProjection::Field(index) => Projection::Field(*index),
        CaptureProjection::Deref => Projection::Deref,
    }
}

impl Builder<'_> {
    pub(super) fn lower_closure(&mut self, destination: Option<&Place>, id: ExpressionId) {
        let expression = self.expression(id);
        let ExpressionKind::Closure {
            parameters,
            body,
            is_compose,
            is_borrowing: _,
            is_part,
            captures,
            ownership_reason,
        } = &expression.kind
        else {
            unreachable!("a closure node");
        };
        let (ty, span) = (expression.ty.clone(), expression.span);
        let Type::Fn { ret, .. } = &ty else {
            panic!("internal error: a closure of type {}", ty);
        };
        let index = self.closure_count;
        self.closure_count += 1;
        let closure_id = self.bodies.reserve();
        let owner = BodyOwner::Closure {
            parent: self.id,
            index,
        };
        let origin = is_compose.then(|| self.closure_origin(id));
        let marks = self.regions.marks.clone();
        let mut closure = Builder::new(
            self.file,
            self.types,
            &mut *self.bodies,
            self.tree,
            closure_id,
            owner,
            span,
        );
        closure.is_compose = *is_compose;
        closure.is_part = *is_part;
        closure.start_regions(marks);
        closure.origin = origin;
        closure.type_parameters = self.type_parameters.clone();
        closure.ownership_reason = ownership_reason.clone();
        closure.set_return_type(ret.as_ref().clone(), span);
        for &parameter in parameters {
            closure.bind_argument(parameter);
        }
        for capture in captures {
            let binding = &self.tree.locals[capture.local];
            if binding.is_cell {
                let local = closure.add_local(LocalDeclaration {
                    ty: Type::Rc(Box::new(binding.ty.clone())),
                    kind: LocalKind::Capture,
                    mutable: false,
                    is_cell: true,
                    name: Some(binding.name.clone()),
                    binding: Some(capture.local),
                    parameter_kind: ParameterKind::Plain,
                    is_inline_parameter: false,
                    span: capture.span,
                    scope_rank: 0,
                });
                closure.capture_count += 1;
                closure.capture_widenings.push(None);
                closure.bindings.insert(
                    capture.local,
                    Place::local(local).project(Projection::Deref),
                );
                continue;
            }
            // A captured path is a capture local of the path's type, named by the path, which
            // stands for the path's place (D7 of `path-captures`).
            let ty = match capture.path_type(&binding.ty, self.types) {
                Some(ty) => ty,
                None => panic!(
                    "internal error: a capture of {} has no path type",
                    capture.local
                ),
            };
            let whole = capture.projections.is_empty();
            // A captured path of reference type (`*slot` for `slot: &mut &T`) may be re-pointed
            // as the place it stands for, as a `var` holding a reference is.
            let mutable = binding.mutable || (!whole && matches!(ty, Type::Reference { .. }));
            // A pointer capture's local is the durable place it points at, which others may
            // reach too (D7 of `composable-arguments-outlive`).
            let pointer = capture.mode == TreeCaptureMode::Pointer;
            let local = closure.add_local(LocalDeclaration {
                ty,
                kind: LocalKind::Capture,
                mutable,
                is_cell: false,
                name: Some(capture.path_text(&binding.name, &binding.ty, self.types)),
                binding: Some(capture.local),
                parameter_kind: ParameterKind::Plain,
                is_inline_parameter: false,
                span: capture.span,
                scope_rank: 0,
            });
            closure.capture_count += 1;
            closure.capture_widenings.push(capture.widened.clone());
            // A path through a shared reference or a share reaches memory others may reach too:
            // a write through it is a write through a shared layer (D4 of
            // `mutable-fields-through-references`, D2 of `shared-references`).
            if pointer || crosses_shared_layer(&binding.ty, &capture.projections, self.types) {
                closure.shared_captures.insert(local);
            }
            if whole {
                closure.bindings.insert(capture.local, Place::local(local));
            } else {
                let projections = capture.projections.iter().map(projection).collect();
                closure
                    .path_bindings
                    .insert((capture.local, projections), local);
                closure.path_captured.insert(capture.local);
            }
        }
        if closure.capture_widenings.iter().all(Option::is_none) {
            closure.capture_widenings.clear();
        }
        closure.lower_value(*body);
        let mut lowered = closure.finish();
        // Its function type and its captures' types as written, where one names a class or
        // an interface (`hot-reload`, "Slots Record the Contract of Their Code").
        let written_of = std::iter::once(WrittenOf::Closure(id)).chain(
            captures
                .iter()
                .map(|capture| WrittenOf::Local(capture.local)),
        );
        if written_of.clone().any(|of| self.tree.written(of).is_some()) {
            let written = written_of
                .map(|of| match (of, self.tree.written(of)) {
                    (_, Some(written)) => written.clone(),
                    (WrittenOf::Local(local), None) => self.tree.locals[local].ty.clone(),
                    (WrittenOf::Closure(_), None) => ty.clone(),
                })
                .collect();
            lowered.written_signature = Some(written);
        }
        self.bodies.fill(closure_id, lowered);
        // A borrowed capture is its path's place; an owned one moves or copies it out (D2 of
        // `escaping-closures`), which the enclosing body then no longer drops when it moves a
        // whole binding.
        let captures = captures
            .iter()
            .map(|capture| {
                if self.tree.locals[capture.local].is_cell {
                    let mut cell_place = self.captured_place(capture.local, &[]);
                    if matches!(cell_place.projections.last(), Some(Projection::Deref)) {
                        cell_place.projections.pop();
                    }
                    return match capture.mode {
                        TreeCaptureMode::Borrowed => MirCapture::Borrowed(cell_place),
                        TreeCaptureMode::Cell => {
                            let share = self.take_share(cell_place, capture.span);
                            let operand = Operand::Move(Place::local(share), capture.span);
                            self.record_operand_moved(&operand);
                            MirCapture::Owned(operand)
                        }
                        other => panic!(
                            "internal error: cell capture of {} with unexpected mode {:?}",
                            capture.local, other
                        ),
                    };
                }
                let projections: Vec<Projection> =
                    capture.projections.iter().map(projection).collect();
                let place = self.captured_place(capture.local, &projections);
                match capture.mode {
                    TreeCaptureMode::Borrowed => MirCapture::Borrowed(place),
                    // A share of the `Rc` at the path, taken here (D4 of `shared-references`).
                    TreeCaptureMode::Share | TreeCaptureMode::Cell => {
                        let share = self.take_share(place, capture.span);
                        let operand = Operand::Move(Place::local(share), capture.span);
                        self.record_operand_moved(&operand);
                        MirCapture::Owned(operand)
                    }
                    TreeCaptureMode::Pointer => MirCapture::Pointer(place),
                    TreeCaptureMode::Copied => {
                        MirCapture::Owned(Operand::Copy(place, capture.span))
                    }
                    TreeCaptureMode::Moved => {
                        if capture.projections.is_empty() {
                            if let Some(&cap) = self.move_captures.get(&capture.local) {
                                let ty = self.place_type(&place);
                                let tmp = self.new_temporary(ty, capture.span);
                                self.assign(
                                    Place::local(tmp),
                                    Rvalue::TakeNullable(Place::local(cap)),
                                    capture.span,
                                );
                                let operand = Operand::Move(Place::local(tmp), capture.span);
                                self.record_operand_moved(&operand);
                                return MirCapture::Owned(operand);
                            }
                        }
                        let operand = Operand::Move(place, capture.span);
                        self.record_operand_moved(&operand);
                        MirCapture::Owned(operand)
                    }
                }
            })
            .collect();
        let destination = self.destination_or_temporary(destination, &ty, span);
        let rvalue = Rvalue::Closure {
            body: closure_id,
            captures,
        };
        self.assign(destination, rvalue, span);
    }
}

/// Whether the captured path `projections` of a binding of type `binding` dereferences a shared
/// reference or a share.
fn crosses_shared_layer(
    binding: &Type,
    projections: &[CaptureProjection],
    types: &prism_typed_tree::TypeTable,
) -> bool {
    let mut ty = binding.clone();
    for step in projections {
        if *step == CaptureProjection::Deref
            && matches!(ty, Type::Reference { mutable: false, .. } | Type::Rc(_))
        {
            return true;
        }
        match prism_typed_tree::path_type(&ty, std::slice::from_ref(step), types) {
            Some(next) => ty = next,
            None => return false,
        }
    }
    false
}

impl Builder<'_> {
    /// A new share of the `Rc` at `place`, in a temporary of the innermost scope: a call of the
    /// built-in `clone` on a shared borrow of it, whose accesses, when the place crosses a
    /// guarded field, last as long as the statement (D4 of `shared-references`).
    fn take_share(&mut self, place: Place, span: Span) -> LocalId {
        let ty = self.place_type(&place);
        // Another reference to the object of a class, or `null` (D3 of `classes`), or to a
        // string (D10 of `strings-as-objects`): one share statement.
        if self.is_object_reference(&ty)
            || ty.is_counted_reference()
            || (place.projections.is_empty() && self.locals[place.local].is_cell)
        {
            let share = self.new_temporary(ty, span);
            self.share_into(Place::local(share), place, span);
            return share;
        }
        let reference = Type::Reference {
            mutable: false,
            inner: Box::new(ty.clone()),
        };
        let borrow = self.new_temporary(reference.clone(), span);
        let rvalue = Rvalue::Borrow {
            mutable: false,
            place,
            origin: crate::mir::BorrowOrigin::Receiver,
        };
        self.assign(Place::local(borrow), rvalue, span);
        let share = self.new_temporary(ty, span);
        self.emit_call(
            Callee::Builtin(prism_typed_tree::BuiltinFunction::Clone),
            vec![Operand::Move(Place::local(borrow), span)],
            vec![reference],
            vec![ParameterKind::Plain],
            Vec::new(),
            Place::local(share),
            false,
            true,
            span,
        );
        share
    }

    /// The place of the path `projections` of the typed-tree binding `binding` in this body:
    /// the binding's place projected, or, in a closure capturing paths of it, the capture
    /// local of the captured prefix projected by the rest (D7 of `path-captures`).
    pub(super) fn captured_place(
        &self,
        binding: prism_typed_tree::LocalId,
        projections: &[Projection],
    ) -> Place {
        if let Some(place) = self.bindings.get(&binding) {
            let mut place = place.clone();
            place.projections.extend_from_slice(projections);
            return place;
        }
        // Captured paths do not overlap, so at most one prefix is captured: one lookup per
        // prefix length.
        let mut key = (binding, Vec::with_capacity(projections.len()));
        let prefix = (0..=projections.len()).find_map(|length| {
            key.1.clear();
            key.1.extend_from_slice(&projections[..length]);
            self.path_bindings.get(&key).map(|local| (length, *local))
        });
        match prefix {
            Some((length, local)) => {
                let mut place = Place::local(local);
                place.projections.extend_from_slice(&projections[length..]);
                place
            }
            None => panic!(
                "internal error: no captured path of binding {} covers a use",
                binding
            ),
        }
    }
}

/// What an adapter closure calls or builds (D7 of `closures`).
enum AdapterTarget {
    /// A top-level function.
    Function(DeclarationPath),
    /// An external function, called by symbol.
    External(DeclarationPath),
    /// A variant of an enum, with the enum's type arguments.
    Variant {
        enum_id: NominalId,
        index: usize,
        arguments: Vec<Type>,
    },
}

impl Builder<'_> {
    /// Lowers the function name or variant constructor `reference`, read as a value of the
    /// function type `value_type`, into `destination` as an adapter (D7 of `closures`): a
    /// closure without captures, the next closure of this body, whose arguments have the
    /// parameter types of `value_type` and whose body calls the function, or builds the
    /// variant, with each argument converted to its declared parameter type, and returns the
    /// result converted to the result type of `value_type`. MIR has no other function value.
    pub(super) fn lower_adapter(
        &mut self,
        destination: Option<&Place>,
        reference: ExpressionId,
        written_id: ExpressionId,
        value_type: &Type,
        span: Span,
    ) {
        let Some(destination) = destination else {
            // A discarded function name has no effect.
            return;
        };
        let expression = self.expression(reference);
        let Type::Fn {
            params: declared_parameters,
            ret: declared_result,
            is_compose: declared_compose,
            kinds: declared_escaping,
            ..
        } = &expression.ty
        else {
            panic!("internal error: a function value of type {}", expression.ty);
        };
        let target = match &expression.kind {
            // An external has no slot: its adapter calls it by symbol (D5 of
            // `standard-library`).
            ExpressionKind::FunctionReference(path) if self.file.externals.contains(path) => {
                AdapterTarget::External(path.clone())
            }
            ExpressionKind::FunctionReference(path) => AdapterTarget::Function(path.clone()),
            ExpressionKind::VariantConstructor { enum_id, index, .. } => {
                let arguments = match declared_result.as_ref() {
                    Type::Enum { arguments, .. } => arguments.clone(),
                    _ => Vec::new(),
                };
                AdapterTarget::Variant {
                    enum_id: enum_id.clone(),
                    index: *index,
                    arguments,
                }
            }
            _ => unreachable!("an adapter of a function name or variant constructor"),
        };
        let Type::Fn {
            params: parameters,
            ret: result,
            is_compose,
            kinds: value_escaping,
            ..
        } = value_type
        else {
            panic!("internal error: an adapter of type {}", value_type);
        };
        let index = self.closure_count;
        self.closure_count += 1;
        let closure_id = self.bodies.reserve();
        let owner = BodyOwner::Closure {
            parent: self.id,
            index,
        };
        let origin = is_compose.then(|| self.closure_origin(reference));
        let mut closure = Builder::new(
            self.file,
            self.types,
            &mut *self.bodies,
            self.tree,
            closure_id,
            owner,
            span,
        );
        closure.is_compose = *is_compose;
        closure.origin = origin;
        closure.type_parameters = self.type_parameters.clone();
        closure.set_return_type(result.as_ref().clone(), span);
        let arguments: Vec<LocalId> = parameters
            .iter()
            .zip(value_escaping)
            .map(|(parameter, &parameter_kinds)| {
                let argument = closure.add_argument(parameter.clone(), None, None, span);
                closure.locals[argument].parameter_kind = parameter_kinds;
                argument
            })
            .collect();
        closure.push_scope(span);
        let operands: Vec<Operand> = arguments
            .iter()
            .zip(parameters.iter().zip(declared_parameters))
            .map(|(&argument, (from, to))| {
                let operand = if closure.is_copy(from) {
                    Operand::Copy(Place::local(argument), span)
                } else {
                    Operand::Move(Place::local(argument), span)
                };
                closure.convert_operand(operand, from, to, span)
            })
            .collect();
        let converts_result = declared_result != result;
        let value = if converts_result {
            Place::local(closure.new_temporary(declared_result.as_ref().clone(), span))
        } else {
            Place::return_place()
        };
        match target {
            AdapterTarget::External(path) => closure.emit_call(
                Callee::External(path),
                operands,
                declared_parameters.clone(),
                declared_escaping.clone(),
                Vec::new(),
                value.clone(),
                *declared_compose,
                **declared_result != Type::Nothing,
                span,
            ),
            AdapterTarget::Function(path) => closure.emit_call(
                Callee::Function(path),
                operands,
                declared_parameters.clone(),
                declared_escaping.clone(),
                Vec::new(),
                value.clone(),
                *declared_compose,
                **declared_result != Type::Nothing,
                span,
            ),
            AdapterTarget::Variant {
                enum_id,
                index,
                arguments,
            } => {
                let kind = AggregateKind::Variant {
                    enum_id,
                    index,
                    arguments,
                };
                closure.assign(value.clone(), Rvalue::Aggregate(kind, operands), span);
            }
        }
        if converts_result && closure.current.is_some() {
            let operand = if closure.is_copy(declared_result) {
                Operand::Copy(value, span)
            } else {
                Operand::Move(value, span)
            };
            let converted = closure.convert_operand(operand, declared_result, result, span);
            closure.assign(Place::return_place(), Rvalue::Use(converted), span);
        }
        closure.pop_scope();
        if closure.current.is_some() {
            closure.emit_return();
        }
        let mut lowered = closure.finish();
        if let Some(written) = self.tree.written(WrittenOf::Closure(written_id)) {
            lowered.written_signature = Some(vec![written.clone()]);
        }
        self.bodies.fill(closure_id, lowered);
        let rvalue = Rvalue::Closure {
            body: closure_id,
            captures: Vec::new(),
        };
        self.assign(destination.clone(), rvalue, span);
    }

    /// `operand`, of type `from`, converted to `to` as a value conversion lowers it: unchanged
    /// when the types are equal, wrapped for `T` to `T?`, and any other step (a reference
    /// weakening, a function value converting in place) as a `Subtype` into a temporary.
    fn convert_operand(&mut self, operand: Operand, from: &Type, to: &Type, span: Span) -> Operand {
        if from == to || *from == Type::Error || *to == Type::Error {
            return operand;
        }
        // A value with a word form given for a word is boxed, as the checker's coercion is
        // (D6 of `uniform-words`): a `T` for an `Any`, a `T?` for an `Any?`.
        let from_payload = match from {
            Type::Nullable(inner) => inner.as_ref(),
            other => other,
        };
        let boxes = to.is_word()
            && !from_payload.is_word()
            && *from_payload != Type::Nothing
            && (matches!(from, Type::Nullable(_)) == matches!(to, Type::Nullable(_)));
        let rvalue = match to {
            _ if boxes => Rvalue::Box(operand),
            Type::Nullable(inner) if !matches!(from, Type::Nullable(_)) => {
                Rvalue::WrapNullable(self.convert_operand(operand, from, inner, span))
            }
            _ => Rvalue::Subtype(operand),
        };
        let local = self.new_temporary(to.clone(), span);
        self.assign(Place::local(local), rvalue, span);
        Operand::Move(Place::local(local), span)
    }
}
