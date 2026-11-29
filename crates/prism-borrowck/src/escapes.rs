//! The escape check (D12 and D13 of `borrowck-exclusivity`, D6 of `escaping-closures`): a value
//! of function type that may hold a borrow must not escape.
//!
//! A value whose type contains a function type escapes when it is written to the return place
//! (of a function, a closure, a default value's generator, or a top-level `val`'s
//! initializer), used as an operand of an aggregate (a struct field or an enum payload),
//! written to a place with a projection (a field, or through a reference) or written to a
//! capture local, passed for an `escaping` parameter, or passed for a parameter whose declared
//! type has a type parameter outside a function type, since the generic body may store, return
//! or keep it (D7 of `generics`), which includes boxing it with `Heap(...)` (D11 of
//! `heap-boxes`). It is rejected as `EscapingClosure` (`E5007`) when, by the loan flow, it may
//! hold a loan, or the input of an argument or capture that carries loans: an `escaping`
//! argument has none (D4 of `escaping-closures`). A closure that owns its captures holds what
//! its captures' operands held, so one owning only values that hold no borrow passes, as does a
//! closure without captures. The type checker makes every closure at such a position own its
//! captures (D1), so this check is the safety net for borrows they still hold.
//!
//! A keeper (`Composition`, `Modifier`) holds the borrows of the arguments of the call that
//! made it (D12 and D13 of `composable-arguments-outlive`): it may be moved between locals and
//! returned under the elision rules, never stored where loans are not tracked (`E5007`), and
//! the value a composable keeps for a call is a loan no value holding it may take out of the
//! body. What the composition keeps (`Rvalue::Keep`) outlives the body in turn, so it may not
//! hold an unmarked function-typed parameter (references, "The Composition Keeps No Unmarked
//! Function-Typed Parameter").

use crate::borrows::{BorrowSet, Item, LoanId, LoanKind};
use crate::dataflow::Results;
use crate::error::{BorrowError, BorrowErrorKind, EscapingHolder, Label};
use crate::loan_flow::{Holdings, LoanFlow};
use crate::location::locations;
use crate::places;
use prism_ast::Span;
use prism_mir::{
    AggregateKind, Body, BodyId, BodyOwner, Callee, Capture, LocalDeclaration, LocalId, LocalKind,
    MirFile, Operand, Place, Projection, Rvalue, StatementKind, TerminatorKind,
};
use prism_typed_tree::{BuiltinFunction, Type, Widening, WideningReason};
use std::collections::{HashMap, HashSet};

/// The escapes of `body` of `file`, with the loans of the escaping values, whose end the
/// conflict check need not report again.
pub(crate) fn check_escapes(
    file: &MirFile,
    body: &Body,
    borrows: &BorrowSet,
    flow: &Results<LoanFlow>,
) -> (Vec<BorrowError>, HashSet<LoanId>) {
    let mut escaped = HashSet::new();
    let mut cursor = flow.cursor(body);
    let mut errors = Vec::new();
    let (closures, shared_from) = temporary_origins(body);
    let checker = Escapes {
        file,
        body,
        borrows,
        flow: &flow.analysis,
        closures,
        shared_from,
    };
    let function_parameters = borrows
        .inputs
        .iter()
        .any(|input| is_kept_parameter_input(&body.locals[*input]));
    for location in locations(body) {
        let Some(statement) = body.blocks[location.block]
            .statements
            .get(location.statement)
        else {
            let terminator = &body.blocks[location.block].terminator;
            let TerminatorKind::Call {
                callee,
                arguments,
                parameters,
                parameter_kinds,
                ..
            } = &terminator.kind
            else {
                continue;
            };
            // A box is an owned container that can be returned or stored anywhere, like a
            // struct (D11 of `heap-boxes`); an `escaping` parameter may be kept by the callee; a
            // generic slot's body sees a value of a type parameter.
            let position = |index: usize, parameter: &Type| -> Option<&'static str> {
                Some(
                    if *callee == Callee::Builtin(BuiltinFunction::HeapAllocate) {
                        "stored in a box here"
                    } else if *callee == Callee::Builtin(BuiltinFunction::RcAllocate) {
                        "stored in a share here"
                    } else if *callee == Callee::Builtin(BuiltinFunction::CellAllocate) {
                        "stored in a cell here"
                    } else if parameter_kinds
                        .get(index)
                        .is_some_and(|kind| kind.is_escaping())
                    {
                        "passed to an escaping parameter here"
                    } else if parameter.mentions_parameter_outside_functions() {
                        "passed to a generic parameter here"
                    } else {
                        return None;
                    },
                )
            };
            // The arguments that may escape: those of function or keeper type at an escaping
            // position. The loan flow's state is sought only when there is one, or a keeper
            // given by reference, so a body without such calls replays nothing.
            let candidates: Vec<(usize, &'static str, &Place, Type)> = arguments
                .iter()
                .zip(parameters)
                .enumerate()
                .filter_map(|(index, (operand, parameter))| {
                    let position = position(index, parameter)?;
                    let place = operand.place()?;
                    let ty = escape_candidate_type(body, file, place)?;
                    Some((index, position, place, ty))
                })
                .collect();
            let gives_keeper = parameters.iter().any(|parameter| {
                referent(parameter).is_some_and(|ty| places::contains_keeper(&ty, &file.types))
            });
            if candidates.is_empty() && !gives_keeper {
                continue;
            }
            let _ = parameter_kinds;
            let state = cursor.seek(location);
            for (index, position, place, ty) in candidates {
                let operand = &arguments[index];
                let items = flow.analysis.holds(state, place.local);
                let value = Value::Local(place.local);
                escaped.extend(checker.loans(&items));
                errors.extend(checker.escape(
                    state,
                    &items,
                    &value,
                    &ty,
                    position,
                    operand_span(operand, terminator.span),
                ));
            }
            if gives_keeper {
                errors.extend(checker.untracked_keepers(
                    state,
                    arguments,
                    parameters,
                    terminator.span,
                ));
            }
            continue;
        };
        let StatementKind::Assign(destination, rvalue) = &statement.kind else {
            continue;
        };
        // A value the composition keeps outlives the body, so it must not hold an unmarked
        // function-typed parameter, whose closure may live in its caller's frame. The loan
        // flow's state is sought only in a body that has such a parameter.
        if let Rvalue::Keep(operand) = rvalue.as_ref() {
            if let Some(place) = operand.place().filter(|_| function_parameters) {
                if escape_candidate_type(body, file, place).is_some() {
                    let state = cursor.seek(location);
                    let items = flow.analysis.holds(state, place.local);
                    errors.extend(checker.kept_parameter(
                        state,
                        &items,
                        place.local,
                        operand_span(operand, statement.span),
                    ));
                }
            }
            continue;
        }
        // The loan flow's state is sought only for a statement that may make a value escape:
        // an aggregate or box of a function or keeper operand, or a write of one where it escapes.
        let operand_escape = match rvalue.as_ref() {
            Rvalue::Aggregate(_, operands) => operands.iter().any(|operand| {
                operand
                    .place()
                    .is_some_and(|place| escape_candidate_type(body, file, place).is_some())
            }),
            Rvalue::Box(operand) => operand
                .place()
                .is_some_and(|place| escape_candidate_type(body, file, place).is_some()),
            _ => false,
        };
        if !operand_escape
            && (checker.position(destination).is_none()
                || escape_candidate_type(body, file, destination).is_none())
        {
            continue;
        }
        let state = cursor.seek(location);
        if let Rvalue::Box(operand) = rvalue.as_ref() {
            if let Some(place) = operand.place() {
                let ty = place.ty(body, &file.types);
                if places::contains_function(&ty) || places::contains_keeper(&ty, &file.types) {
                    let items = flow.analysis.holds(state, place.local);
                    escaped.extend(checker.loans(&items));
                    let value = Value::Local(place.local);
                    errors.extend(checker.escape(
                        state,
                        &items,
                        &value,
                        &ty,
                        "boxed as 'Any' here",
                        operand_span(operand, statement.span),
                    ));
                }
            }
        }
        if let Rvalue::Aggregate(kind, operands) = rvalue.as_ref() {
            let position = match kind {
                AggregateKind::Struct { .. } => "stored in a field here",
                AggregateKind::Variant { .. } => "stored in a variant here",
            };
            for operand in operands {
                let Some(place) = operand.place() else {
                    continue;
                };
                let ty = place.ty(body, &file.types);
                if !places::contains_function(&ty) && !places::contains_keeper(&ty, &file.types) {
                    continue;
                }
                let items = flow.analysis.holds(state, place.local);
                escaped.extend(checker.loans(&items));
                let value = Value::Local(place.local);
                errors.extend(checker.escape(
                    state,
                    &items,
                    &value,
                    &ty,
                    position,
                    operand_span(operand, statement.span),
                ));
            }
        }
        let ty = destination.ty(body, &file.types);
        let keeper = places::contains_keeper(&ty, &file.types);
        if !places::contains_function(&ty) && !keeper {
            continue;
        }
        let Some(position) = checker.position(destination) else {
            continue;
        };
        // A keeper's returned borrows follow the elision rules (`returns`).
        if keeper && *destination == Place::return_place() {
            continue;
        }
        let items: Vec<Item> = flow
            .analysis
            .rvalue_items(state, rvalue, location)
            .into_iter()
            .map(|item| borrows.item(item))
            .collect();
        let (value, span) = match rvalue.as_ref() {
            Rvalue::Use(operand) | Rvalue::WrapNullable(operand) | Rvalue::Subtype(operand) => (
                operand
                    .place()
                    .map_or(Value::Other, |place| Value::Local(place.local)),
                operand_span(operand, statement.span),
            ),
            Rvalue::Share(place) => (Value::Local(place.local), statement.span),
            Rvalue::Closure { body, captures } => (Value::Closure(*body, captures), statement.span),
            _ => (Value::Other, statement.span),
        };
        escaped.extend(checker.loans(&items));
        errors.extend(checker.escape(state, &items, &value, &ty, position, span));
    }
    (errors, escaped)
}

fn operand_span(operand: &Operand, otherwise: Span) -> Span {
    match operand {
        Operand::Copy(_, span) | Operand::Move(_, span) => *span,
        Operand::Constant(_) => otherwise,
    }
}

/// The escaping value, as far as the diagnostic needs it.
enum Value<'a> {
    /// A closure built at the escape, of this body, from these captures.
    Closure(BodyId, &'a [Capture]),
    /// The value of a local.
    Local(LocalId),
    Other,
}

struct Escapes<'a> {
    file: &'a MirFile,
    body: &'a Body,
    borrows: &'a BorrowSet,
    flow: &'a LoanFlow<'a>,
    /// The closure each temporary is first assigned, so finding a value's closure takes
    /// constant time at each of a body's escapes.
    closures: HashMap<LocalId, (BodyId, &'a [Capture])>,
    /// The source local each share temporary was first shared from (`_tmp = share _src`), so
    /// capture diagnostics name the user binding rather than the temporary.
    shared_from: HashMap<LocalId, LocalId>,
}

/// The closure and share-source origins of each temporary of `body`, in block and statement order.
#[allow(clippy::type_complexity)]
fn temporary_origins(
    body: &Body,
) -> (
    HashMap<LocalId, (BodyId, &[Capture])>,
    HashMap<LocalId, LocalId>,
) {
    let mut closures: HashMap<LocalId, (BodyId, &[Capture])> = HashMap::new();
    let mut shared_from: HashMap<LocalId, LocalId> = HashMap::new();
    for (_, block) in body.blocks.iter() {
        for statement in &block.statements {
            let StatementKind::Assign(place, rvalue) = &statement.kind else {
                continue;
            };
            let Some(local) = place.as_local() else {
                continue;
            };
            if body.locals[local].kind != LocalKind::Temporary {
                continue;
            }
            match rvalue.as_ref() {
                Rvalue::Closure {
                    body: closure,
                    captures,
                } => {
                    closures
                        .entry(local)
                        .or_insert((*closure, captures.as_slice()));
                }
                Rvalue::Share(source) if source.projections.is_empty() => {
                    if let Some(&closure) = closures.get(&source.local) {
                        closures.entry(local).or_insert(closure);
                    }
                    let origin = shared_from
                        .get(&source.local)
                        .copied()
                        .unwrap_or(source.local);
                    shared_from.entry(local).or_insert(origin);
                }
                _ => {}
            }
        }
    }
    (closures, shared_from)
}

impl Escapes<'_> {
    /// The loans among `items`.
    fn loans(&self, items: &[Item]) -> Vec<LoanId> {
        items
            .iter()
            .filter_map(|item| match item {
                Item::Loan(loan) => Some(*loan),
                Item::Input(_) => None,
            })
            .collect()
    }

    /// What writing a function value to `destination` does, when it is an escape.
    fn position(&self, destination: &Place) -> Option<&'static str> {
        if *destination == Place::return_place() {
            return Some(match self.body.owner {
                BodyOwner::Function(_) | BodyOwner::Closure { .. } | BodyOwner::Restart { .. } => {
                    "returned here"
                }
                BodyOwner::Value(_) => "assigned to a top-level value here",
                BodyOwner::Default { .. } => "returned as a default value here",
            });
        }
        if destination.projections.contains(&Projection::Deref) {
            return Some("written through a reference here");
        }
        if !destination.projections.is_empty() {
            return Some("stored in a field here");
        }
        (self.body.locals[destination.local].kind == LocalKind::Capture)
            .then_some("assigned to a captured variable here")
    }

    /// The captures of the closure `value` is: one built at the escape, or the closure a
    /// temporary was assigned once.
    fn closure_captures<'v>(&'v self, value: &'v Value) -> Option<(BodyId, &'v [Capture])> {
        match value {
            Value::Closure(body, captures) => Some((*body, captures)),
            Value::Local(local) => self.closures.get(local).copied(),
            _ => None,
        }
    }

    /// The owned capture of the closure `value` whose operand held `item`, with its name and
    /// the span of its first use in the closure.
    fn owning_capture(
        &self,
        state: &Holdings,
        value: &Value,
        item: Item,
    ) -> Option<(Option<String>, Span)> {
        self.owning_capture_index(state, value, item)
            .map(|(name, span, _)| (name, span))
    }

    /// [`Self::owning_capture`], with the path the closure's body widened the capture from
    /// (D10 of `path-captures`).
    fn owning_capture_index(
        &self,
        state: &Holdings,
        value: &Value,
        item: Item,
    ) -> Option<(Option<String>, Span, Option<&Widening>)> {
        let (body, captures) = self.closure_captures(value)?;
        let index = self.borrows.item_index(item);
        captures
            .iter()
            .enumerate()
            .find_map(|(position, capture)| match capture {
                // A moved input (a `&mut` reference) no longer holds its items where the closure
                // escapes, so it is matched by its local.
                Capture::Owned(Operand::Copy(place, span) | Operand::Move(place, span)) => {
                    let origin = self
                        .shared_from
                        .get(&place.local)
                        .copied()
                        .unwrap_or(place.local);
                    (self.flow.capture_items(state, capture).contains(&index)
                        || item == Item::Input(place.local)
                        || item == Item::Input(origin))
                    .then(|| {
                        let widening = self
                            .file
                            .bodies
                            .get(body)
                            .and_then(|closure| closure.capture_widenings.get(position))
                            .and_then(Option::as_ref);
                        (self.body.locals[origin].name.clone(), *span, widening)
                    })
                }
                _ => None,
            })
    }

    /// The help and note of `E5007` for a closure owning the reference `name`, of type `ty`,
    /// which its body widened from a path it could not copy (D10 of `path-captures`): a copy or
    /// clone of the path into a `val`, and why the path was not copied.
    fn widened_help(
        &self,
        name: &str,
        ty: &Type,
        widening: &Widening,
    ) -> Option<(String, Option<String>)> {
        let types = &self.file.types;
        let path = prism_typed_tree::path_text(name, ty, &widening.projections, types);
        let path_type = prism_typed_tree::path_type(ty, &widening.projections, types)?;
        let expression = path.trim_start_matches('*');
        let field = expression.rsplit('.').next().filter(|field| *field != name);
        let fresh = field.unwrap_or(if name == "m" { "k" } else { "m" });
        let help = if types.is_copy(&path_type) {
            format!(
                "copy '{}' into a 'val' before the closure and capture that instead: 'val {} = {}'",
                path, fresh, expression
            )
        } else if types.is_clone(&path_type) {
            format!(
                "clone '{}' into a 'val' before the closure and capture that instead: 'val {} = {}.clone()'",
                path, fresh, expression
            )
        } else {
            return None;
        };
        let note = match widening.reason {
            // A share read past a `var` field is not taken where the closure is built, which
            // would miss a later write of the field; a share of a value holding the field is
            // (D4 of `shared-references`).
            WideningReason::VariableField if matches!(path_type, Type::Rc(_)) => {
                let holder = widening
                    .projections
                    .split_last()
                    .and_then(|(_, rest)| prism_typed_tree::path_type(ty, rest, types));
                Some(match holder {
                    Some(holder) => format!(
                        "a closure takes a share read through a 'var' field only from an 'Rc' holding the field, and reads the field when it runs: keep the '{}' in an 'Rc' for the closure to see later writes of '{}'",
                        holder, path
                    ),
                    None => "a closure takes a share read through a reference only when no 'var' field is on the way".to_string(),
                })
            }
            WideningReason::VariableField => Some(
                "a closure copies a field read through a reference only when the field is a 'val'"
                    .to_string(),
            ),
            WideningReason::MutableReference => Some(format!(
                "'{}' is a mutable reference, whose referent may be replaced",
                name
            )),
            WideningReason::NotCopy | WideningReason::VariableBinding => None,
        };
        Some((help, note))
    }

    /// The error for a value of type `ty` holding `items` that escapes at `span` (`position`):
    /// `E5007` for a borrow it may hold.
    fn escape(
        &self,
        state: &Holdings,
        items: &[Item],
        value: &Value,
        ty: &Type,
        position: &str,
        span: Span,
    ) -> Option<BorrowError> {
        let mut error = self.error(state, items, value, position, span)?;
        // A keeper that holds borrows says so (D13 of `composable-arguments-outlive`).
        if places::contains_keeper(ty, &self.file.types) {
            let borrowed = match &error.kind {
                BorrowErrorKind::EscapingClosure { holder } => match holder {
                    EscapingHolder::Parameter(name)
                    | EscapingHolder::ClosureOwningParameter(name)
                    | EscapingHolder::ClosureOwningReference(name)
                    | EscapingHolder::ClosureBorrowing(name)
                    | EscapingHolder::Borrow(name) => name.clone(),
                    EscapingHolder::ClosureOwningBorrower { capture, .. } => capture.clone(),
                    _ => None,
                },
                _ => None,
            };
            error.kind = BorrowErrorKind::EscapingClosure {
                holder: EscapingHolder::Keeper {
                    keeper: escaping_type(ty),
                    borrowed,
                },
            };
            error.notes = vec![format!(
                "a value of '{}' holds the borrows of what made it, its content or callbacks, which loans not tracked here would let it outlive",
                escaping_type(ty)
            )];
            error.helps = vec![
                "keep it in a local of the block that owns what it borrows, or let what it borrows be shared with 'Rc', whose shares a closure owns".to_string(),
            ];
        }
        Some(error)
    }

    /// `E5007` for a value the composition keeps (`Rvalue::Keep`) that may hold an unmarked
    /// by-value parameter of function type: the parameter itself given to a composable's
    /// function reference, or a kept closure, or a local, that took it. The caller may have
    /// built that function value in its own frame, as any closure given to an unmarked
    /// parameter, so it ends with the call, while the composition calls what it keeps after
    /// the call returns (a click handler, an effect). A function reference parameter
    /// (`&() -> Unit`) is kept by the caller's composition instead, and an `escaping` one holds
    /// no borrow: both have no such input.
    fn kept_parameter(
        &self,
        state: &Holdings,
        items: &[Item],
        kept: LocalId,
        span: Span,
    ) -> Option<BorrowError> {
        let parameters: Vec<Item> = items
            .iter()
            .copied()
            .filter(|item| match item {
                Item::Input(local) => is_kept_parameter_input(&self.body.locals[*local]),
                Item::Loan(_) => false,
            })
            .collect();
        let Some(Item::Input(parameter)) = parameters.first().copied() else {
            return None;
        };
        let mut error = self.error(
            state,
            &parameters,
            &Value::Local(kept),
            "kept by the composition here",
            span,
        )?;
        let declaration = &self.body.locals[parameter];
        error.notes = vec![
            "the composition keeps this value after the call returns, to call it later, and an unmarked function-typed parameter may borrow its caller's variables, which end with the call"
                .to_string(),
        ];
        error.helps = match &declaration.name {
            Some(name) => vec![format!(
                "declare it as '{}: {}', a function reference: the caller's composition then keeps the function for as long as this call's group",
                name,
                function_reference_type(&self.file.types.written_classes(&declaration.ty))
            )],
            None => Vec::new(),
        };
        Some(error)
    }

    /// `E5007` for each keeper given by reference to a call whose other operands hold borrows,
    /// which a callee may give it (`app.c.setContent { ... }`), when the keeper is held where
    /// loans are not tracked: in a field of a struct, an element, a box's or a state's contents
    /// (D13 of `composable-arguments-outlive`). A keeper in a local, or reached through a
    /// reference parameter, is tracked by the loan flow.
    fn untracked_keepers(
        &self,
        state: &Holdings,
        arguments: &[Operand],
        parameters: &[Type],
        span: Span,
    ) -> Option<BorrowError> {
        for (index, (operand, parameter)) in arguments.iter().zip(parameters).enumerate() {
            let Some(keeper) =
                referent(parameter).filter(|ty| places::contains_keeper(ty, &self.file.types))
            else {
                continue;
            };
            let Some(place) = operand.place() else {
                continue;
            };
            let untracked = self
                .flow
                .holds(state, place.local)
                .iter()
                .any(|item| match item {
                    // Only the loans of the keeper itself say where it is held; the loans it
                    // holds (a borrow its first content took) are tracked with it.
                    Item::Loan(loan) => {
                        let place = &self.borrows.loans[*loan].place;
                        places::contains_keeper(
                            &place.ty(self.body, &self.file.types),
                            &self.file.types,
                        ) && !self.tracks_loans(place)
                    }
                    Item::Input(_) => false,
                });
            if !untracked {
                continue;
            }
            let given: Vec<Item> = arguments
                .iter()
                .zip(parameters)
                .enumerate()
                .filter(|(other, (_, parameter))| {
                    *other != index && places::carries_loans(parameter, &self.file.types)
                })
                .filter_map(|(_, (operand, _))| operand.place())
                .flat_map(|place| self.flow.holds(state, place.local))
                .collect();
            if given.is_empty() {
                continue;
            }
            return self.escape(
                state,
                &given,
                &Value::Other,
                &keeper,
                "given to a composition held in a field, an element, a box or a state here",
                operand_span(operand, span),
            );
        }
        None
    }

    /// Whether the loan flow tracks what `place` holds: every place on the way to it, from its
    /// local, carries loans.
    fn tracks_loans(&self, place: &Place) -> bool {
        let mut prefix = Place::local(place.local);
        for projection in &place.projections {
            if !places::carries_loans(&prefix.ty(self.body, &self.file.types), &self.file.types) {
                return false;
            }
            prefix.projections.push(*projection);
        }
        places::carries_loans(&prefix.ty(self.body, &self.file.types), &self.file.types)
    }

    /// The error for a value holding `items` that escapes at `span`, when it may hold a
    /// borrow: a loan, or the input of a local carrying loans.
    fn error(
        &self,
        state: &Holdings,
        items: &[Item],
        value: &Value,
        position: &str,
        span: Span,
    ) -> Option<BorrowError> {
        // Inputs first, then loans, each in order: a parameter is the likelier cause to name.
        let item = items
            .iter()
            .copied()
            .find(|item| matches!(item, Item::Input(_)))
            .or_else(|| items.first().copied())?;
        let primary = Label {
            span,
            message: position.to_string(),
        };
        let is_closure = self.closure_captures(value).is_some();
        let (holder, related, notes, helps) = match item {
            Item::Input(local) => {
                let declaration = &self.body.locals[local];
                let name = declaration.name.clone();
                let quoted = places::quoted(&name);
                let captured_widened = self.owning_capture_index(state, value, item);
                let widening = captured_widened
                    .as_ref()
                    .and_then(|(_, _, widening)| *widening);
                let captured = captured_widened.map(|(capture, at, _)| (capture, at));
                // The capture that holds the input: the input itself, or a function value that
                // holds it, such as a closure that captured it (`{ h() }` for `h = { r }`).
                let captured_label = |(capture, at): (Option<String>, Span)| Label {
                    span: at,
                    message: if capture == name {
                        format!("{} is captured here", quoted)
                    } else {
                        format!(
                            "{}, which holds {}, is captured here",
                            places::quoted(&capture),
                            quoted
                        )
                    },
                };
                let through_holder = captured
                    .as_ref()
                    .is_some_and(|(capture, _)| *capture != name);
                if places::contains_function(&declaration.ty) {
                    let mut related = Vec::new();
                    if let Some(captured) = captured {
                        related.push(captured_label(captured));
                    }
                    related.push(Label {
                        span: declaration.span,
                        message: format!("{} is a parameter here", quoted),
                    });
                    let mut notes = vec![
                        "an unmarked function-typed parameter may borrow its caller's variables"
                            .to_string(),
                    ];
                    if is_closure {
                        notes.insert(
                            0,
                            "a closure that escapes owns what it captures".to_string(),
                        );
                    }
                    let helps = match (&name, declaration.kind) {
                        (Some(name), LocalKind::Argument) => vec![format!(
                            "declare it as '{}: escaping {}' if the function may keep it",
                            name,
                            escaping_type(&self.file.types.written_classes(&declaration.ty))
                        )],
                        _ => Vec::new(),
                    };
                    let holder = if is_closure {
                        EscapingHolder::ClosureOwningParameter(name)
                    } else {
                        EscapingHolder::Parameter(name)
                    };
                    (holder, related, notes, helps)
                } else {
                    let mut related = Vec::new();
                    if let Some(captured) = captured {
                        related.push(captured_label(captured));
                    }
                    if related.is_empty() || through_holder {
                        related.push(Label {
                            span: declaration.span,
                            message: format!("{} is a parameter here", quoted),
                        });
                    }
                    let mut notes = vec![
                        "a closure that escapes owns what it captures, and a reference cannot be owned"
                            .to_string(),
                    ];
                    let mut helps = vec![format!(
                        "pass the value {} refers to instead of a reference",
                        quoted
                    )];
                    // The closure reads a path of the reference it could not copy: copy or
                    // clone that path instead (D10 of `path-captures`).
                    let widened = match (&name, widening) {
                        (Some(name), Some(widening)) if !through_holder => {
                            self.widened_help(name, &declaration.ty, widening)
                        }
                        _ => None,
                    };
                    if let Some((help, note)) = widened {
                        helps = vec![help];
                        notes.extend(note);
                    }
                    (
                        EscapingHolder::ClosureOwningReference(name),
                        related,
                        notes,
                        helps,
                    )
                }
            }
            Item::Loan(loan) => {
                let loan_data = &self.borrows.loans[loan];
                match loan_data.kind {
                    LoanKind::Capture { closure, index, .. } => {
                        let closure_body = &self.file.bodies[closure];
                        let capture = &closure_body.locals
                            [LocalId((closure_body.argument_count + 1 + index) as u32)];
                        let name = capture.name.clone();
                        let quoted = places::quoted(&name);
                        let related = vec![Label {
                            span: capture.span,
                            message: format!("{} is captured here", quoted),
                        }];
                        match self.owning_capture(state, value, item) {
                            Some((holder, _)) => {
                                let holder_quoted = places::quoted(&holder);
                                (
                                    EscapingHolder::ClosureOwningBorrower {
                                        holder,
                                        capture: name,
                                    },
                                    related,
                                    vec![format!(
                                        "{} borrows {}, so a closure that escapes cannot own it",
                                        holder_quoted, quoted
                                    )],
                                    vec![format!(
                                        "write the closure of {} where it escapes, so that it owns {}",
                                        holder_quoted, quoted
                                    )],
                                )
                            }
                            None => (
                                EscapingHolder::ClosureBorrowing(name),
                                related,
                                vec![
                                    "a closure that borrows what it captures can only be used while that is in scope"
                                        .to_string(),
                                ],
                                vec![format!(
                                    "pass {} to the closure as a parameter instead of capturing it",
                                    quoted
                                )],
                            ),
                        }
                    }
                    // A value the composition keeps for a call, which only the body may use
                    // (D12 of `composable-arguments-outlive`).
                    LoanKind::Kept => (
                        EscapingHolder::Kept,
                        vec![Label {
                            span: loan_data.span,
                            message: "the composition keeps this for the call here".to_string(),
                        }],
                        vec![
                            "a closure written in a composable body for a callback, or a value given to a composable, is kept by the composition for that call only"
                                .to_string(),
                        ],
                        vec![
                            "build the value where it is used, in the composable body that gives it to the composition"
                                .to_string(),
                        ],
                    ),
                    LoanKind::Borrow(_) | LoanKind::Access => {
                        let borrowed =
                            places::place_name(self.body, &self.file.types, &loan_data.place);
                        let borrowed_quoted = places::quoted(&borrowed);
                        let mut related = Vec::new();
                        let holder = match self.owning_capture(state, value, item) {
                            Some((holder, at)) => {
                                related.push(Label {
                                    span: at,
                                    message: format!(
                                        "{} is captured here",
                                        places::quoted(&holder)
                                    ),
                                });
                                EscapingHolder::ClosureOwningReference(holder)
                            }
                            None => EscapingHolder::Borrow(borrowed),
                        };
                        related.push(Label {
                            span: loan_data.span,
                            message: format!("{} is borrowed here", borrowed_quoted),
                        });
                        (
                            holder,
                            related,
                            vec![
                                "a value that escapes cannot hold a borrow, since it may outlive what it borrows"
                                    .to_string(),
                            ],
                            vec![format!(
                                "pass the value of {} instead of a reference to it",
                                borrowed_quoted
                            )],
                        )
                    }
                }
            }
        };
        Some(BorrowError {
            kind: BorrowErrorKind::EscapingClosure { holder },
            primary,
            related,
            notes,
            helps,
        })
    }
}

/// The type a parameter of type `ty` is declared with when it is `escaping`: a function type,
/// or a nullable one, in parentheses.
fn escaping_type(ty: &Type) -> String {
    ty.to_string()
}

/// Whether the input `declaration` is an unmarked parameter of a function type held by value,
/// or of a nullable one: what a caller may give as a closure built in its own frame. An
/// `escaping` parameter has no input at all.
fn is_kept_parameter_input(declaration: &LocalDeclaration) -> bool {
    declaration.kind == LocalKind::Argument
        && match &declaration.ty {
            Type::Fn { .. } => true,
            Type::Nullable(inner) => matches!(inner.as_ref(), Type::Fn { .. }),
            _ => false,
        }
}

/// The function reference type to declare in place of the function type `ty`, or of a
/// nullable one: `&() -> Unit`, `(&() -> Unit)?`.
fn function_reference_type(ty: &Type) -> String {
    match ty {
        Type::Nullable(inner) => format!("(&{})?", inner),
        _ => format!("&{}", ty),
    }
}

/// The type of `place` when a value of it may escape: it contains a function type or a
/// keeper. A whole local's type is tested in place, without copying it.
fn escape_candidate_type(body: &Body, file: &MirFile, place: &Place) -> Option<Type> {
    let escapes =
        |ty: &Type| places::contains_function(ty) || places::contains_keeper(ty, &file.types);
    if place.projections.is_empty() {
        let ty = &body.locals[place.local].ty;
        return escapes(ty).then(|| ty.clone());
    }
    let ty = place.ty(body, &file.types);
    escapes(&ty).then_some(ty)
}

/// What a reference type refers to, under nullables: `R` for `&R` or `(&R)?`.
fn referent(ty: &Type) -> Option<Type> {
    match ty {
        Type::Reference { inner, .. } => Some(inner.as_ref().clone()),
        Type::Nullable(inner) => referent(inner),
        _ => None,
    }
}
