//! The escape check (`shared-function-values` D4):
//!
//! 1. In an `inline fun`, every inline parameter (a function-typed parameter neither `noinline` nor
//!    `crossinline`) may only be called directly or passed directly to an inline parameter of
//!    another `inline fun` (`check_inline_parameters`, `E5007`).
//! 2. In a body holding a `@Keeper` struct (such as `Composition`), a keeper holding borrows may be
//!    moved between locals and returned under the elision rules, never stored where loans are not
//!    tracked (`E5007`).

use crate::borrows::{BorrowSet, Item, LoanId, LoanKind};
use crate::dataflow::Results;
use crate::error::{BorrowError, BorrowErrorKind, EscapingHolder, Label};
use crate::loan_flow::{Holdings, LoanFlow};
use crate::location::locations;
use crate::places;
use prism_ast::Span;
use prism_mir::{
    AggregateKind, Body, BodyOwner, Callee, Capture, LocalId, LocalKind, MirFile, Operand, Place,
    Projection, Rvalue, StatementKind, TerminatorKind,
};
use prism_typed_tree::{ArenaId, BuiltinFunction, Type};
use std::collections::HashSet;

/// The escapes of `body` of `file`, with the loans of the escaping values, whose end the
/// conflict check need not report again.
pub(crate) fn check_escapes(
    file: &MirFile,
    body: &Body,
    borrows: &BorrowSet,
    flow: &Results<LoanFlow>,
) -> (Vec<BorrowError>, HashSet<LoanId>) {
    let mut errors = check_inline_parameters(file, body);
    let mut escaped = HashSet::new();
    // Every non-inline function parameter is a keepable shared owning closure
    // (`shared-function-values` D4/D5). Only bodies holding a `@Keeper` struct need the loan-flow
    // escape scan.
    let has_keeper = body
        .locals
        .iter()
        .any(|(_, decl)| places::contains_keeper(&decl.ty, &file.types));
    if !has_keeper {
        return (errors, escaped);
    }
    let mut cursor = flow.cursor(body);
    let checker = Escapes {
        file,
        body,
        borrows,
        flow: &flow.analysis,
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
                ..
            } = &terminator.kind
            else {
                continue;
            };
            // A box is an owned container that can be returned or stored anywhere, like a
            // struct (D11 of `heap-boxes`); a generic slot's body sees a value of a type parameter.
            let keeper_position = |parameter: &Type| -> Option<&'static str> {
                Some(
                    if *callee == Callee::Builtin(BuiltinFunction::HeapAllocate) {
                        "stored in a box here"
                    } else if *callee == Callee::Builtin(BuiltinFunction::RcAllocate) {
                        "stored in a share here"
                    } else if *callee == Callee::Builtin(BuiltinFunction::CellAllocate) {
                        "stored in a cell here"
                    } else if parameter.mentions_parameter_outside_functions() {
                        "passed to a generic parameter here"
                    } else {
                        return None;
                    },
                )
            };
            let candidates: Vec<(usize, &'static str, &Place, Type)> = arguments
                .iter()
                .zip(parameters)
                .enumerate()
                .filter_map(|(index, (operand, parameter))| {
                    let place = operand.place()?;
                    let ty = keeper_type(body, file, place)?;
                    let position = keeper_position(parameter)?;
                    Some((index, position, place, ty))
                })
                .collect();
            let gives_keeper = parameters.iter().any(|parameter| {
                referent(parameter).is_some_and(|ty| places::contains_keeper(&ty, &file.types))
            });
            if candidates.is_empty() && !gives_keeper {
                continue;
            }
            let state = cursor.seek(location);
            for (index, position, place, ty) in candidates {
                let operand = &arguments[index];
                let items = flow.analysis.holds(state, place.local);
                if items.is_empty() {
                    continue;
                }
                escaped.extend(checker.loans(&items));
                errors.extend(checker.escape(
                    &items,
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
        if matches!(rvalue.as_ref(), Rvalue::Keep(_)) {
            continue;
        }
        // The loan flow's state is sought only for a statement that may make a keeper escape:
        // an aggregate, box, or owning closure capture of a keeper operand, or a write of one
        // where it escapes.
        let operand_escape = match rvalue.as_ref() {
            Rvalue::Aggregate(_, operands) => operands.iter().any(|operand| {
                operand
                    .place()
                    .is_some_and(|place| keeper_type(body, file, place).is_some())
            }),
            Rvalue::Box(operand) => operand
                .place()
                .is_some_and(|place| keeper_type(body, file, place).is_some()),
            Rvalue::Closure { captures, .. } => captures.iter().any(|capture| {
                matches!(capture, Capture::Owned(operand) if operand
                    .place()
                    .is_some_and(|place| keeper_type(body, file, place).is_some()))
            }),
            _ => false,
        };
        if !operand_escape
            && (checker.position(destination).is_none()
                || keeper_type(body, file, destination).is_none())
        {
            continue;
        }
        let state = cursor.seek(location);
        if let Rvalue::Box(operand) = rvalue.as_ref() {
            if let Some(place) = operand.place() {
                if let Some(ty) = keeper_type(body, file, place) {
                    let items = flow.analysis.holds(state, place.local);
                    if !items.is_empty() {
                        escaped.extend(checker.loans(&items));
                        errors.extend(checker.escape(
                            &items,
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
                let Some(ty) = keeper_type(body, file, place) else {
                    continue;
                };
                let items = flow.analysis.holds(state, place.local);
                if items.is_empty() {
                    continue;
                }
                escaped.extend(checker.loans(&items));
                errors.extend(checker.escape(
                    &items,
                    &ty,
                    position,
                    operand_span(operand, statement.span),
                ));
            }
        }
        if let Rvalue::Closure { captures, .. } = rvalue.as_ref() {
            for capture in captures {
                let Capture::Owned(operand) = capture else {
                    continue;
                };
                let Some(place) = operand.place() else {
                    continue;
                };
                let Some(ty) = keeper_type(body, file, place) else {
                    continue;
                };
                let items = flow.analysis.holds(state, place.local);
                if items.is_empty() {
                    continue;
                }
                escaped.extend(checker.loans(&items));
                errors.extend(checker.escape(
                    &items,
                    &ty,
                    "captured by a closure here",
                    operand_span(operand, statement.span),
                ));
            }
        }
        let Some(ty) = keeper_type(body, file, destination) else {
            continue;
        };
        let Some(position) = checker.position(destination) else {
            continue;
        };
        // A keeper's returned borrows follow the elision rules (`returns`).
        if *destination == Place::return_place() {
            continue;
        }
        let items: Vec<Item> = flow
            .analysis
            .rvalue_items(state, rvalue, location)
            .into_iter()
            .map(|item| borrows.item(item))
            .collect();
        if items.is_empty() {
            continue;
        }
        let span = match rvalue.as_ref() {
            Rvalue::Use(operand) | Rvalue::WrapNullable(operand) | Rvalue::Subtype(operand) => {
                operand_span(operand, statement.span)
            }
            _ => statement.span,
        };
        escaped.extend(checker.loans(&items));
        errors.extend(checker.escape(&items, &ty, position, span));
    }
    (errors, escaped)
}

fn operand_span(operand: &Operand, otherwise: Span) -> Span {
    match operand {
        Operand::Copy(_, span) | Operand::Move(_, span) => *span,
        Operand::Constant(_) => otherwise,
    }
}

struct Escapes<'a> {
    file: &'a MirFile,
    body: &'a Body,
    borrows: &'a BorrowSet,
    flow: &'a LoanFlow<'a>,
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

    /// What writing a keeper value to `destination` does, when it is an escape.
    fn position(&self, destination: &Place) -> Option<&'static str> {
        if *destination == Place::return_place() {
            return Some(match self.body.owner {
                BodyOwner::Function(_)
                | BodyOwner::Closure { .. }
                | BodyOwner::Restart { .. }
                | BodyOwner::Try { .. }
                | BodyOwner::FunctionAdapter { .. } => "returned here",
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

    /// The error for a keeper of type `ty` holding `items` that escapes at `span` (`position`):
    /// `E5007` for a borrow it may hold.
    fn escape(&self, items: &[Item], ty: &Type, position: &str, span: Span) -> Option<BorrowError> {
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
        let (borrowed, related) = match item {
            Item::Input(local) => {
                let declaration = &self.body.locals[local];
                let name = declaration.name.clone();
                let quoted = places::quoted(&name);
                (
                    name,
                    vec![Label {
                        span: declaration.span,
                        message: format!("{} is a parameter here", quoted),
                    }],
                )
            }
            Item::Loan(loan) => {
                let loan_data = &self.borrows.loans[loan];
                match loan_data.kind {
                    LoanKind::Capture { closure, index } => {
                        let closure_body = &self.file.bodies[closure];
                        let capture = &closure_body.locals
                            [LocalId((closure_body.argument_count + 1 + index) as u32)];
                        let name = capture.name.clone();
                        let quoted = places::quoted(&name);
                        (
                            name,
                            vec![Label {
                                span: capture.span,
                                message: format!("{} is captured here", quoted),
                            }],
                        )
                    }
                    LoanKind::Kept => (
                        None,
                        vec![Label {
                            span: loan_data.span,
                            message: "the composition keeps this for the call here".to_string(),
                        }],
                    ),
                    LoanKind::Borrow(_) | LoanKind::Access => {
                        let borrowed =
                            places::place_name(self.body, &self.file.types, &loan_data.place);
                        let quoted = places::quoted(&borrowed);
                        (
                            borrowed,
                            vec![Label {
                                span: loan_data.span,
                                message: format!("{} is borrowed here", quoted),
                            }],
                        )
                    }
                }
            }
        };
        let keeper = ty.to_string();
        Some(BorrowError {
            kind: BorrowErrorKind::EscapingClosure {
                holder: EscapingHolder::Keeper {
                    keeper: keeper.clone(),
                    borrowed,
                },
            },
            primary,
            related,
            notes: vec![format!(
                "a value of '{}' holds the borrows of what made it, its content or callbacks, which loans not tracked here would let it outlive",
                keeper
            )],
            helps: vec![
                "keep it in a local of the block that owns what it borrows, or let what it borrows be shared with 'Rc', whose shares a closure owns".to_string(),
            ],
        })
    }

    /// `E5007` for each keeper given by reference to a call whose other operands hold borrows,
    /// which a callee may give it (`app.c.setContent { ... }`), when the keeper is held where
    /// loans are not tracked: in a field of a struct, an element, a box's or a state's contents.
    /// A keeper in a local, or reached through a reference parameter, is tracked by the loan flow.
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
                &given,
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
}

/// The type of `place` when it contains a `@Keeper` type. A whole local's type is tested in
/// place, without copying it.
fn keeper_type(body: &Body, file: &MirFile, place: &Place) -> Option<Type> {
    if place.projections.is_empty() {
        let ty = &body.locals[place.local].ty;
        return places::contains_keeper(ty, &file.types).then(|| ty.clone());
    }
    let ty = place.ty(body, &file.types);
    places::contains_keeper(&ty, &file.types).then_some(ty)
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
/// `WrapNullable`, or a borrowing function-form adapter), returning `None` for any other rvalue
/// or indirect place.
fn simple_forward_source(file: &MirFile, rvalue: &Rvalue) -> Option<LocalId> {
    let place = match rvalue {
        Rvalue::Share(place) => place,
        Rvalue::Use(operand) | Rvalue::Subtype(operand) | Rvalue::WrapNullable(operand) => {
            operand.place()?
        }
        Rvalue::Closure { body, captures } if file.bodies[*body].is_function_adapter => {
            match captures.as_slice() {
                [Capture::Borrowed(place)] => place,
                _ => return None,
            }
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
        | Rvalue::WeakMake(place)
        | Rvalue::WeakRead(place)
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
                    Capture::Borrowed(place) => visit(place, fallback),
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
fn check_inline_parameters(file: &MirFile, body: &Body) -> Vec<BorrowError> {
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
                            forward_source[d] = simple_forward_source(file, rvalue);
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
                        && simple_forward_source(file, rvalue).is_some()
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
