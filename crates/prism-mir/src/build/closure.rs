//! Closures (D13 of `mir-lowering`).
//!
//! Each closure is a body of its own, lowered from the closure's subtree in its parent's
//! arenas: its parameters are its arguments, and each binding it captures is a capture local,
//! which stands for the binding itself and is never marked or dropped. The enclosing body builds
//! the closure value from a move, copy, or share of each binding the typed tree records as owned,
//! or the place of each binding a borrowing closure captures, whose borrow's kind is left to the
//! borrow checker (D5 of `shared-function-values`).
//!
//! A function name or variant constructor read as a value is an adapter: a closure without
//! captures that calls the function or builds the variant (D7 of `closures`).

use super::{Builder, FunctionAdapterKey};
use crate::mir::{
    AggregateKind, BodyId, BodyOwner, BorrowOrigin, Callee, Capture as MirCapture, Constant,
    LocalDeclaration, LocalId, LocalKind, Operand, Place, Projection, Rvalue, TerminatorKind,
};
use prism_ast::Span;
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
            let local = closure.add_local(LocalDeclaration {
                ty,
                kind: LocalKind::Capture,
                mutable,
                is_cell: false,
                name: Some(capture.path_text(&binding.name, &binding.ty, self.types)),
                binding: Some(capture.local),
                is_inline_parameter: false,
                span: capture.span,
                scope_rank: 0,
            });
            closure.capture_count += 1;
            closure.capture_widenings.push(capture.widened.clone());
            // A path through a shared reference or a share reaches memory others may reach too:
            // a write through it is a write through a shared layer (D4 of
            // `mutable-fields-through-references`, D2 of `shared-references`).
            if crosses_shared_layer(&binding.ty, &capture.projections, self.types) {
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
                    (WrittenOf::Closure(_) | WrittenOf::AdapterFrom(_), None) => ty.clone(),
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
            .map(|parameter| closure.add_argument(parameter.clone(), None, None, span))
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

    /// Lowers [`prism_typed_tree::CoercionKind::AdaptFunction`] (D13 of `shared-function-values`):
    /// wraps `value` (of function type, or nullable of one) in a 1-capture adapter closure whose
    /// body is cached per `(from_written, to_written, borrowing)` pair across the compilation unit
    /// (or per generic function body when inside a polymorphic generic function).
    pub(super) fn lower_function_adapter(
        &mut self,
        destination: Option<&Place>,
        value: ExpressionId,
        coercion_id: ExpressionId,
        to_lowered: &Type,
        borrowing: bool,
        span: Span,
    ) {
        let Some(destination) = destination else {
            self.expression_into(None, value);
            return;
        };
        let from_lowered = self.expression(value).ty.clone();
        let from_written = normalize_class_words(
            self.tree
                .written(WrittenOf::AdapterFrom(coercion_id))
                .unwrap_or(&from_lowered),
        );
        let to_written = normalize_class_words(
            self.tree
                .written(WrittenOf::Closure(coercion_id))
                .unwrap_or(to_lowered),
        );
        if from_written == to_written && from_lowered == *to_lowered {
            self.expression_into(Some(destination), value);
            return;
        }

        // Nullable function values (`((A) -> B)?`): switch on tag so `null` allocates nothing.
        if let (Type::Nullable(from_inner), Type::Nullable(to_inner)) = (&from_written, &to_written)
        {
            let temporary = self.new_temporary(from_lowered.clone(), span);
            self.expression_into(Some(&Place::local(temporary)), value);
            if self.current.is_none() {
                return;
            }
            let adapter_id =
                self.get_or_build_function_adapter(from_inner, to_inner, false, coercion_id, span);
            let to_inner_lowered = to_inner.lowered_classes();
            let (present, absent) = self.switch_on_tag(Place::local(temporary), span);
            // Moved out where present, `null` where absent: no drop is needed.
            self.record_moved(temporary);

            self.current = Some(present);
            self.push_scope(span);
            let payload = Operand::Move(Place::local(temporary).project(Projection::Payload), span);
            let adapted = self.new_temporary(to_inner_lowered, span);
            self.assign(
                Place::local(adapted),
                Rvalue::Closure {
                    body: adapter_id,
                    captures: vec![MirCapture::Owned(payload)],
                },
                span,
            );
            self.assign(
                destination.clone(),
                Rvalue::WrapNullable(Operand::Move(Place::local(adapted), span)),
                span,
            );
            self.pop_scope();
            let present_end = self.current;

            self.current = Some(absent);
            self.assign(
                destination.clone(),
                Rvalue::Use(Operand::Constant(Constant::Null(to_lowered.clone()))),
                span,
            );
            let absent_end = self.current;
            self.join(&[present_end, absent_end], span);
            return;
        }

        let capture = if borrowing {
            // Peel an enclosing `Share` so an inline parameter is borrowed directly in place
            // without ever sharing or promoting a borrowing closure.
            let place_expr = match &self.expression(value).kind {
                ExpressionKind::Share { place } => *place,
                _ => value,
            };
            let place = self.place(place_expr);
            if self.current.is_none() {
                return;
            }
            MirCapture::Borrowed(place)
        } else {
            let operand = self.operand(value);
            if self.current.is_none() {
                return;
            }
            self.record_operand_moved(&operand);
            MirCapture::Owned(operand)
        };
        let adapter_id = self.get_or_build_function_adapter(
            &from_written,
            &to_written,
            borrowing,
            coercion_id,
            span,
        );
        self.assign(
            destination.clone(),
            Rvalue::Closure {
                body: adapter_id,
                captures: vec![capture],
            },
            span,
        );
    }

    /// Returns the cached adapter closure body for `(from_written, to_written, borrowing)`,
    /// building it once if absent. Non-polymorphic adapters live in the file-wide
    /// `BodyOwner::FunctionAdapter` cache; adapters inside a polymorphic generic function live as
    /// child `BodyOwner::Closure` bodies so `GenericRecord` carries them across files.
    fn get_or_build_function_adapter(
        &mut self,
        from_written: &Type,
        to_written: &Type,
        borrowing: bool,
        coercion_id: ExpressionId,
        span: Span,
    ) -> BodyId {
        let key = FunctionAdapterKey {
            from: from_written.clone(),
            to: to_written.clone(),
            borrowing,
        };
        let polymorphic = !self.type_parameters.is_empty();
        if polymorphic {
            if let Some(&id) = self.local_adapters.get(&key) {
                return id;
            }
        } else if let Some(&id) = self.bodies.adapters.get(&key) {
            return id;
        }

        let (
            Type::Fn {
                is_compose: from_compose,
                params: from_params_written,
                ret: from_ret_written,
                ..
            },
            Type::Fn {
                is_compose: to_compose,
                params: to_params_written,
                ret: to_ret_written,
                ..
            },
        ) = (from_written, to_written)
        else {
            panic!(
                "internal error: function adapter between {} and {}",
                from_written, to_written
            );
        };

        let adapter_id = self.bodies.reserve();
        let owner = if polymorphic {
            let index = self.closure_count;
            self.closure_count += 1;
            self.local_adapters.insert(key, adapter_id);
            BodyOwner::Closure {
                parent: self.id,
                index,
            }
        } else {
            let name = format!(
                "{}{} => {}",
                if borrowing { "borrow " } else { "" },
                from_written.qualified(),
                to_written.qualified()
            );
            self.bodies.adapters.insert(key, adapter_id);
            BodyOwner::FunctionAdapter { name }
        };

        let origin = (polymorphic && *to_compose).then(|| self.closure_origin(coercion_id));
        let from_lowered = from_written.lowered_classes();
        let to_ret_lowered = to_ret_written.lowered_classes();
        let from_ret_lowered = from_ret_written.lowered_classes();
        let from_params_lowered: Vec<Type> = from_params_written
            .iter()
            .map(Type::lowered_classes)
            .collect();

        let mut adapter = Builder::new(
            self.file,
            self.types,
            &mut *self.bodies,
            self.tree,
            adapter_id,
            owner,
            span,
        );
        adapter.is_compose = *to_compose;
        adapter.start_regions(None);
        adapter.origin = origin;
        adapter.type_parameters = self.type_parameters.clone();
        adapter.set_return_type(to_ret_lowered.clone(), span);

        let arg_locals: Vec<LocalId> = to_params_written
            .iter()
            .map(|param| adapter.add_argument(param.lowered_classes(), None, None, span))
            .collect();

        // Capture 0: the adapted inner function value.
        let inner_local = adapter.add_local(LocalDeclaration {
            ty: from_lowered,
            kind: LocalKind::Capture,
            mutable: false,
            is_cell: false,
            name: Some("inner".to_string()),
            binding: None,
            is_inline_parameter: false,
            span,
            scope_rank: 0,
        });
        adapter.capture_count = 1;

        // If any incoming parameter is `Nothing` (e.g. reading `Button<*>.onClick`), the adapter
        // can never be invoked at runtime.
        if to_params_written.contains(&Type::Nothing) {
            adapter.terminate(TerminatorKind::Unreachable, span);
        } else {
            adapter.push_scope(span);
            let mut call_operands = Vec::with_capacity(arg_locals.len());
            for (&arg_local, from_p, to_p) in arg_locals
                .iter()
                .zip(to_params_written.iter())
                .zip(from_params_written.iter())
                .map(|((l, to_p), from_p)| (l, to_p, from_p))
            {
                let operand =
                    adapter.convert_adapter_local(arg_local, from_p, to_p, true, coercion_id, span);
                call_operands.push(operand);
            }

            let returns = **from_ret_written != Type::Nothing;
            let same_return = adapter_types_identical(from_ret_written, to_ret_written);
            let call_dest = if same_return {
                Place::return_place()
            } else {
                Place::local(adapter.new_temporary(from_ret_lowered.clone(), span))
            };
            adapter.emit_call(
                Callee::Value(Place::local(inner_local), span),
                call_operands,
                from_params_lowered,
                Vec::new(),
                call_dest.clone(),
                *from_compose,
                returns,
                span,
            );
            if !same_return && adapter.current.is_some() {
                let converted = adapter.convert_adapter_local(
                    call_dest.local,
                    from_ret_written,
                    to_ret_written,
                    false,
                    coercion_id,
                    span,
                );
                adapter.assign(Place::return_place(), Rvalue::Use(converted), span);
            }
            adapter.pop_scope();
            if adapter.current.is_some() {
                adapter.emit_return();
            }
        }

        let mut lowered = adapter.finish();
        if !borrowing {
            lowered.ownership_reason = Some(prism_typed_tree::OwnershipReason {
                span,
                kind: prism_typed_tree::OwnershipReasonKind::NotInlineArgument,
            });
        }
        if to_written.mentions_class()
            || to_written.mentions_function_parameter()
            || from_written.mentions_class()
            || from_written.mentions_function_parameter()
        {
            lowered.written_signature = Some(vec![to_written.clone(), from_written.clone()]);
        }
        self.bodies.fill(adapter_id, lowered);
        adapter_id
    }

    /// Converts the value in `local` (a lent parameter when `is_param`, else an owned temporary)
    /// from written type `from_written` to written type `to_written` inside an adapter closure.
    fn convert_adapter_local(
        &mut self,
        local: LocalId,
        from_written: &Type,
        to_written: &Type,
        is_param: bool,
        coercion_id: ExpressionId,
        span: Span,
    ) -> Operand {
        let from_lowered = from_written.lowered_classes();
        let to_lowered = to_written.lowered_classes();
        let read_local = |builder: &mut Self, ty: &Type| {
            if builder.is_copy(ty) {
                Operand::Copy(Place::local(local), span)
            } else {
                Operand::Move(Place::local(local), span)
            }
        };

        if adapter_types_identical(from_written, to_written) {
            return read_local(self, &from_lowered);
        }

        // Recursive function-type adaptation (non-nullable or nullable).
        if from_written.is_function_value() && to_written.is_function_value() {
            let dest = self.new_temporary(to_lowered.clone(), span);
            if let (Type::Nullable(from_inner), Type::Nullable(to_inner)) =
                (from_written, to_written)
            {
                let source_local = if is_param {
                    let shared = self.new_temporary(from_lowered.clone(), span);
                    self.share_into(Place::local(shared), Place::local(local), span);
                    shared
                } else {
                    local
                };
                let inner_adapter = self.get_or_build_function_adapter(
                    from_inner,
                    to_inner,
                    false,
                    coercion_id,
                    span,
                );
                let to_inner_lowered = to_inner.lowered_classes();
                let (present, absent) = self.switch_on_tag(Place::local(source_local), span);
                self.record_moved(source_local);

                self.current = Some(present);
                self.push_scope(span);
                let payload = Operand::Move(
                    Place::local(source_local).project(Projection::Payload),
                    span,
                );
                let adapted = self.new_temporary(to_inner_lowered, span);
                self.assign(
                    Place::local(adapted),
                    Rvalue::Closure {
                        body: inner_adapter,
                        captures: vec![MirCapture::Owned(payload)],
                    },
                    span,
                );
                self.assign(
                    Place::local(dest),
                    Rvalue::WrapNullable(Operand::Move(Place::local(adapted), span)),
                    span,
                );
                self.pop_scope();
                let present_end = self.current;

                self.current = Some(absent);
                self.assign(
                    Place::local(dest),
                    Rvalue::Use(Operand::Constant(Constant::Null(to_lowered))),
                    span,
                );
                let absent_end = self.current;
                self.join(&[present_end, absent_end], span);
                return Operand::Move(Place::local(dest), span);
            }

            let inner_operand = if is_param {
                let shared = self.new_temporary(from_lowered.clone(), span);
                self.share_into(Place::local(shared), Place::local(local), span);
                Operand::Move(Place::local(shared), span)
            } else {
                let op = Operand::Move(Place::local(local), span);
                self.record_operand_moved(&op);
                op
            };
            let inner_adapter = self.get_or_build_function_adapter(
                from_written,
                to_written,
                false,
                coercion_id,
                span,
            );
            self.assign(
                Place::local(dest),
                Rvalue::Closure {
                    body: inner_adapter,
                    captures: vec![MirCapture::Owned(inner_operand)],
                },
                span,
            );
            return Operand::Move(Place::local(dest), span);
        }

        // `Nothing?` holds only `null`.
        if matches!(to_written, Type::Nullable(inner) if **inner == Type::Nothing) {
            return Operand::Constant(Constant::Null(to_lowered));
        }

        // Widening into `Any` or `Any?` (never narrowing `Any?` to `Any`, and never narrowing to
        // an interface).
        if to_written.is_word()
            && !(matches!(from_lowered, Type::Nullable(_)) && to_lowered == Type::Any)
        {
            if from_lowered == to_lowered {
                return read_local(self, &from_lowered);
            }
            if from_lowered == Type::Any && matches!(to_lowered, Type::Nullable(_)) {
                let tmp = self.new_temporary(to_lowered, span);
                let operand = read_local(self, &from_lowered);
                self.assign(Place::local(tmp), Rvalue::WrapNullable(operand), span);
                return Operand::Move(Place::local(tmp), span);
            }
            let operand = read_local(self, &from_lowered);
            let tmp = self.new_temporary(to_lowered, span);
            self.assign(Place::local(tmp), Rvalue::Box(operand), span);
            return Operand::Move(Place::local(tmp), span);
        }

        // Narrowing out of a word (`Any` or `Any?`) into a concrete type, interface, or function
        // type parameter: checked unbox preserving exact interface/function target types.
        if from_lowered.is_word() {
            let unbox_ty = adapter_unbox_target(to_written);
            let is_param_ty = matches!(&unbox_ty, Type::Parameter(_))
                || matches!(&unbox_ty, Type::Nullable(inner) if matches!(inner.as_ref(), Type::Parameter(_)));
            let unbox_operand = if is_param || self.is_copy(&unbox_ty) || is_param_ty {
                let borrow_ty = Type::Reference {
                    mutable: false,
                    inner: Box::new(from_lowered),
                };
                let borrow = self.new_temporary(borrow_ty, span);
                self.assign(
                    Place::local(borrow),
                    Rvalue::Borrow {
                        mutable: false,
                        place: Place::local(local),
                        origin: BorrowOrigin::Operator,
                    },
                    span,
                );
                Operand::Move(Place::local(borrow), span)
            } else {
                let op = Operand::Move(Place::local(local), span);
                self.record_operand_moved(&op);
                op
            };
            let unboxed = self.new_temporary(unbox_ty.clone(), span);
            self.assign(Place::local(unboxed), Rvalue::Unbox(unbox_operand), span);
            if unbox_ty != to_lowered {
                let result = self.new_temporary(to_lowered, span);
                self.assign(
                    Place::local(result),
                    Rvalue::Use(Operand::Move(Place::local(unboxed), span)),
                    span,
                );
                return Operand::Move(Place::local(result), span);
            }
            return if self.is_copy(&to_lowered) {
                Operand::Copy(Place::local(unboxed), span)
            } else {
                Operand::Move(Place::local(unboxed), span)
            };
        }

        // Fallback (e.g. non-word subtyping / nullable wrapping).
        let operand = read_local(self, &from_lowered);
        self.convert_operand(operand, &from_lowered, &to_lowered, span)
    }
}

/// Replaces any class/interface type parameter (`ParameterOwner::Class`) with `Any?` so adapter
/// cache keys and names are independent of parameter names (`T` vs `A` vs `Any?`).
fn normalize_class_words(ty: &Type) -> Type {
    match ty {
        Type::Parameter(p) if p.is_class_parameter() => Type::Nullable(Box::new(Type::Any)),
        Type::Nullable(inner) => normalize_class_words(inner).nullable(),
        Type::Reference { mutable, inner } => Type::Reference {
            mutable: *mutable,
            inner: Box::new(normalize_class_words(inner)),
        },
        Type::Heap(inner) => Type::Heap(Box::new(normalize_class_words(inner))),
        Type::Rc(inner) => Type::Rc(Box::new(normalize_class_words(inner))),
        Type::Class { id, arguments } => Type::Class {
            id: id.clone(),
            arguments: arguments.iter().map(normalize_class_words).collect(),
        },
        Type::Interface { id, arguments } => Type::Interface {
            id: id.clone(),
            arguments: arguments.iter().map(normalize_class_words).collect(),
        },
        Type::Struct { id, arguments } => Type::Struct {
            id: id.clone(),
            arguments: arguments.iter().map(normalize_class_words).collect(),
        },
        Type::Enum { id, arguments } => Type::Enum {
            id: id.clone(),
            arguments: arguments.iter().map(normalize_class_words).collect(),
        },
        Type::Fn {
            is_compose,
            receiver,
            params,
            ret,
        } => Type::Fn {
            is_compose: *is_compose,
            receiver: *receiver,
            params: params.iter().map(normalize_class_words).collect(),
            ret: Box::new(normalize_class_words(ret)),
        },
        other => other.clone(),
    }
}

/// Whether `from_written` and `to_written` require no conversion inside a function adapter.
fn adapter_types_identical(from_written: &Type, to_written: &Type) -> bool {
    if from_written == to_written {
        return true;
    }
    // Two function types that differ only in `receiver` flag have identical ABI.
    if let (
        Type::Fn {
            is_compose: fc,
            params: fp,
            ret: fr,
            ..
        },
        Type::Fn {
            is_compose: tc,
            params: tp,
            ret: tr,
            ..
        },
    ) = (from_written, to_written)
    {
        return fc == tc
            && fp.len() == tp.len()
            && fp
                .iter()
                .zip(tp)
                .all(|(a, b)| adapter_types_identical(a, b))
            && adapter_types_identical(fr, tr);
    }
    false
}

/// The target type of `Rvalue::Unbox` inside a function adapter: keeps written interfaces and
/// function types mentioning classes/interfaces unlowered so `lower_unbox` tests their exact
/// runtime hierarchy or function-type fingerprint (matching `prism-typed-tree/src/classes.rs`).
fn adapter_unbox_target(written: &Type) -> Type {
    let keep = match written {
        Type::Interface { .. } | Type::Fn { .. } => true,
        Type::Nullable(inner) => {
            matches!(inner.as_ref(), Type::Interface { .. } | Type::Fn { .. })
        }
        _ => false,
    };
    if keep {
        written.clone()
    } else {
        written.lowered_classes()
    }
}
