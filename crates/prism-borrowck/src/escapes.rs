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
    AggregateKind, Body, BodyId, BodyOwner, Callee, Capture, LocalId, LocalKind, MirFile, Operand,
    Place, Projection, Rvalue, StatementKind, TerminatorKind,
};
use prism_typed_tree::{ArenaId, BuiltinFunction, Type, Widening, WideningReason};
use std::collections::{HashMap, HashSet};

/// The escapes of `body` of `file`, with the loans of the escaping values, whose end the
/// conflict check need not report again.
pub(crate) fn check_escapes(
    file: &MirFile,
    body: &Body,
    borrows: &BorrowSet,
    flow: &Results<LoanFlow>,
) -> (Vec<BorrowError>, HashSet<LoanId>) {
    let mut errors = check_inline_parameters(body);
    let mut escaped = HashSet::new();
    // Every non-inline, non-composable function parameter is now a keepable shared owning closure
    // (`shared-function-values` D4/D5). Until Groups 5/7 remove `@Keeper`, `CaptureMode::Pointer`,
    // and durable `&T` captures inside composable lambdas, bodies holding a `@Keeper` type, a
    // `Capture::Pointer`/`Rvalue::Keep`, or a `@Composable` function input inside a `@Composable`
    // body still run the loan-flow escape scan so composition pointers can never escape.
    let has_keeper = body
        .locals
        .iter()
        .any(|(_, decl)| places::contains_keeper(&decl.ty, &file.types));
    let has_pointer_or_keep = body.blocks.iter().any(|(_, block)| {
        block.statements.iter().any(|stmt| {
            let StatementKind::Assign(_, rvalue) = &stmt.kind else {
                return false;
            };
            match rvalue.as_ref() {
                Rvalue::Keep(_) => true,
                Rvalue::Closure { captures, .. } => captures
                    .iter()
                    .any(|capture| matches!(capture, Capture::Pointer(_))),
                _ => false,
            }
        })
    });
    let has_composable_fn_input = body
        .locals
        .iter()
        .any(|(_, decl)| places::is_composable_fn_input(file, body, decl));
    let check_composition_functions = has_pointer_or_keep || has_composable_fn_input;
    if !has_keeper && !check_composition_functions {
        return (errors, escaped);
    }
    let mut cursor = flow.cursor(body);
    let (closures, shared_from) = temporary_origins(body);
    let checker = Escapes {
        file,
        body,
        borrows,
        flow: &flow.analysis,
        closures,
        shared_from,
    };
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
                inline_parameters,
                is_compose,
                ..
            } = &terminator.kind
            else {
                continue;
            };
            // A box is an owned container that can be returned or stored anywhere, like a
            // struct (D11 of `heap-boxes`); an `escaping` parameter may be kept by the callee; a
            // generic slot's body sees a value of a type parameter.
            let keeper_position = |index: usize, parameter: &Type| -> Option<&'static str> {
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
            let is_non_composable_escape_call = !*is_compose
                && !matches!(
                    callee,
                    Callee::Composer(_)
                        | Callee::Builtin(
                            BuiltinFunction::Clone
                                | BuiltinFunction::StructurallyEqual
                                | BuiltinFunction::FunctionEquals
                                | BuiltinFunction::FunctionHash
                                | BuiltinFunction::FunctionText
                        )
                );
            // The arguments that may escape: those of keeper or composition-function type at an
            // escaping position. References to function types (`&F`, `(&F)?`) are included here
            // so a fresh borrow `&c` or kept reference passed to a generic `&T` or non-composable
            // call cannot escape composition pointers. The loan flow's state is sought only when
            // there is one, or a keeper given by reference, so a body without such calls replays
            // nothing.
            let candidates: Vec<(usize, &'static str, &Place, Type, bool)> = arguments
                .iter()
                .zip(parameters)
                .enumerate()
                .filter_map(|(index, (operand, parameter))| {
                    let place = operand.place()?;
                    let ty =
                        call_escape_candidate_type(body, file, place, check_composition_functions)?;
                    let is_keeper = places::contains_keeper(&ty, &file.types);
                    if let Some(position) = keeper_position(index, parameter) {
                        return Some((index, position, place, ty, false));
                    }
                    if !is_keeper
                        && has_composable_fn_input
                        && is_non_composable_escape_call
                        && !inline_parameters.is_inline(index)
                    {
                        return Some((
                            index,
                            "passed to a non-composable function here",
                            place,
                            ty,
                            true,
                        ));
                    }
                    None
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
            for (index, position, place, ty, composable_input_only) in candidates {
                let operand = &arguments[index];
                let items = filter_escape_items(
                    body,
                    file,
                    borrows,
                    &ty,
                    flow.analysis.holds(state, place.local),
                    composable_input_only,
                );
                if items.is_empty() {
                    continue;
                }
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
        if let StatementKind::WriteOut { slot, value } = &statement.kind {
            if let Some(place) = value.place() {
                if let Some(ty) =
                    escape_candidate_type(body, file, place, check_composition_functions)
                {
                    // A keeper's result/return flows to the caller's out-slot via `TryLoanSummary`
                    // and is checked at its final destination (`returns` or storage escape).
                    if !places::contains_keeper(&ty, &file.types) {
                        let state = cursor.seek(location);
                        let mut items = filter_escape_items(
                            body,
                            file,
                            borrows,
                            &ty,
                            flow.analysis.holds(state, place.local),
                            false,
                        );
                        // A `Result` out-slot stays inside the enclosing body: caller-passed
                        // composable inputs propagate to `result_slot` via `TryLoanSummary` so
                        // `val f = try { content } catch ...; f()` works while escaping `f` is
                        // still rejected in the enclosing body.
                        if *slot == prism_mir::TryOutSlot::Result {
                            items.retain(|item| matches!(item, Item::Loan(_)));
                        }
                        if !items.is_empty() {
                            let position = match slot {
                                prism_mir::TryOutSlot::Result => "returned from a try block here",
                                prism_mir::TryOutSlot::Return => "returned here",
                            };
                            escaped.extend(checker.loans(&items));
                            let escaping = Value::Local(place.local);
                            errors.extend(checker.escape(
                                state,
                                &items,
                                &escaping,
                                &ty,
                                position,
                                operand_span(value, statement.span),
                            ));
                        }
                    }
                }
            }
            continue;
        }
        let StatementKind::Assign(destination, rvalue) = &statement.kind else {
            continue;
        };
        if matches!(rvalue.as_ref(), Rvalue::Keep(_)) {
            continue;
        }
        // The loan flow's state is sought only for a statement that may make a value escape:
        // an aggregate or box of a keeper/composition-function operand, or a write of one where
        // it escapes.
        let operand_escape = match rvalue.as_ref() {
            Rvalue::Aggregate(_, operands) => operands.iter().any(|operand| {
                operand.place().is_some_and(|place| {
                    escape_candidate_type(body, file, place, check_composition_functions).is_some()
                })
            }),
            Rvalue::Box(operand) => operand.place().is_some_and(|place| {
                escape_candidate_type(body, file, place, check_composition_functions).is_some()
            }),
            _ => false,
        };
        if !operand_escape
            && (checker.position(destination).is_none()
                || escape_candidate_type(body, file, destination, check_composition_functions)
                    .is_none())
        {
            continue;
        }
        let state = cursor.seek(location);
        if let Rvalue::Box(operand) = rvalue.as_ref() {
            if let Some(place) = operand.place() {
                if let Some(ty) =
                    escape_candidate_type(body, file, place, check_composition_functions)
                {
                    let items = filter_escape_items(
                        body,
                        file,
                        borrows,
                        &ty,
                        flow.analysis.holds(state, place.local),
                        false,
                    );
                    if !items.is_empty() {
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
                let Some(ty) =
                    escape_candidate_type(body, file, place, check_composition_functions)
                else {
                    continue;
                };
                let items = filter_escape_items(
                    body,
                    file,
                    borrows,
                    &ty,
                    flow.analysis.holds(state, place.local),
                    false,
                );
                if items.is_empty() {
                    continue;
                }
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
        let Some(ty) = escape_candidate_type(body, file, destination, check_composition_functions)
        else {
            continue;
        };
        let keeper = places::contains_keeper(&ty, &file.types);
        let Some(position) = checker.position(destination) else {
            continue;
        };
        // A keeper's returned borrows follow the elision rules (`returns`).
        if keeper && *destination == Place::return_place() {
            continue;
        }
        let raw_items: Vec<Item> = flow
            .analysis
            .rvalue_items(state, rvalue, location)
            .into_iter()
            .map(|item| borrows.item(item))
            .collect();
        let items = filter_escape_items(body, file, borrows, &ty, raw_items, false);
        if items.is_empty() {
            continue;
        }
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
                BodyOwner::Function(_)
                | BodyOwner::Closure { .. }
                | BodyOwner::Restart { .. }
                | BodyOwner::Try { .. } => "returned here",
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
                let composable_param =
                    places::is_composable_fn_input(self.file, self.body, declaration);
                if composable_param || places::contains_function(&declaration.ty) {
                    let mut related = Vec::new();
                    if let Some(captured) = captured {
                        related.push(captured_label(captured));
                    }
                    related.push(Label {
                        span: declaration.span,
                        message: format!("{} is a parameter here", quoted),
                    });
                    let mut notes = vec![if composable_param {
                        "a composable function parameter may hold a pointer into its caller's composition"
                            .to_string()
                    } else {
                        "an unmarked function-typed parameter may borrow its caller's variables"
                            .to_string()
                    }];
                    if is_closure {
                        notes.insert(
                            0,
                            "a closure that escapes owns what it captures".to_string(),
                        );
                    }
                    let helps = if composable_param {
                        Vec::new()
                    } else {
                        match (&name, declaration.kind) {
                            (Some(name), LocalKind::Argument) => vec![format!(
                                "declare it as '{}: escaping {}' if the function may keep it",
                                name,
                                escaping_type(&self.file.types.written_classes(&declaration.ty))
                            )],
                            _ => Vec::new(),
                        }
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

fn escaping_type(ty: &Type) -> String {
    ty.to_string()
}

/// Retains only the items in `items` that must not escape for a value of type `ty`: all items
/// for a `@Keeper`, and for a function value only composition-tied items (`Capture::Pointer`,
/// `LoanKind::Kept`, or a `@Composable` function input inside a `@Composable` body).
fn filter_escape_items(
    body: &Body,
    file: &MirFile,
    borrows: &BorrowSet,
    ty: &Type,
    items: Vec<Item>,
    composable_input_only: bool,
) -> Vec<Item> {
    if places::contains_keeper(ty, &file.types) {
        return items;
    }
    items
        .into_iter()
        .filter(|item| match item {
            Item::Loan(loan) if !composable_input_only => matches!(
                borrows.loans[*loan].kind,
                LoanKind::Capture { pointer: true, .. } | LoanKind::Kept
            ),
            Item::Input(local) => places::is_composable_fn_input(file, body, &body.locals[*local]),
            _ => false,
        })
        .collect()
}

/// The type of `place` when a value of it may escape: it contains a `@Keeper` type, or (when
/// `check_composition_functions` is set) a function type. A whole local's type is tested in
/// place, without copying it.
fn escape_candidate_type(
    body: &Body,
    file: &MirFile,
    place: &Place,
    check_composition_functions: bool,
) -> Option<Type> {
    let escapes = |ty: &Type| {
        places::contains_keeper(ty, &file.types)
            || (check_composition_functions && places::contains_function(ty))
    };
    if place.projections.is_empty() {
        let ty = &body.locals[place.local].ty;
        return escapes(ty).then(|| ty.clone());
    }
    let ty = place.ty(body, &file.types);
    escapes(&ty).then_some(ty)
}

/// Whether `ty` is a function type, or a reference, nullable, `Heap<T>`, or `Rc<T>` of one.
/// Used for call arguments in `escapes.rs` so `&F` / `&(@Composable F)` / `(&F)?` passed to a
/// generic `&T` or non-composable function is checked, without altering
/// [`places::contains_function`] (which `returns.rs` and `loan_flow.rs` rely on).
fn peel_ref_contains_fn(ty: &Type) -> bool {
    match ty {
        Type::Fn { .. } => true,
        Type::Reference { inner, .. }
        | Type::Nullable(inner)
        | Type::Heap(inner)
        | Type::Rc(inner) => peel_ref_contains_fn(inner),
        _ => false,
    }
}

/// Like [`escape_candidate_type`], but for call arguments also includes references to function
/// types (`&F`, `(&F)?`, `&((F)?)`) when `check_composition_functions` is set.
fn call_escape_candidate_type(
    body: &Body,
    file: &MirFile,
    place: &Place,
    check_composition_functions: bool,
) -> Option<Type> {
    let escapes = |ty: &Type| {
        places::contains_keeper(ty, &file.types)
            || (check_composition_functions && peel_ref_contains_fn(ty))
    };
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

/// Whether `place` reads an inline parameter directly (whole, dereferenced in a default
/// generator, or narrowed through its nullable payload).
fn is_direct_inline_place(place: &Place) -> bool {
    matches!(
        place.projections.as_slice(),
        [] | [Projection::Payload] | [Projection::Deref] | [Projection::Deref, Projection::Payload]
    )
}

/// Whether `place` is a direct discriminant check of a nullable inline parameter.
fn is_direct_discriminant_place(place: &Place) -> bool {
    matches!(place.projections.as_slice(), [] | [Projection::Deref])
}

/// Extracts the direct source local of a simple forwarding rvalue (`Share`, `Use`, `Subtype`,
/// `WrapNullable`), returning `None` for any other rvalue or indirect place.
fn simple_forward_source(rvalue: &Rvalue) -> Option<LocalId> {
    let place = match rvalue {
        Rvalue::Share(place) => place,
        Rvalue::Use(operand) | Rvalue::Subtype(operand) | Rvalue::WrapNullable(operand) => {
            operand.place()?
        }
        _ => return None,
    };
    is_direct_inline_place(place).then_some(place.local)
}

/// Visits every local read by `rvalue` along with the read's span, exhaustively across all
/// `Rvalue` variants.
fn visit_rvalue_reads(rvalue: &Rvalue, fallback: Span, mut visit: impl FnMut(&Place, Span)) {
    let mut op = |operand: &Operand| {
        if let Some(place) = operand.place() {
            visit(place, operand_span(operand, fallback));
        }
    };
    match rvalue {
        Rvalue::Use(o)
        | Rvalue::Unary(_, o)
        | Rvalue::WrapNullable(o)
        | Rvalue::Subtype(o)
        | Rvalue::Box(o)
        | Rvalue::Unbox(o)
        | Rvalue::UnboxOrNull(o)
        | Rvalue::IsType(o, _)
        | Rvalue::Convert(o)
        | Rvalue::Keep(o) => op(o),
        Rvalue::Binary(_, left, right) | Rvalue::Bits(_, left, right) => {
            op(left);
            op(right);
        }
        Rvalue::Borrow { place, .. }
        | Rvalue::Discriminant(place)
        | Rvalue::Share(place)
        | Rvalue::ErrorMatches(place, _)
        | Rvalue::ErrorIsFatal(place)
        | Rvalue::TakeNullable(place) => visit(place, fallback),
        Rvalue::TryResult | Rvalue::CaughtError => {}
        Rvalue::Aggregate(_, operands) => {
            for operand in operands {
                op(operand);
            }
        }
        Rvalue::Closure { captures, .. } => {
            for capture in captures {
                match capture {
                    Capture::Borrowed(place) | Capture::Pointer(place) => visit(place, fallback),
                    Capture::Owned(operand) => {
                        if let Some(place) = operand.place() {
                            visit(place, operand_span(operand, fallback));
                        }
                    }
                }
            }
        }
        Rvalue::Template(parts) => {
            for part in parts {
                if let prism_mir::TemplatePart::Value(operand) = part {
                    op(operand);
                }
            }
        }
    }
}

/// Checks D4 of `shared-function-values`: in an `inline fun` (and its default generators),
/// every inline parameter may ONLY be called directly, null-checked (`!= null` / `== null`),
/// or passed directly as the argument of an inline parameter of another `inline fun`. Any
/// other use — storing in a local/field/property/element/cell, returning, boxing, capturing
/// in a lambda or object, passing to a non-inline / `noinline` / `crossinline` / generic
/// parameter, or flowing through a conditional/elvis — is `E5007` with help naming `noinline`.
fn check_inline_parameters(body: &Body) -> Vec<BorrowError> {
    let n = body.locals.len();
    let mut origin: Vec<Option<LocalId>> = vec![None; n];
    let mut any_inline = false;
    for (local, decl) in body.locals.iter() {
        if (decl.kind == LocalKind::Argument
            || (body.owner.is_try() && decl.kind == LocalKind::Capture))
            && decl.is_inline_parameter
        {
            origin[local.index()] = Some(local);
            any_inline = true;
        }
    }
    if !any_inline {
        return Vec::new();
    }

    // Pass 1: count writes, non-discriminant reads, discriminant reads, and simple forwarding
    // sources for every `LocalKind::Temporary`. Only a single-write, single-use temporary
    // (ignoring `Drop`/`StorageLive`/`StorageDead`, and allowing `Discriminant` reads for
    // safe navigation `f?.invoke()`) may forward an inline parameter to a valid sink.
    let mut writes = vec![0u32; n];
    let mut uses = vec![0u32; n];
    let mut disc_uses = vec![0u32; n];
    let mut forward_source: Vec<Option<LocalId>> = vec![None; n];

    for (_, block) in body.blocks.iter() {
        for statement in &block.statements {
            match &statement.kind {
                StatementKind::Assign(dest, rvalue) => {
                    if dest.projections.is_empty() {
                        let d = dest.local.index();
                        writes[d] = writes[d].saturating_add(1);
                        if body.locals[dest.local].kind == LocalKind::Temporary {
                            forward_source[d] = simple_forward_source(rvalue);
                        }
                    } else {
                        let d = dest.local.index();
                        uses[d] = uses[d].saturating_add(1);
                    }
                    if let Rvalue::Discriminant(place) = rvalue.as_ref() {
                        let p = place.local.index();
                        disc_uses[p] = disc_uses[p].saturating_add(1);
                    } else {
                        visit_rvalue_reads(rvalue, statement.span, |place, _| {
                            let p = place.local.index();
                            uses[p] = uses[p].saturating_add(1);
                        });
                    }
                }
                StatementKind::Destructure { source, parts, .. } => {
                    let s = source.index();
                    uses[s] = uses[s].saturating_add(1);
                    for (_, target) in parts {
                        let t = target.index();
                        writes[t] = writes[t].saturating_add(1);
                    }
                }
                StatementKind::WriteOut { value, .. } => {
                    if let Some(place) = value.place() {
                        let p = place.local.index();
                        uses[p] = uses[p].saturating_add(1);
                    }
                }
                StatementKind::Read(place)
                | StatementKind::KeepShare(place)
                | StatementKind::CheckInitialized { place, .. } => {
                    let p = place.local.index();
                    uses[p] = uses[p].saturating_add(1);
                }
                StatementKind::StorageLive(_)
                | StatementKind::StorageDead(_)
                | StatementKind::GroupStart(_)
                | StatementKind::GroupEnd(_)
                | StatementKind::BeginAccess { .. }
                | StatementKind::AccessDepth { .. }
                | StatementKind::EndAccesses { .. } => {}
            }
        }
        match &block.terminator.kind {
            TerminatorKind::Call {
                callee,
                arguments,
                destination,
                ..
            } => {
                if let Callee::Value(place, _) = callee {
                    let p = place.local.index();
                    uses[p] = uses[p].saturating_add(1);
                }
                for operand in arguments {
                    if let Some(place) = operand.place() {
                        let p = place.local.index();
                        uses[p] = uses[p].saturating_add(1);
                    }
                }
                if destination.projections.is_empty() {
                    let d = destination.local.index();
                    writes[d] = writes[d].saturating_add(1);
                } else {
                    let d = destination.local.index();
                    uses[d] = uses[d].saturating_add(1);
                }
            }
            TerminatorKind::SwitchInt { value, .. } => {
                if let Some(place) = value.place() {
                    let p = place.local.index();
                    uses[p] = uses[p].saturating_add(1);
                }
            }
            TerminatorKind::Remembered {
                composer,
                destination,
                ..
            } => {
                if let Some(place) = composer.place() {
                    let p = place.local.index();
                    uses[p] = uses[p].saturating_add(1);
                }
                if destination.projections.is_empty() {
                    let d = destination.local.index();
                    writes[d] = writes[d].saturating_add(1);
                } else {
                    let d = destination.local.index();
                    uses[d] = uses[d].saturating_add(1);
                }
            }
            TerminatorKind::ProtectedCall {
                captures,
                result_slot,
                return_slot,
                ..
            } => {
                for place in captures {
                    let p = place.local.index();
                    uses[p] = uses[p].saturating_add(1);
                }
                if let Some(slot) = result_slot {
                    let d = slot.index();
                    writes[d] = writes[d].saturating_add(1);
                }
                if let Some(slot) = return_slot {
                    let d = slot.index();
                    writes[d] = writes[d].saturating_add(1);
                }
            }
            TerminatorKind::Goto(_)
            | TerminatorKind::Drop { .. }
            | TerminatorKind::Return
            | TerminatorKind::Unreachable => {}
        }
    }

    // Propagate inline-parameter origin along linear chains of single-write, single-use
    // temporaries (worklist over adjacency list: O(|locals|)).
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut queue: Vec<usize> = Vec::new();
    for (local, decl) in body.locals.iter() {
        let i = local.index();
        if origin[i].is_some() {
            queue.push(i);
            continue;
        }
        let linear_temp = decl.kind == LocalKind::Temporary
            && writes[i] == 1
            && (uses[i] == 1 || (uses[i] == 0 && disc_uses[i] > 0));
        if linear_temp {
            if let Some(src) = forward_source[i] {
                if src.index() != i {
                    children[src.index()].push(i);
                }
            }
        }
    }
    while let Some(node) = queue.pop() {
        let root = origin[node];
        for &child in &children[node] {
            if origin[child].is_none() {
                origin[child] = root;
                queue.push(child);
            }
        }
    }

    // Pass 2: every semantic use of a local whose `origin` is `Some(param)` must be one of the
    // four allowed forms (direct call, discriminant check, inline parameter argument, or
    // forwarding into a linear temporary).
    let mut errors = Vec::new();
    let report = |errors: &mut Vec<BorrowError>, param: LocalId, span: Span| {
        let name = body.locals[param]
            .name
            .clone()
            .unwrap_or_else(|| "f".to_string());
        let param_span = body.locals[param].span;
        let mut related = Vec::new();
        if param_span != Span::dummy() && param_span != span {
            related.push(Label {
                span: param_span,
                message: format!("inline parameter '{}' declared here", name),
            });
        }
        errors.push(BorrowError {
            kind: BorrowErrorKind::IllegalInlineParameterUse { name: name.clone() },
            primary: Label {
                span,
                message: format!("inline parameter '{}' cannot be used here", name),
            },
            related,
            notes: vec![
                "an inline parameter of an 'inline fun' may only be called directly or passed as the argument of an inline parameter of another 'inline fun'"
                    .to_string(),
            ],
            helps: vec![format!(
                "add 'noinline' to '{}' so it can be kept or passed as a value: 'noinline {}: ...'",
                name, name
            )],
        });
    };

    for (_, block) in body.blocks.iter() {
        for statement in &block.statements {
            match &statement.kind {
                StatementKind::Assign(dest, rvalue) => {
                    if !dest.projections.is_empty() {
                        if let Some(param) = origin[dest.local.index()] {
                            report(&mut errors, param, statement.span);
                        }
                    }
                    // Allowed form 2: null check `Discriminant(place)`.
                    if let Rvalue::Discriminant(place) = rvalue.as_ref() {
                        if let Some(param) = origin[place.local.index()] {
                            if !is_direct_discriminant_place(place) {
                                report(&mut errors, param, statement.span);
                            }
                        }
                        continue;
                    }
                    // Allowed form 4: linear forwarding to a temporary whose `origin` is `Some`.
                    if dest.projections.is_empty()
                        && origin[dest.local.index()].is_some()
                        && simple_forward_source(rvalue).is_some()
                    {
                        continue;
                    }
                    visit_rvalue_reads(rvalue, statement.span, |place, span| {
                        if let Some(param) = origin[place.local.index()] {
                            report(&mut errors, param, span);
                        }
                    });
                }
                StatementKind::Destructure { source, .. } => {
                    if let Some(param) = origin[source.index()] {
                        report(&mut errors, param, statement.span);
                    }
                }
                StatementKind::WriteOut { value, .. } => {
                    if let Some(place) = value.place() {
                        if let Some(param) = origin[place.local.index()] {
                            report(&mut errors, param, operand_span(value, statement.span));
                        }
                    }
                }
                StatementKind::Read(place)
                | StatementKind::KeepShare(place)
                | StatementKind::CheckInitialized { place, .. } => {
                    if let Some(param) = origin[place.local.index()] {
                        report(&mut errors, param, statement.span);
                    }
                }
                StatementKind::StorageLive(_)
                | StatementKind::StorageDead(_)
                | StatementKind::GroupStart(_)
                | StatementKind::GroupEnd(_)
                | StatementKind::BeginAccess { .. }
                | StatementKind::AccessDepth { .. }
                | StatementKind::EndAccesses { .. } => {}
            }
        }
        let terminator = &block.terminator;
        match &terminator.kind {
            TerminatorKind::Call {
                callee,
                arguments,
                inline_parameters,
                destination,
                ..
            } => {
                // Allowed form 1: direct call `Callee::Value(place)`.
                if let Callee::Value(place, span) = callee {
                    if let Some(param) = origin[place.local.index()] {
                        if !is_direct_inline_place(place) {
                            report(&mut errors, param, *span);
                        }
                    }
                }
                // Allowed form 3: argument of an inline parameter of another `inline fun`.
                for (index, operand) in arguments.iter().enumerate() {
                    let Some(place) = operand.place() else {
                        continue;
                    };
                    if let Some(param) = origin[place.local.index()] {
                        if !(inline_parameters.is_inline(index) && is_direct_inline_place(place)) {
                            report(&mut errors, param, operand_span(operand, terminator.span));
                        }
                    }
                }
                if !destination.projections.is_empty() {
                    if let Some(param) = origin[destination.local.index()] {
                        report(&mut errors, param, terminator.span);
                    }
                }
            }
            TerminatorKind::SwitchInt { value, .. } => {
                if let Some(place) = value.place() {
                    if let Some(param) = origin[place.local.index()] {
                        report(&mut errors, param, operand_span(value, terminator.span));
                    }
                }
            }
            TerminatorKind::Remembered {
                composer,
                destination,
                ..
            } => {
                if let Some(place) = composer.place() {
                    if let Some(param) = origin[place.local.index()] {
                        report(&mut errors, param, operand_span(composer, terminator.span));
                    }
                }
                if !destination.projections.is_empty() {
                    if let Some(param) = origin[destination.local.index()] {
                        report(&mut errors, param, terminator.span);
                    }
                }
            }
            TerminatorKind::ProtectedCall { captures, .. } => {
                // Passing an inline parameter directly into an outlined `try` body is allowed;
                // the `BodyOwner::Try` body runs `check_inline_parameters` on its captures.
                for place in captures {
                    if let Some(param) = origin[place.local.index()] {
                        if !is_direct_inline_place(place) {
                            report(&mut errors, param, terminator.span);
                        }
                    }
                }
            }
            TerminatorKind::Goto(_)
            | TerminatorKind::Drop { .. }
            | TerminatorKind::Return
            | TerminatorKind::Unreachable => {}
        }
    }
    errors
}

#[cfg(test)]
mod inline_parameter_tests {
    use crate::check_file;
    use crate::test_bodies::lower;

    fn check(source: &str) -> Vec<(String, String, Vec<String>)> {
        let file = lower(source);
        let errors = check_file(&file).err().unwrap_or_default();
        errors
            .into_iter()
            .map(|e| (e.code().to_string(), e.message(), e.helps))
            .collect()
    }

    fn assert_illegal(name: &str, source: &str) {
        let errors = check(source);
        assert!(
            !errors.is_empty(),
            "expected E5007 for inline parameter '{}' in:\n{}",
            name,
            source
        );
        assert!(
            errors.iter().any(|(code, title, helps)| {
                code == "E5007"
                    && title.contains(&format!("illegal usage of inline parameter '{}'", name))
                    && helps.iter().any(|h| h.contains("noinline"))
            }),
            "expected E5007 naming '{}' and 'noinline', got {:?} for:\n{}",
            name,
            errors,
            source
        );
    }

    fn assert_ok(source: &str) {
        let errors = check(source);
        assert!(
            errors.is_empty(),
            "expected no borrow errors, got {:?} for:\n{}",
            errors,
            source
        );
    }

    #[test]
    fn valid_inline_parameter_uses() {
        assert_ok(
            "inline fun inner(g: () -> Int): Int = g()\n\
             inline fun innerOpt(g: (() -> Int)?): Int = if (g != null) g() else 0\n\
             inline fun direct(f: () -> Int): Int = f()\n\
             inline fun forward(f: () -> Int): Int = inner(f)\n\
             inline fun forwardToOpt(f: () -> Int): Int = innerOpt(f)\n\
             inline fun nullableCheck(f: (() -> Int)?): Int = if (f != null) f() else 0\n\
             inline fun nullableSafeInvoke(f: (() -> Int)?): Int = f?.invoke() ?: 0\n\
             inline fun nullableForward(f: (() -> Int)?): Int = innerOpt(f)\n",
        );
    }

    #[test]
    fn illegal_inline_parameter_uses_are_e5007() {
        // Bind to local.
        assert_illegal(
            "f",
            "inline fun a(f: () -> Int): Int { val g = f; return g() }\n",
        );
        // Return directly.
        assert_illegal("f", "inline fun a(f: () -> Int): () -> Int = f\n");
        // Store in class property.
        assert_illegal(
            "f",
            "class Box(val cb: () -> Int)\ninline fun a(f: () -> Int): Box = Box(f)\n",
        );
        // Store in struct field.
        assert_illegal(
            "f",
            "struct Box { val cb: () -> Int }\ninline fun a(f: () -> Int): Box = Box(f)\n",
        );
        // Pass to non-inline function.
        assert_illegal(
            "f",
            "fun take(g: () -> Int): Int = g()\ninline fun a(f: () -> Int): Int = take(f)\n",
        );
        // Pass to `noinline` parameter of another inline fun.
        assert_illegal(
            "f",
            "inline fun take(noinline g: () -> Int): Int = g()\ninline fun a(f: () -> Int): Int = take(f)\n",
        );
        // Pass to `crossinline` parameter of another inline fun.
        assert_illegal(
            "f",
            "inline fun take(crossinline g: () -> Int): Int = g()\ninline fun a(f: () -> Int): Int = take(f)\n",
        );
        // Pass to generic parameter.
        assert_illegal(
            "f",
            "fun <T> id(x: T): T = x\ninline fun a(f: () -> Int): Int = id(f)()\n",
        );
        // Box as Any.
        assert_illegal(
            "f",
            "fun takeAny(x: Any) {}\ninline fun a(f: () -> Int) { takeAny(f) }\n",
        );
        // Capture in owning lambda.
        assert_illegal(
            "f",
            "fun runNonInline(g: () -> Int): Int = g()\ninline fun a(f: () -> Int): Int = runNonInline { f() }\n",
        );
        // Capture in borrowing lambda (still a nested closure!).
        assert_illegal(
            "f",
            "inline fun runInline(g: () -> Int): Int = g()\ninline fun a(f: () -> Int): Int = runInline { f() }\n",
        );
        // Capture in object expression.
        assert_illegal(
            "f",
            "interface Runner { fun run(): Int }\ninline fun a(f: () -> Int): Int { val r = object : Runner { override fun run(): Int = f() }; return r.run() }\n",
        );
        // Conditional expression choosing between inline parameters.
        assert_illegal(
            "f",
            "inline fun a(c: Bool, f: () -> Int, g: () -> Int): Int = (if (c) f else g)()\n",
        );
        // Elvis choosing a fallback for nullable inline parameter.
        assert_illegal("f", "inline fun a(f: (() -> Int)?): Int = (f ?: { 0 })()\n");
        // Vararg element.
        assert_illegal(
            "f",
            "fun many(vararg fs: () -> Int): Int = fs[0]()\ninline fun a(f: () -> Int): Int = many(f)\n",
        );
        // Equality comparison on inline parameter.
        assert_illegal(
            "f",
            "inline fun a(f: () -> Int, g: () -> Int): Bool = f == g\n",
        );
        // Dead bare read.
        assert_illegal("f", "inline fun a(f: () -> Int) { f }\n");
    }

    #[test]
    fn noinline_crossinline_and_non_inline_parameters_may_be_kept() {
        assert_ok(
            "interface Runner { fun run(): Int }\n\
             class Box(val cb: () -> Int)\n\
             fun take(g: () -> Int): () -> Int = g\n\
             fun unmarked(f: () -> Int): Box { val g = f; return Box(take(g)) }\n\
             inline fun withNoinline(noinline f: () -> Int): Box { val g = f; return Box(take(g)) }\n\
             inline fun withCrossinline(crossinline f: () -> Int): Int {\n\
                 val r = object : Runner { override fun run(): Int = f() }\n\
                 val cb = { f() + r.run() }\n\
                 return cb()\n\
             }\n",
        );
    }

    #[test]
    fn inline_parameters_inside_try_blocks() {
        // Calling, forwarding to another inline parameter, and null-checking an inline parameter
        // inside a `try` / `finally` block are all accepted.
        assert_ok(
            "inline fun inner(g: () -> Int): Int = g()\n\
             inline fun runSafe(f: () -> Int): Int = try { f() } finally {}\n\
             inline fun forwardSafe(f: () -> Int): Int = try { inner(f) } finally {}\n\
             inline fun nullableSafe(f: (() -> Int)?): Int = try { if (f != null) f() else 0 } finally {}\n",
        );
        // Unmarked function parameters may be returned from `try`/`finally` cleanly.
        assert_ok("fun keep(f: () -> Int): () -> Int = try { f } finally {}\n");
        // Returning an inline parameter as the `try` result is `E5007`.
        assert_illegal(
            "f",
            "inline fun badResult(f: () -> Int): () -> Int = try { f } finally {}\n",
        );
        // Returning an inline parameter via `return f` inside `try` is `E5007`.
        assert_illegal(
            "f",
            "inline fun badReturn(f: () -> Int): () -> Int { try { return f } finally {} }\n",
        );
        // Storing an inline parameter into an outer `var` inside `try` is `E5007`.
        assert_illegal(
            "f",
            "inline fun badStore(f: () -> Int) { var saved: () -> Int = { 0 }; try { saved = f } finally {} }\n",
        );
        // Capturing an inline parameter in a closure inside `try` is `E5007`.
        assert_illegal(
            "f",
            "inline fun badCapture(f: () -> Int): () -> Int = try { val g: () -> Int = { f() }; g } finally {}\n",
        );
    }
}
