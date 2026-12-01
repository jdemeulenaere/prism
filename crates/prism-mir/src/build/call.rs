//! Calls and default values (D10 and D11 of `mir-lowering`).

use super::{BodySlots, Builder, Preallocated};
use crate::mir::{
    AggregateKind, BitOperator, Body, BodyId, BodyOwner, BorrowOrigin, Callee, Constant, Operand,
    Place, Projection, Rvalue, TerminatorKind,
};
use prism_ast::{DefaultInputs, Span};
use prism_typed_tree::ParameterKind;
use prism_typed_tree::{
    Argument, ArgumentKeep, BorrowOrigin as TreeBorrowOrigin, BuiltinFunction, Call,
    Callee as TreeCallee, CoercionKind, ConstructField, DeclarationPath, ExpressionId,
    ExpressionKind, FunctionItem, NominalId, SafeNavigationOrigin, SpelledOperator, Type,
    TypeTable, TypedFile,
};

/// A receiver that a call borrows: its place is evaluated before the written arguments and
/// borrowed after them (D10 of `mir-lowering`), unless a `?.` test reaches it, which is
/// borrowed right after the test (`borrowck-exclusivity`). A receiver that the call moves or copies is
/// evaluated as an ordinary argument, first (D10 of `borrowck-moves`).
struct PendingReceiver {
    /// The receiver's borrow node, whose accesses a binding the call initializes may extend.
    id: ExpressionId,
    mutable: bool,
    place: Place,
    /// The receiver's own span, where its borrow is taken.
    span: Span,
}

/// Whether a value of `ty` may hold a borrow its call's operands lent: a reference, a function
/// value or a keeper, or a nullable or box of one.
pub(super) fn may_hold_borrow(ty: &Type, types: &TypeTable) -> bool {
    match ty {
        Type::Reference { .. } | Type::Fn { .. } => true,
        Type::Nullable(inner) | Type::Heap(inner) | Type::Rc(inner) => {
            may_hold_borrow(inner, types)
        }
        other => other.contains_keeper(types),
    }
}

/// The type of the slot a generator of a parameter of type `parameter` fills, when the
/// parameter has a reference type (`&R`, `&mut R`, `(&R)?` or `(&mut R)?`): `R?` (D11).
pub(super) fn slot_type(parameter: &Type) -> Option<Type> {
    let reference = match parameter {
        Type::Nullable(inner) => inner.as_ref(),
        other => other,
    };
    match reference {
        Type::Reference { inner, .. } => Some(inner.as_ref().clone().nullable()),
        _ => None,
    }
}

fn shared(ty: Type) -> Type {
    Type::Reference {
        mutable: false,
        inner: Box::new(ty),
    }
}

/// Whether a value of type `ty` can hold no borrow: no reference, function value or type
/// parameter, at any depth (struct and enum fields never hold borrows).
pub(super) fn holds_no_borrow(ty: &Type) -> bool {
    match ty {
        Type::Byte
        | Type::Short
        | Type::Int
        | Type::Long
        | Type::Float
        | Type::Double
        | Type::Bool
        | Type::Char
        | Type::String
        | Type::WordArray
        | Type::IntArray
        | Type::Unit
        | Type::Nothing
        // No type with a word form holds a borrow (D4 of `uniform-words`).
        | Type::Any
        | Type::EnumClass(_)
        | Type::Opaque(_) => true,
        Type::Nullable(inner) | Type::Heap(inner) | Type::Rc(inner) => holds_no_borrow(inner),
        Type::Struct { arguments, .. }
        | Type::Enum { arguments, .. }
        | Type::Class { arguments, .. }
        | Type::Interface { arguments, .. } => arguments.iter().all(holds_no_borrow),
        Type::Reference { .. } | Type::Fn { .. } | Type::Parameter(_) | Type::Error => false,
    }
}

/// Whether `ty` is `/prism/compose/ui/modifier::Modifier` (or a reference/share to it).
pub(super) fn is_modifier_type(ty: &Type) -> bool {
    let mut inner = ty;
    while let Type::Reference { inner: next, .. } | Type::Rc(next) = inner {
        inner = next.as_ref();
    }
    matches!(
        inner,
        Type::Class { id, .. } | Type::Struct { id, .. }
            if id.module == "prism/compose/ui/modifier" && id.name == "Modifier"
    )
}

/// Whether `call` is a composable call or a modifier call whose capturing owning lambda
/// arguments are memoized by the composition (`shared-function-values` D10).
pub(super) fn is_memoizable_call(call: &Call, return_ty: &Type) -> bool {
    if call.is_compose && !matches!(call.callee, TreeCallee::Builtin(_)) {
        return true;
    }
    if is_modifier_type(return_ty) {
        return true;
    }
    if call.has_receiver {
        let receiver_index = usize::from(call.has_context);
        if let Some((_, receiver_ty)) = call.parameters.get(receiver_index) {
            return is_modifier_type(receiver_ty);
        }
    }
    false
}

/// Whether `value` is a written capturing owning lambda (under nullable, subtype, or box
/// coercions) that D10 memoizes in a composition slot: static (capture-free) lambdas are
/// already one static object, and borrowing lambdas belong to inline parameters.
pub(super) fn is_memoizable_lambda(tree: &prism_typed_tree::Body, mut value: ExpressionId) -> bool {
    loop {
        match &tree.expressions[value].kind {
            ExpressionKind::Coerce {
                value: inner,
                kind: CoercionKind::WrapNullable | CoercionKind::Subtype | CoercionKind::Box,
            } => value = *inner,
            ExpressionKind::Closure {
                is_borrowing: false,
                is_part: false,
                captures,
                ..
            } => return !captures.is_empty(),
            _ => return false,
        }
    }
}

/// Whether `call` has any capturing owning lambda argument that D10 memoizes, so regions
/// containing the call open replaceable groups to keep the slot cursor aligned.
pub(super) fn call_memoizes_lambda(
    tree: &prism_typed_tree::Body,
    call: &Call,
    return_ty: &Type,
) -> bool {
    if !is_memoizable_call(call, return_ty) {
        return false;
    }
    call.arguments
        .iter()
        .enumerate()
        .any(|(index, argument)| match argument {
            Argument::Written(value) => {
                call.keep(index).is_none()
                    && !call.is_inline_parameter(index)
                    && is_memoizable_lambda(tree, *value)
            }
            Argument::Default(_) => false,
        })
}

/// The inputs the generator of a default of declared type `ty` takes, of the context, the
/// receiver and the earlier parameters: those its default reads (D26 of `ui-toolkit`), or all
/// of them for a parameter whose value may hold a borrow, since the elision rules tie such a
/// result to the borrows its generator is given. The caller and the generator both ask this,
/// from the same declared type and the same syntactic answer.
pub(super) fn generator_inputs(ty: &Type, inputs: DefaultInputs) -> DefaultInputs {
    if holds_no_borrow(ty) {
        inputs
    } else {
        DefaultInputs::ALL
    }
}

impl Builder<'_> {
    /// A call: the callee, then the receiver (moved or copied into a temporary when the call
    /// takes it by value, or only its place evaluated when the call borrows it, and borrowed
    /// then when that place is a payload a `?.` test reaches), the written arguments in source
    /// order (each in a temporary, except constants no default borrows), the borrowed
    /// receiver's borrow, the omitted arguments in parameter order by calling their
    /// generators, then the call (D10 of `mir-lowering` and of `borrowck-moves`).
    pub(super) fn lower_call(
        &mut self,
        destination: Option<&Place>,
        call: &Call,
        ty: &Type,
        access_scope: Option<usize>,
        span: Span,
    ) {
        // A number conversion or a bit function is one rvalue on its operands' values, with no
        // call (D4 and D7 of `numeric-tower`).
        if self.lower_scalar_builtin(destination, call, ty, span) {
            return;
        }
        // The accesses a call's operands take end with the call when its result holds no
        // borrow (D6 of `mutable-fields-through-references`).
        if self.guards_end_with_call(call, ty) {
            let destination = self.destination_or_temporary(destination, ty, span);
            self.push_scope(span);
            self.lower_call_operands_and_call(Some(&destination), call, ty, None, span);
            self.pop_scope();
            return;
        }
        self.lower_call_operands_and_call(destination, call, ty, access_scope, span)
    }

    /// Lowers a call of a number conversion or a bit function as the rvalue it is (D4 and D7
    /// of `numeric-tower`): [`Rvalue::Convert`] of the receiver's value, or the bit operator
    /// of the receiver's value and the argument's (`inv()` with every bit set). A receiver
    /// borrowed where it lives is read in place, with no borrow taken. Returns whether `call`
    /// is one.
    fn lower_scalar_builtin(
        &mut self,
        destination: Option<&Place>,
        call: &Call,
        ty: &Type,
        span: Span,
    ) -> bool {
        let TreeCallee::Builtin(builtin) = &call.callee else {
            return false;
        };
        let operator = match builtin {
            BuiltinFunction::ConvertNumber => None,
            BuiltinFunction::ShiftLeft => Some(BitOperator::ShiftLeft),
            BuiltinFunction::ShiftRight => Some(BitOperator::ShiftRightArithmetic),
            BuiltinFunction::UnsignedShiftRight => Some(BitOperator::ShiftRight),
            BuiltinFunction::BitAnd => Some(BitOperator::And),
            BuiltinFunction::BitOr => Some(BitOperator::Or),
            BuiltinFunction::BitXor | BuiltinFunction::BitInvert => Some(BitOperator::Xor),
            _ => return false,
        };
        let mut values = Vec::with_capacity(call.arguments.len());
        for argument in &call.arguments {
            let Argument::Written(value) = argument else {
                return false;
            };
            values.push(*value);
        }
        let Some(&receiver) = values.first() else {
            return false;
        };
        let read = |builder: &mut Self, id: ExpressionId| -> Operand {
            let expression = builder.expression(id);
            let read_span = expression.span;
            match &expression.kind {
                ExpressionKind::Borrow { place, .. }
                    if builder.expression(*place).kind.is_place() =>
                {
                    let place = *place;
                    Operand::Copy(builder.place(place), read_span)
                }
                ExpressionKind::Borrow { place, .. } => {
                    let place = *place;
                    builder.operand(place)
                }
                _ => builder.operand(id),
            }
        };
        let value = read(self, receiver);
        let rvalue = match operator {
            None => Rvalue::Convert(value),
            Some(operator) => {
                let other = match values.get(1) {
                    Some(&other) => read(self, other),
                    None => Operand::Constant(if *ty == Type::Long {
                        Constant::Long(-1)
                    } else {
                        Constant::Int(-1)
                    }),
                };
                Rvalue::Bits(operator, value, other)
            }
        };
        if self.current.is_none() {
            return true;
        }
        let destination = self.destination_or_temporary(destination, ty, span);
        self.assign(destination, rvalue, span);
        true
    }

    /// Whether the accesses a call's operands take end with the call: for a call whose result
    /// holds no borrow and one of whose operands borrows a guarded field (D6 of
    /// `mutable-fields-through-references`), so `b.items.add(b.items.size)` takes the shared
    /// access of `size` and the exclusive one of `add` one after the other.
    fn guards_end_with_call(&mut self, call: &Call, ty: &Type) -> bool {
        if may_hold_borrow(ty, self.types) {
            return false;
        }
        if let TreeCallee::Value(value) = &call.callee {
            if self.borrows_guarded_field(*value) {
                return true;
            }
        }
        call.arguments.iter().any(|argument| match argument {
            Argument::Written(value) => self.borrows_guarded_field(*value),
            Argument::Default(_) => false,
        })
    }

    /// Whether calling the function value at `place` (from `value`) must retain a temporary share
    /// for the duration of the call so a write to the field, cell, reference target, element, or
    /// global while the closure runs cannot free it mid-call.
    ///
    /// Only a bare non-cell local (or its unwrapped payload) cannot be overwritten during the
    /// synchronous call; any dereference (`&F`, `&mut F`, `&mut F?`, cell, class) or field/index
    /// projection retains a temporary count across the call (which codegen lowers without
    /// promoting frame/borrowing closures).
    fn callee_needs_share(&self, mut value: ExpressionId, place: &Place) -> bool {
        loop {
            match self.expression(value).kind {
                ExpressionKind::TopLevelValue(_) => return true,
                ExpressionKind::SmartCast { place: inner }
                | ExpressionKind::Share { place: inner }
                | ExpressionKind::Move { place: inner }
                | ExpressionKind::Copy { place: inner } => value = inner,
                _ => break,
            }
        }
        place
            .projections
            .iter()
            .any(|projection| matches!(projection, Projection::Field(_) | Projection::Deref))
    }

    /// [`Self::lower_call`] once the call's scope is decided.
    fn lower_call_operands_and_call(
        &mut self,
        destination: Option<&Place>,
        call: &Call,
        ty: &Type,
        access_scope: Option<usize>,
        span: Span,
    ) {
        let callee = match &call.callee {
            TreeCallee::Function(path) => Callee::Function(path.clone()),
            TreeCallee::External(path) => Callee::External(path.clone()),
            TreeCallee::Builtin(builtin) => Callee::Builtin(*builtin),
            TreeCallee::Value(value) => {
                let place = self.place(*value);
                let value_span = self.expression(*value).span;
                let place = if self.current.is_some() && self.callee_needs_share(*value, &place) {
                    let ty = self.place_type(&place);
                    let share = self.new_temporary(ty, value_span);
                    self.share_into(Place::local(share), place, value_span);
                    Place::local(share)
                } else {
                    place
                };
                Callee::Value(place, value_span)
            }
            TreeCallee::Dispatched(dispatch) => Callee::Dispatched(dispatch.clone()),
        };
        let count = call.arguments.len();
        // What each omitted argument's generator borrows of the arguments before it.
        let generator_reads: Vec<(usize, DefaultInputs)> = call
            .arguments
            .iter()
            .enumerate()
            .filter_map(|(index, argument)| match argument {
                Argument::Default(inputs) => {
                    Some((index, generator_inputs(&call.parameters[index].1, *inputs)))
                }
                Argument::Written(_) => None,
            })
            .collect();
        let mut operands: Vec<Option<Operand>> = vec![None; count];
        let mut pending = None;
        let mut receiver_borrowed = false;
        // The receiver follows the context argument, if any (D9 of `receiver-lambdas`).
        let receiver_index = usize::from(call.has_context);
        // A receiver written after an argument (`a in b` is `b.contains(a)`, D4 of
        // `operator-conventions`) is evaluated and borrowed in its turn.
        let receiver_first = call
            .evaluation_order
            .iter()
            .find(|&&index| !(call.has_context && index == 0))
            == Some(&receiver_index);
        if call.has_receiver && receiver_first {
            if let Some(Argument::Written(receiver)) = call.arguments.get(receiver_index) {
                pending = self.receiver_place(*receiver);
                // A receiver reached through a `?.` test is borrowed right after its test, so
                // that no argument can change the value tested (`n?.push(clear(&mut n))`).
                if let Some(receiver) = pending
                    .take_if(|receiver| receiver.place.projections.contains(&Projection::Payload))
                {
                    operands[receiver_index] =
                        Some(self.borrow_receiver(call, receiver_index, receiver));
                    receiver_borrowed = true;
                }
            }
        }
        for &index in &call.evaluation_order {
            if index == receiver_index && (pending.is_some() || receiver_borrowed) {
                continue;
            }
            let Argument::Written(value) = call.arguments[index] else {
                panic!("internal error: call evaluates an omitted argument");
            };
            if call.has_receiver && !receiver_first && index == receiver_index {
                if let Some(receiver) = self.receiver_place(value) {
                    operands[index] = Some(self.borrow_receiver(call, index, receiver));
                    continue;
                }
            }
            let borrowed_by_default = generator_reads
                .iter()
                .any(|&(default, inputs)| default > index && inputs.reads(index));
            // A composable closure written as an argument is keyed by its call (D5 of
            // `compose-transform`).
            let callee_name = match &call.callee {
                TreeCallee::Function(path) | TreeCallee::External(path) => path.to_string(),
                TreeCallee::Dispatched(dispatch) => dispatch.member.to_string(),
                TreeCallee::Builtin(builtin) => builtin.name().to_string(),
                TreeCallee::Value(_) => "<value>".to_string(),
            };
            self.record_closure_argument(value, &callee_name, index);
            // An argument the composition keeps: a temporary or a whole owned local moved into
            // it, or a place reached through a share it keeps (D3, D4 and D12 of
            // `composable-arguments-outlive`).
            match call.keep(index) {
                Some(ArgumentKeep::Moved) => {
                    operands[index] = Some(self.kept_argument(value));
                    continue;
                }
                Some(ArgumentKeep::Share { at }) => {
                    let operand = self.argument(value, borrowed_by_default);
                    self.keep_share(&operand, value, at);
                    operands[index] = Some(operand);
                    continue;
                }
                _ => {}
            }
            // D10 of `shared-function-values`: in a composable body, a capturing owning lambda
            // written as an argument of a composable call or of a modifier is built in the frame
            // and memoized through `Rvalue::Keep`, returning the kept heap object when equal.
            if self.is_compose
                && !self.explicit_groups
                && !call.is_inline_parameter(index)
                && is_memoizable_call(call, ty)
                && is_memoizable_lambda(self.tree, value)
            {
                operands[index] = Some(self.memoized_lambda_argument(value));
                continue;
            }
            // A setter's value is an assignment's: evaluated in a scope of its own, whose
            // accesses end before the setter runs when it holds no borrow, so a getter lending
            // the field the setter replaces no longer holds it (D6 of
            // `mutable-fields-through-references`, D4 of `writable-extension-properties`). So
            // is any argument that holds no borrow and borrows a guarded field to compute its
            // value: `s.rename(s.name + "!")` reads `name` before `rename` writes it.
            let setter_value = call.operator == Some(SpelledOperator::Assign) && index + 1 == count;
            let argument_ty = &self.expression(value).ty;
            // A keeper (a `Modifier`) holds the borrows of the calls that made it, which the
            // accesses taken for it may protect.
            let isolable = holds_no_borrow(argument_ty) && !argument_ty.contains_keeper(self.types);
            if setter_value || (isolable && self.borrows_guarded_field(value)) {
                operands[index] = Some(self.isolated_argument(value, borrowed_by_default));
                continue;
            }
            operands[index] = Some(self.argument(value, borrowed_by_default));
        }
        if let Some(pending) = pending {
            operands[receiver_index] = Some(self.borrow_receiver(call, receiver_index, pending));
        }
        for &(index, inputs) in &generator_reads {
            let operand = self.default_argument(call, index, inputs, &operands, span);
            operands[index] = Some(operand);
        }
        if self.current.is_none() {
            return;
        }
        let arguments: Vec<Operand> = operands
            .into_iter()
            .map(|operand| operand.expect("every argument is evaluated"))
            .collect();
        // `a in r` on a `Range` is a test of the range's bounds, with no call (D8 of
        // `operator-conventions`).
        if let (TreeCallee::Builtin(BuiltinFunction::RangeContains), [range, element]) =
            (&call.callee, arguments.as_slice())
        {
            let destination = self.destination_or_temporary(destination, ty, span);
            let range_ty = call.parameters[0].1.clone();
            self.range_contains(destination, range.clone(), range_ty, element.clone(), span);
            return;
        }
        // A function value called in place through a guarded field is borrowed for the call:
        // a write of the field while it runs would free the closure running (D3 of
        // `mutable-fields-through-references`).
        if let Callee::Value(place, value_span) = &callee {
            self.begin_call_value_accesses(place, *value_span);
        }
        let parameters = call.parameters.iter().map(|(_, ty)| ty.clone()).collect();
        let destination = self.destination_or_temporary(destination, ty, span);
        self.call_access_scope = access_scope;
        self.call_inline_parameters = call.inline_parameters.clone();
        self.emit_call(
            callee,
            arguments,
            parameters,
            call.parameter_kinds.clone(),
            call.type_arguments.clone(),
            destination,
            call.is_compose,
            *ty != Type::Nothing,
            span,
        );
    }

    /// Ends the current block with a call, continuing in a new block unless the callee never
    /// returns.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_call(
        &mut self,
        callee: Callee,
        arguments: Vec<Operand>,
        parameters: Vec<Type>,
        parameter_kinds: Vec<ParameterKind>,
        type_arguments: Vec<Type>,
        destination: Place,
        is_compose: bool,
        returns: bool,
        span: Span,
    ) {
        let access_scope = self.call_access_scope.take();
        let inline_parameters = std::mem::take(&mut self.call_inline_parameters);
        if self.current.is_none() {
            return;
        }
        // A call of a function annotated `@TrackCaller` passes its location last (D6 of
        // `library-state`).
        let (mut arguments, mut parameters, mut parameter_kinds) =
            (arguments, parameters, parameter_kinds);
        // A member that tracks its caller is passed it through its table too: every override
        // of it receives it (`state-objects` D10).
        let tracked = match &callee {
            Callee::Function(path) | Callee::External(path) => Some(path),
            Callee::Dispatched(dispatch) => Some(&dispatch.member),
            _ => None,
        };
        if tracked.is_some_and(|path| self.file.tracked.contains(path)) {
            arguments.push(Operand::Constant(Constant::CallerLocation));
            parameters.push(Type::Long);
            parameter_kinds.push(ParameterKind::Plain);
        }
        // The object a constructor allocates is created where the constructor was called
        // (D12 of `classes`).
        if let (Callee::Builtin(BuiltinFunction::ObjectAllocate { .. }), Some(site)) =
            (&callee, self.creation_site)
        {
            arguments.push(Operand::Copy(Place::local(site), span));
            parameters.push(Type::Long);
            parameter_kinds.push(ParameterKind::Plain);
        }
        for argument in &arguments {
            self.record_operand_moved(argument);
        }
        // What the callee leaves held with a result that can hold a borrow, the caller ends
        // where the result's scope ends (D5 of `mutable-fields-through-references`).
        let bracket = (returns && self.brackets_call(&callee, &destination))
            .then(|| self.begin_call_bracket(access_scope, &destination, span));
        let target = returns.then(|| self.new_block());
        // What a constructor or an initializer of a class owns of its parameters, from its
        // declaration (D3 of `count-optimizer`).
        let owned_parameters = match &callee {
            Callee::Function(path) if !arguments.is_empty() => {
                crate::OwnedParameters::of_function(self.types, path)
            }
            _ => crate::OwnedParameters::None,
        };
        let kind = TerminatorKind::Call {
            callee,
            arguments,
            parameters,
            parameter_kinds,
            inline_parameters,
            type_arguments,
            destination: destination.clone(),
            target,
            is_compose,
            owned_parameters,
        };
        self.terminate(kind, span);
        self.current = target;
        if let Some(bracket) = bracket {
            self.end_call_bracket(bracket, &destination, span);
        }
    }

    /// The borrow of the receiver `pending` of `call`, its argument `index`, in a temporary.
    fn borrow_receiver(&mut self, call: &Call, index: usize, pending: PendingReceiver) -> Operand {
        let receiver_ty = call
            .parameter_type(index)
            .expect("a receiver is the first parameter after the context");
        let local = self.new_temporary(receiver_ty, pending.span);
        let rvalue = Rvalue::Borrow {
            mutable: pending.mutable,
            origin: BorrowOrigin::Receiver,
            place: pending.place,
        };
        // The receiver of a call whose result a binding holds is held as long as the binding,
        // since the result may borrow it (D5 of `mutable-fields-through-references`).
        self.pending_access_scope = self.extended_accesses.remove(&pending.id);
        self.assign(Place::local(local), rvalue, pending.span);
        self.pending_access_scope = None;
        Operand::Move(Place::local(local), pending.span)
    }

    /// Evaluates the place of a receiver that is borrowed after the arguments, or returns `None`
    /// for a receiver evaluated as an ordinary argument: one the call moves or copies, which is
    /// moved or copied before the arguments (D10 of `borrowck-moves`).
    fn receiver_place(&mut self, receiver: ExpressionId) -> Option<PendingReceiver> {
        let span = self.expression(receiver).span;
        match self.expression(receiver).kind {
            ExpressionKind::Borrow {
                mutable,
                origin: TreeBorrowOrigin::Receiver,
                place,
            } => {
                let place = self.place(place);
                Some(PendingReceiver {
                    id: receiver,
                    mutable,
                    place,
                    span,
                })
            }
            _ => None,
        }
    }

    /// A capturing owning lambda argument memoized by the composition (`shared-function-values`
    /// D10): builds the candidate in a temporary, hands it to [`Rvalue::Keep`] to compare in the
    /// frame and promote on a change, and applies any outer nullable/subtype/box coercions.
    fn memoized_lambda_argument(&mut self, value: ExpressionId) -> Operand {
        let expression = self.expression(value);
        let (ty, span) = (expression.ty.clone(), expression.span);
        match expression.kind.clone() {
            ExpressionKind::Coerce { value: inner, kind } => {
                let operand = self.memoized_lambda_argument(inner);
                let rvalue = match kind {
                    CoercionKind::WrapNullable => Rvalue::WrapNullable(operand),
                    CoercionKind::Box => Rvalue::Box(operand),
                    _ => Rvalue::Subtype(operand),
                };
                let local = self.new_temporary(ty, span);
                self.assign(Place::local(local), rvalue, span);
                Operand::Move(Place::local(local), span)
            }
            _ => {
                let candidate = self.new_temporary(ty.clone(), span);
                self.expression_into(Some(&Place::local(candidate)), value);
                let operand = Operand::Move(Place::local(candidate), span);
                let kept = self.new_temporary(ty, span);
                self.assign(Place::local(kept), Rvalue::Keep(operand), span);
                Operand::Move(Place::local(kept), span)
            }
        }
    }

    /// The argument `value` of a reference type that the composition keeps (D4 and D12 of
    /// `composable-arguments-outlive`): the value its borrow lends, evaluated into a temporary
    /// and moved into the composition, which gives the reference, then the argument's
    /// coercions.
    fn kept_argument(&mut self, value: ExpressionId) -> Operand {
        let expression = self.expression(value);
        let (ty, span) = (expression.ty.clone(), expression.span);
        match expression.kind.clone() {
            ExpressionKind::Coerce { value: inner, kind } => {
                let operand = self.kept_argument(inner);
                let rvalue = match kind {
                    CoercionKind::WrapNullable => Rvalue::WrapNullable(operand),
                    _ => Rvalue::Subtype(operand),
                };
                let local = self.new_temporary(ty, span);
                self.assign(Place::local(local), rvalue, span);
                Operand::Move(Place::local(local), span)
            }
            ExpressionKind::Borrow { place, .. } => {
                let held = match self.expression(place).kind.clone() {
                    ExpressionKind::Temporary { value: held } => held,
                    _ => place,
                };
                let held_expression = self.expression(held);
                let (held_ty, held_span) = (held_expression.ty.clone(), held_expression.span);
                let is_place = held_expression.kind.is_place();
                let temporary = self.new_temporary(held_ty.clone(), held_span);
                // A place that holds an object keeps it: the composition is given another
                // reference to the object (D22 of `classes`).
                if is_place
                    && (self.is_object_reference(&held_ty) || held_ty.is_counted_reference())
                {
                    let place = self.place(held);
                    self.share_into(Place::local(temporary), place, held_span);
                } else {
                    self.expression_into(Some(&Place::local(temporary)), held);
                }
                let operand = Operand::Move(Place::local(temporary), held_span);
                let local = self.new_temporary(ty, span);
                self.assign(Place::local(local), Rvalue::Keep(operand), span);
                Operand::Move(Place::local(local), span)
            }
            // A reference to a place that holds an object, given as it is: the composition
            // keeps another reference to the object read through it (D22 of `classes`).
            _ => match &ty {
                Type::Reference { inner, .. }
                    if self.is_object_reference(inner) || inner.is_counted_reference() =>
                {
                    let inner = inner.as_ref().clone();
                    let reference = self.operand(value);
                    let held = self.new_temporary(ty.clone(), span);
                    self.assign(Place::local(held), Rvalue::Use(reference), span);
                    let temporary = self.new_temporary(inner, span);
                    let place = Place::local(held).project(Projection::Deref);
                    self.share_into(Place::local(temporary), place, span);
                    let operand = Operand::Move(Place::local(temporary), span);
                    let local = self.new_temporary(ty, span);
                    self.assign(Place::local(local), Rvalue::Keep(operand), span);
                    Operand::Move(Place::local(local), span)
                }
                _ => self.argument(value, false),
            },
        }
    }

    /// Keeps a share of the `Rc` the argument `value`, lowered to `operand`, reaches at the
    /// typed-tree place `at` (D3 of `composable-arguments-outlive`): the place of the borrow
    /// that made the operand, shortened by the steps from its typed-tree place down to `at`.
    fn keep_share(&mut self, operand: &Operand, value: ExpressionId, at: ExpressionId) {
        let Some(block) = self.current else {
            return;
        };
        let span = self.expression(value).span;
        // The steps between the argument's borrowed place and `at`, each one projection.
        let mut node = value;
        let mut steps = None;
        loop {
            match &self.expression(node).kind {
                ExpressionKind::Coerce { value, .. } => node = *value,
                ExpressionKind::Borrow { place, .. } => {
                    let mut current = *place;
                    let mut count = 0;
                    while current != at {
                        current = match &self.expression(current).kind {
                            ExpressionKind::Field { base, .. } => *base,
                            ExpressionKind::Deref { pointer } => *pointer,
                            ExpressionKind::NonNullPayload { nullable } => *nullable,
                            ExpressionKind::SmartCast { place } => *place,
                            ExpressionKind::PropertyPayload { storage, .. } => *storage,
                            _ => break,
                        };
                        count += 1;
                    }
                    if current == at {
                        steps = Some(count);
                    }
                    break;
                }
                _ => break,
            }
        }
        let Some(steps) = steps else {
            panic!("internal error: a shared argument whose share is not on its place");
        };
        // The borrow that made the operand, through the coercions applied to it.
        let mut local = match operand {
            Operand::Move(place, _) | Operand::Copy(place, _) => place.local,
            Operand::Constant(_) => return,
        };
        let statements = &self.blocks[block.0 as usize].statements;
        let mut borrowed = None;
        for statement in statements.iter().rev() {
            let crate::mir::StatementKind::Assign(target, rvalue) = &statement.kind else {
                continue;
            };
            if target.as_local() != Some(local) {
                continue;
            }
            match rvalue.as_ref() {
                Rvalue::Borrow { place, .. } => {
                    borrowed = Some(place.clone());
                    break;
                }
                Rvalue::Use(Operand::Move(place, _) | Operand::Copy(place, _))
                | Rvalue::WrapNullable(Operand::Move(place, _) | Operand::Copy(place, _))
                | Rvalue::Subtype(Operand::Move(place, _) | Operand::Copy(place, _)) => {
                    local = place.local;
                }
                _ => break,
            }
        }
        let Some(mut place) = borrowed else {
            panic!("internal error: a shared argument not made by a borrow");
        };
        let length = place.projections.len().saturating_sub(steps);
        place.projections.truncate(length);
        assert!(
            matches!(self.place_type(&place), Type::Rc(_)),
            "internal error: the share of an argument is not an `Rc` place"
        );
        self.push_statement(crate::mir::StatementKind::KeepShare(place), span);
    }

    /// A written argument evaluated in a scope of its own when its type holds no borrow, so the
    /// accesses taken while evaluating it end with it; otherwise as [`Self::argument`].
    fn isolated_argument(&mut self, value: ExpressionId, borrowed_by_default: bool) -> Operand {
        let expression = self.expression(value);
        let (ty, span) = (expression.ty.clone(), expression.span);
        if !holds_no_borrow(&ty) || self.current.is_none() {
            return self.argument(value, borrowed_by_default);
        }
        let local = self.new_temporary(ty, span);
        self.push_scope(span);
        self.expression_into(Some(&Place::local(local)), value);
        self.pop_scope();
        Operand::Move(Place::local(local), span)
    }

    /// A written argument, in a temporary unless it is a constant that no default generator
    /// borrows.
    fn argument(&mut self, value: ExpressionId, borrowed_by_default: bool) -> Operand {
        let expression = self.expression(value);
        let (ty, span) = (expression.ty.clone(), expression.span);
        let operand = self.operand(value);
        match &operand {
            Operand::Constant(_) if !borrowed_by_default => operand,
            Operand::Move(place, _)
                if place
                    .as_local()
                    .is_some_and(|local| self.is_temporary_of_innermost_scope(local)) =>
            {
                operand
            }
            _ => {
                let local = self.new_temporary(ty, span);
                self.assign(Place::local(local), Rvalue::Use(operand), span);
                Operand::Move(Place::local(local), span)
            }
        }
    }

    /// The value of the omitted argument `index` of `call`: a call of its generator with shared
    /// borrows of the context, the receiver and the earlier arguments among `inputs`, and, for
    /// a reference parameter, a mutable borrow of a `null` slot that lives until the end of the
    /// caller's temporary scope (D11, and D26 of `ui-toolkit`).
    fn default_argument(
        &mut self,
        call: &Call,
        index: usize,
        inputs: DefaultInputs,
        operands: &[Option<Operand>],
        span: Span,
    ) -> Operand {
        let function = match &call.callee {
            TreeCallee::Function(function) => function.clone(),
            _ => panic!("internal error: an omitted argument of a function value or a built-in"),
        };
        let function = &function;
        // The generator is as generic as its function: it is called with the call's type
        // arguments, its parameters are declared, and the caller's temporaries are substituted.
        let (name, declared_ty) = call.parameters[index].clone();
        let parameter_ty = declared_ty.substitute(&call.type_arguments);
        let mut arguments = Vec::new();
        let mut parameters = Vec::new();
        for (earlier, operand) in operands.iter().enumerate().take(index) {
            if !inputs.reads(earlier) {
                continue;
            }
            let declared_earlier = call.parameters[earlier].1.clone();
            let earlier_ty = declared_earlier.substitute(&call.type_arguments);
            let place = match operand {
                Some(Operand::Move(place, _)) => place.clone(),
                _ if self.current.is_none() => return Operand::Constant(Constant::Unit),
                _ => panic!(
                    "internal error: argument {} is not held in a temporary",
                    earlier
                ),
            };
            let borrow = self.new_temporary(shared(earlier_ty.clone()), span);
            let rvalue = Rvalue::Borrow {
                mutable: false,
                origin: BorrowOrigin::Default,
                place,
            };
            self.assign(Place::local(borrow), rvalue, span);
            arguments.push(Operand::Move(Place::local(borrow), span));
            parameters.push(shared(declared_earlier));
        }
        let mut kept_slot = None;
        if let Some(slot_ty) = slot_type(&parameter_ty) {
            let slot = self.new_temporary(slot_ty.clone(), span);
            kept_slot = Some((slot, slot_ty.clone()));
            let null = Rvalue::Use(Operand::Constant(Constant::Null(slot_ty.clone())));
            self.assign(Place::local(slot), null, span);
            let slot_reference = Type::Reference {
                mutable: true,
                inner: Box::new(slot_ty),
            };
            let borrow = self.new_temporary(slot_reference.clone(), span);
            let rvalue = Rvalue::Borrow {
                mutable: true,
                origin: BorrowOrigin::Default,
                place: Place::local(slot),
            };
            self.assign(Place::local(borrow), rvalue, span);
            arguments.push(Operand::Move(Place::local(borrow), span));
            let declared_slot = slot_type(&declared_ty).expect("a reference parameter");
            parameters.push(Type::Reference {
                mutable: true,
                inner: Box::new(declared_slot),
            });
        }
        let result = self.new_temporary(parameter_ty.clone(), span);
        let callee = Callee::Default {
            function: function.clone(),
            parameter: index - usize::from(call.has_receiver) - usize::from(call.has_context),
            name: name.unwrap_or_default(),
        };
        let parameter_kinds = vec![ParameterKind::Plain; parameters.len()];
        self.emit_call(
            callee,
            arguments,
            parameters,
            parameter_kinds,
            call.type_arguments.clone(),
            Place::local(result),
            false,
            true,
            span,
        );
        // The default of a reference parameter of a composable lives in its slot, which the
        // composition keeps; the argument borrows the slot's payload where it is kept (D4 of
        // `composable-arguments-outlive`).
        match (call.keep(index), kept_slot) {
            (Some(ArgumentKeep::Moved), Some((slot, slot_ty))) if self.current.is_some() => {
                let kept = self.new_temporary(shared(slot_ty), span);
                let operand = Operand::Move(Place::local(slot), span);
                self.assign(Place::local(kept), Rvalue::Keep(operand), span);
                let argument = self.new_temporary(parameter_ty, span);
                let place = Place::local(kept)
                    .project(Projection::Deref)
                    .project(Projection::Payload);
                let rvalue = Rvalue::Borrow {
                    mutable: false,
                    origin: BorrowOrigin::Argument,
                    place,
                };
                self.assign(Place::local(argument), rvalue, span);
                Operand::Move(Place::local(argument), span)
            }
            _ => Operand::Move(Place::local(result), span),
        }
    }

    /// A construction of struct `structure` leaving fields out (D2 of `struct-field-defaults`):
    /// the written values in source order, each in a temporary unless it is a constant no
    /// default borrows, then each omitted field's generator in field order with shared borrows
    /// of the earlier values its default reads, then the struct, as a call evaluates its
    /// arguments and defaults.
    pub(super) fn lower_construction_with_defaults(
        &mut self,
        destination: Option<&Place>,
        structure: &NominalId,
        fields: &[ConstructField],
        evaluation_order: &[usize],
        ty: &Type,
        span: Span,
    ) {
        let type_arguments = match ty {
            Type::Struct { arguments, .. } => arguments.clone(),
            _ => Vec::new(),
        };
        let generator_reads: Vec<(usize, DefaultInputs)> = fields
            .iter()
            .enumerate()
            .filter_map(|(index, field)| match field.value {
                Argument::Default(inputs) => Some((index, generator_inputs(&field.ty, inputs))),
                Argument::Written(_) => None,
            })
            .collect();
        let mut operands: Vec<Option<Operand>> = vec![None; fields.len()];
        for &index in evaluation_order {
            let Argument::Written(value) = fields[index].value else {
                panic!("internal error: a construction evaluates an omitted field");
            };
            let borrowed_by_default = generator_reads
                .iter()
                .any(|&(default, inputs)| default > index && inputs.reads(index));
            operands[index] = Some(self.argument(value, borrowed_by_default));
        }
        for &(index, inputs) in &generator_reads {
            let operand = self.field_default(
                structure,
                fields,
                index,
                inputs,
                &type_arguments,
                &operands,
                span,
            );
            operands[index] = Some(operand);
        }
        if self.current.is_none() {
            return;
        }
        let operands = operands
            .into_iter()
            .map(|operand| operand.expect("every field is evaluated"))
            .collect();
        let kind = AggregateKind::Struct {
            id: structure.clone(),
            arguments: type_arguments,
        };
        let destination = self.destination_or_temporary(destination, ty, span);
        self.assign(destination, Rvalue::Aggregate(kind, operands), span);
    }

    /// The value of the omitted field `index` of a construction of `structure`: a call of the
    /// generator of its default, the default of parameter `index` of the struct's constructor,
    /// with shared borrows of the earlier values among `inputs` (D2 of
    /// `struct-field-defaults`). Fields hold no borrow, so the generator takes no slot.
    #[allow(clippy::too_many_arguments)]
    fn field_default(
        &mut self,
        structure: &NominalId,
        fields: &[ConstructField],
        index: usize,
        inputs: DefaultInputs,
        type_arguments: &[Type],
        operands: &[Option<Operand>],
        span: Span,
    ) -> Operand {
        let mut arguments = Vec::new();
        let mut parameters = Vec::new();
        for (earlier, operand) in operands.iter().enumerate().take(index) {
            if !inputs.reads(earlier) {
                continue;
            }
            let declared = fields[earlier].ty.clone();
            let place = match operand {
                Some(Operand::Move(place, _)) => place.clone(),
                _ if self.current.is_none() => return Operand::Constant(Constant::Unit),
                _ => panic!(
                    "internal error: field {} is not held in a temporary",
                    earlier
                ),
            };
            let borrow = self.new_temporary(shared(declared.substitute(type_arguments)), span);
            let rvalue = Rvalue::Borrow {
                mutable: false,
                origin: BorrowOrigin::Default,
                place,
            };
            self.assign(Place::local(borrow), rvalue, span);
            arguments.push(Operand::Move(Place::local(borrow), span));
            parameters.push(shared(declared));
        }
        let result = self.new_temporary(fields[index].ty.substitute(type_arguments), span);
        let callee = Callee::Default {
            function: DeclarationPath::constructor(structure),
            parameter: index,
            name: fields[index].name.clone().unwrap_or_default(),
        };
        let parameter_kinds = vec![ParameterKind::Plain; parameters.len()];
        self.emit_call(
            callee,
            arguments,
            parameters,
            parameter_kinds,
            type_arguments.to_vec(),
            Place::local(result),
            false,
            true,
            span,
        );
        Operand::Move(Place::local(result), span)
    }

    /// Evaluates the root temporary of a generator's borrowed default into the caller's slot
    /// `slot` (of type `R?`), returning the place the default borrows: the slot's payload, or
    /// the slot itself when the temporary is nullable (D11). The slot is `null` on entry, so it
    /// is written without a drop.
    pub(super) fn fill_slot(
        &mut self,
        slot: Place,
        value: ExpressionId,
        ty: &Type,
        span: Span,
    ) -> Place {
        if self.place_type(&slot) == *ty {
            self.expression_into(Some(&slot), value);
            slot
        } else {
            let operand = self.operand(value);
            self.assign(slot.clone(), Rvalue::WrapNullable(operand), span);
            slot.project(Projection::Payload)
        }
    }

    /// The temporary at the root of the place a default value borrows, under its coercions, a
    /// `BorrowContents` chain and its argument or written borrow (D11).
    fn slot_root(&self, default: ExpressionId) -> Option<ExpressionId> {
        let mut id = default;
        loop {
            match self.expression(id).kind {
                ExpressionKind::Coerce { value, .. } => id = value,
                ExpressionKind::SafeNavigation {
                    chain,
                    origin: SafeNavigationOrigin::BorrowContents,
                } => id = chain,
                ExpressionKind::Borrow {
                    origin: TreeBorrowOrigin::Argument | TreeBorrowOrigin::Written,
                    place,
                    ..
                } => {
                    id = place;
                    break;
                }
                _ => return None,
            }
        }
        loop {
            match self.expression(id).kind {
                ExpressionKind::Field { base, .. } => id = base,
                ExpressionKind::NonNullPayload { nullable } => id = nullable,
                ExpressionKind::SmartCast { place } => id = place,
                ExpressionKind::PropertyPayload { storage, .. } => id = storage,
                ExpressionKind::Temporary { .. } => return Some(id),
                _ => return None,
            }
        }
    }
}

impl<'a> Builder<'a> {
    /// The generator of the default value `default` of declared parameter `index` of
    /// `function`: its arguments are shared borrows of the context, `this` and the earlier
    /// parameters that the default reads ([`generator_inputs`]), whose bindings are their
    /// dereferences, plus the caller's slot for a reference parameter (D11, and D26 of
    /// `ui-toolkit`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn lower_default(
        file: &'a TypedFile,
        types: &'a TypeTable,
        bodies: &'a mut BodySlots,
        function: &FunctionItem,
        id: BodyId,
        index: usize,
        receiver_count: usize,
        default: ExpressionId,
    ) -> Body {
        let tree = &file.bodies[function.body];
        let (name, parameter_ty) = function.parameters[index].clone();
        let span = tree.expressions[default].span;
        let owner = BodyOwner::Default {
            function: function.path.clone(),
            parameter: index,
            name,
        };
        let mut builder = Builder::new(file, types, bodies, tree, id, owner, span);
        builder.type_parameters = function.type_parameters.clone();
        builder.set_return_type(parameter_ty.clone(), span);
        let declared_inputs = function
            .default_inputs
            .get(index)
            .copied()
            .unwrap_or(DefaultInputs::ALL);
        let inputs = generator_inputs(&parameter_ty, declared_inputs);
        for (position, &parameter) in tree.parameters[..receiver_count + index].iter().enumerate() {
            if !inputs.reads(position) {
                continue;
            }
            let local = &tree.locals[parameter];
            let argument = builder.add_argument(
                shared(local.ty.clone()),
                Some(local.name.clone()),
                Some(parameter),
                local.span,
            );
            builder.locals[argument].is_inline_parameter = local.is_inline_parameter;
            builder
                .bindings
                .insert(parameter, Self::deref(Place::local(argument)));
        }
        if let Some(slot_ty) = slot_type(&parameter_ty) {
            let slot_reference = Type::Reference {
                mutable: true,
                inner: Box::new(slot_ty),
            };
            let slot = builder.add_argument(slot_reference, None, None, span);
            if let Some(root) = builder.slot_root(default) {
                let slot = Self::deref(Place::local(slot));
                builder.preallocated.insert(root, Preallocated::Slot(slot));
            }
        }
        builder.lower_value(default);
        builder.finish()
    }
}
