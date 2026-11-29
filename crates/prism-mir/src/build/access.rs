//! Field accesses (D3 to D8 of `mutable-fields-through-references`).
//!
//! A `var` field of a type that is not `Copy` is guarded: replacing it may free what a borrow
//! into it reaches. So the places a body borrows or writes take run-time accesses on a
//! per-thread stack, which a conflicting access of another borrow makes a located
//! `field accessed while borrowed`:
//!
//! - a borrow, explicit or implied, a closure's borrowed capture included, takes a shared
//!   access to each guarded field its place crosses, the innermost of each run of fields
//!   between two indirections (a dereference or an element), since a run's inner fields lie in
//!   its outer ones' memory. A mutable borrow through a shared layer (a shared reference, or a
//!   capture through one) takes the last of them exclusive, even past an indirection after it
//!   (an element of the field's list, its box's contents), since a borrow reaching that place
//!   through the field's value in another body holds an access to the field only; one through
//!   no shared layer takes none, the borrow checker seeing its conflicts (D4);
//! - a write of a value that owns memory through a shared layer, past a guarded field, takes an
//!   exclusive access to the written field, or to the last guarded field before it when it is
//!   an element or a box's contents, for the write alone, the old value's drop included.
//!
//! An access is recorded in an `Int` local of the scope that holds the borrow: the statement's,
//! or the block of the binding the borrow, or the call whose result it is, initializes. The
//! scope's end ends it, or hands it over to the caller on the way out of a body whose result
//! can hold a borrow (D5). A call whose result can hold a borrow is bracketed by two depth
//! records, so the caller ends what its callee left held. Each access costs a constant number of
//! statements.

use super::Builder;
use crate::mir::{
    Callee, Capture, LocalId, LocalKind, Operand, Place, Projection, Rvalue, StatementKind,
};
use crate::types::projection_type;
use prism_ast::Span;
use prism_typed_tree::{ExpressionId, ExpressionKind, Type};

/// What a place is accessed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Use {
    Borrow { mutable: bool },
    Write,
}

impl Builder<'_> {
    /// Pops the innermost scope, whose value goes to `destination`: when it is the return place
    /// of a body whose result can hold a borrow, the scope's accesses are handed over to the
    /// caller rather than ended (D5 of `mutable-fields-through-references`).
    pub(super) fn pop_scope_into(&mut self, destination: Option<&Place>) {
        let returning = destination == Some(&Place::return_place());
        let returning = self.returning || returning;
        let saved = std::mem::replace(&mut self.returning, returning);
        self.pop_scope();
        self.returning = saved;
    }

    /// Exits the scopes down to `depth` for a `return`, handing over their accesses when the
    /// body's result can hold a borrow.
    pub(super) fn exit_scopes_returning(&mut self, depth: usize, jump: Span) {
        let saved = std::mem::replace(&mut self.returning, true);
        self.exit_scopes_to(depth, Some(jump));
        self.returning = saved;
    }

    /// The accesses `place` takes when used as `kind`: each with its place and whether it is
    /// exclusive.
    fn place_accesses(&self, place: &Place, kind: Use) -> Vec<(Place, bool)> {
        let declaration = &self.locals[place.local];
        // A borrowed capture through a shared reference is a shared layer (D4).
        let mut shared_layer =
            declaration.kind == LocalKind::Capture && self.shared_captures.contains(&place.local);
        let mut ty = declaration.ty.clone();
        let mut accesses = Vec::new();
        // The innermost guarded field of the current run, as a prefix length.
        let mut guarded: Option<usize> = None;
        // Whether a guarded field was crossed before the last indirection.
        let mut crossed = false;
        for (index, projection) in place.projections.iter().enumerate() {
            match projection {
                Projection::Field(field) => {
                    if let Type::Struct { id, .. } = &ty {
                        if self.types.is_guarded_field(id, *field) {
                            guarded = Some(index + 1);
                        }
                    }
                }
                Projection::Deref => {
                    if let Some(length) = guarded.take() {
                        accesses.push((prefix(place, length), false));
                        crossed = true;
                    }
                    // A share's contents are reached like a shared reference's referent (D2 of
                    // `shared-references`).
                    if matches!(ty, Type::Reference { mutable: false, .. } | Type::Rc(_)) {
                        shared_layer = true;
                    }
                }
                Projection::Payload | Projection::VariantField { .. } => {}
            }
            ty = match projection_type(&ty, *projection, self.types) {
                Some(next) => next,
                None => return Vec::new(),
            };
        }
        let last_run = guarded.is_some();
        if let Some(length) = guarded {
            accesses.push((prefix(place, length), false));
        }
        match kind {
            Use::Borrow { mutable: false } => accesses,
            // Through no shared layer, the borrow checker sees every conflict (D4).
            _ if !shared_layer => Vec::new(),
            // A mutable borrow of a place past an indirection after the last guarded field (an
            // element of its list, its box's contents) may replace what other borrows reach
            // through that field's value, which hold an access to the field, not to the place:
            // a borrow of `xs[0]` in a callee given `&a.items` takes none of its own. So unless
            // the place is `Copy`, the exclusive access is to the last guarded field, as a Swift
            // modify of an array property is.
            // A string owns no memory a borrow reaches in place either: every holder counts it
            // and a shared borrow of a `var` string field lends a share (D11 of
            // `strings-as-objects`), so it is treated as a `Copy` value here and below.
            Use::Borrow { mutable: true } => {
                if last_run || !(self.is_copy(&ty) || ty.is_counted_reference()) {
                    if let Some(last) = accesses.last_mut() {
                        last.1 = true;
                    }
                } else if crossed {
                    // A `Copy` element owns nothing a borrow could reach, so mutating it frees
                    // nothing: its own memory is enough.
                    accesses.push((place.clone(), true));
                }
                accesses
            }
            // A write replaces one value: only one that owns memory, reached through a guarded
            // field, needs its place to be held by no borrow; past an indirection after the
            // field, the field itself, for the same reason.
            Use::Write => {
                if self.is_copy(&ty) || ty.is_counted_reference() {
                    Vec::new()
                } else if last_run {
                    vec![(place.clone(), true)]
                } else if crossed {
                    accesses
                        .pop()
                        .map(|(field, _)| vec![(field, true)])
                        .unwrap_or_default()
                } else {
                    Vec::new()
                }
            }
        }
    }

    /// The scope the accesses of a borrow held by `holder` belong to: the binding block its
    /// initializer extends them to, or the scope that owns `holder` when it is a temporary of
    /// an enclosing scope (a value converted or chosen by a branch), within the innermost loop
    /// iteration, or the innermost.
    fn access_scope(&mut self, holder: Option<LocalId>) -> usize {
        let innermost = self.scope_depth() - 1;
        if let Some(scope) = self.pending_access_scope.take() {
            return scope;
        }
        let Some(holder) =
            holder.filter(|holder| self.locals[*holder].kind == LocalKind::Temporary)
        else {
            return innermost;
        };
        let Some(owner) = self.scope_of(holder) else {
            return innermost;
        };
        // A record of a scope outside the loop would be overwritten by the next iteration.
        let iteration = self
            .loops
            .last()
            .map_or(0, |context| context.continue_depth);
        owner.max(iteration).min(innermost)
    }

    /// Begins `accesses`, each recorded in a new record of the scope at `scope`, tied to
    /// `holder`.
    fn begin_accesses(
        &mut self,
        accesses: Vec<(Place, bool)>,
        scope: usize,
        holder: Option<LocalId>,
        span: Span,
    ) {
        for (place, exclusive) in accesses {
            let record = self.new_access_record(scope, None, span);
            self.push_statement(
                StatementKind::BeginAccess {
                    place,
                    exclusive,
                    record,
                    holder,
                },
                span,
            );
        }
    }

    /// Takes the accesses of the borrows `rvalue` makes, just assigned to `destination`: a
    /// borrow's, or a closure's borrowed captures'.
    /// `rvalue`, unless it is a shared borrow of a `var` field of string type (or of its
    /// payload), which lends a share of the string taken now instead (D11 of
    /// `strings-as-objects`): the share goes into a temporary of the scope the access of a
    /// guarded field would have lived in, and the borrow is of the temporary. So a later write
    /// of the field changes nothing the borrow reads, and no access is taken. A `&mut` borrow
    /// is the field's own address.
    pub(super) fn lend_counted_field(
        &mut self,
        destination: &Place,
        rvalue: Rvalue,
        span: Span,
    ) -> Rvalue {
        let Rvalue::Borrow {
            mutable: false,
            place,
            origin,
        } = &rvalue
        else {
            return rvalue;
        };
        // A body that returns a borrow may return this one, which a temporary would not
        // outlive: it lends the field's address, which is memory-safe as any borrow of a string
        // place is (D11), and sees a later write of the field.
        if self.returns_borrow {
            return rvalue;
        }
        // A shared borrow of a counted cell (`*cell` holding `String`, class, `Any`, or function
        // value) lends a share taken where the borrow is made, so a closure reassigning the cell
        // cannot free what the borrow reads (D6 of `shared-function-values`).
        if self.locals[place.local].is_cell {
            let (cell_end, payload) = match place.projections.as_slice() {
                [Projection::Deref] => (1, false),
                [Projection::Deref, Projection::Payload] => (1, true),
                _ => (0, false),
            };
            if cell_end > 0 {
                let cell_value = prefix(place, cell_end);
                let ty = self.place_type(&cell_value);
                if self.is_object_reference(&ty) || ty.is_counted_reference() || ty.is_word_value()
                {
                    let origin = *origin;
                    let scope = self.access_scope(destination.as_local());
                    let share = self.new_temporary_in(scope, ty, span);
                    self.share_into(Place::local(share), cell_value, span);
                    let mut lent = Place::local(share);
                    if payload {
                        lent.projections.push(Projection::Payload);
                    }
                    return Rvalue::Borrow {
                        mutable: false,
                        place: lent,
                        origin,
                    };
                }
            }
        }
        let length = place.projections.len();
        let (field_end, payload) = match place.projections.as_slice() {
            [.., Projection::Field(_)] => (length, false),
            [.., Projection::Field(_), Projection::Payload] => (length - 1, true),
            _ => return rvalue,
        };
        let Projection::Field(index) = place.projections[field_end - 1] else {
            return rvalue;
        };
        let owner = prefix(place, field_end - 1);
        let Type::Struct { id, .. } = self.place_type(&owner) else {
            return rvalue;
        };
        if !self.types.is_var_counted_field(&id, index) {
            return rvalue;
        }
        let field = prefix(place, field_end);
        let ty = self.place_type(&field);
        let origin = *origin;
        let scope = self.access_scope(destination.as_local());
        let share = self.new_temporary_in(scope, ty, span);
        self.share_into(Place::local(share), field, span);
        let mut lent = Place::local(share);
        if payload {
            lent.projections.push(Projection::Payload);
        }
        Rvalue::Borrow {
            mutable: false,
            place: lent,
            origin,
        }
    }

    pub(super) fn begin_borrow_accesses(
        &mut self,
        destination: &Place,
        rvalue: &Rvalue,
        span: Span,
    ) {
        let mut accesses = Vec::new();
        match rvalue {
            Rvalue::Borrow { mutable, place, .. } => {
                accesses = self.place_accesses(place, Use::Borrow { mutable: *mutable });
            }
            // A capture's mode is decided by the borrow checker; a capture through a shared
            // reference stops before a guarded field, so one that crosses one is reached
            // through an owner whose exclusive borrows are checked statically, and its access
            // is shared (D7).
            Rvalue::Closure { captures, .. } => {
                for capture in captures {
                    if let Capture::Borrowed(place) = capture {
                        accesses.extend(self.place_accesses(place, Use::Borrow { mutable: false }));
                    }
                }
            }
            _ => {}
        }
        let scope = self.access_scope(destination.as_local());
        if accesses.is_empty() {
            return;
        }
        self.begin_accesses(accesses, scope, Some(destination.local), span);
    }

    /// Takes the shared accesses of the function value at `place` that a call runs in place,
    /// in the innermost scope: the call's own when its result holds no borrow.
    pub(super) fn begin_call_value_accesses(&mut self, place: &Place, span: Span) {
        let accesses = self.place_accesses(place, Use::Borrow { mutable: false });
        if accesses.is_empty() {
            return;
        }
        let scope = self.scope_depth() - 1;
        self.begin_accesses(accesses, scope, None, span);
    }

    /// Assigns `destination` another reference to the object `place` refers to (D3 of
    /// `classes`), under the shared accesses a borrow of `place` would take, held for the read
    /// alone (D4): a write of a guarded field the place crosses, whose old value is being
    /// dropped, is then a located error and never a read of freed memory.
    ///
    /// A share of a class value, or of its nullable, takes none (D8 of `count-optimizer`, the
    /// `classes` requirement "Reading a Var Property of Class Type Holds No Access"): the
    /// share is its own count, which no later write invalidates, and it reads the field in one
    /// step in which no code runs. A write of a property of class type releases the old value
    /// only after the new one is stored, while a share of the old one holds it, so a read can
    /// never see a freed object. Writes, borrows and receivers through the property keep
    /// their accesses, which are not taken here.
    pub(super) fn share_into(&mut self, destination: Place, place: Place, span: Span) {
        let ty = self.place_type(&place);
        let accesses = if self.is_object_reference(&ty) {
            Vec::new()
        } else {
            self.place_accesses(&place, Use::Borrow { mutable: false })
        };
        let mut records = Vec::with_capacity(accesses.len());
        for (accessed, _) in accesses {
            let record = self.new_record_local(span);
            self.push_statement(
                StatementKind::BeginAccess {
                    place: accessed,
                    exclusive: false,
                    record,
                    holder: None,
                },
                span,
            );
            records.push(record);
        }
        let destination_ty = self.place_type(&destination);
        if destination_ty == Type::Nullable(Box::new(ty.clone())) {
            // A class type parameter `T` and its nullable `T?` both lower to `Any?`; sharing
            // the non-null payload of `T?` (`Any`) into `T` (`Any?`) wraps it back.
            let shared = self.new_temporary(ty, span);
            self.assign(Place::local(shared), Rvalue::Share(place), span);
            self.assign(
                destination,
                Rvalue::WrapNullable(Operand::Move(Place::local(shared), span)),
                span,
            );
        } else {
            self.assign(destination, Rvalue::Share(place), span);
        }
        for record in records.into_iter().rev() {
            self.end_write_access(Some(record), span);
        }
    }

    /// Begins the exclusive access a write of the place `place` takes, if any, returning its
    /// record: ended right after the write by [`Self::end_write_access`].
    pub(super) fn begin_write_access(&mut self, place: &Place, span: Span) -> Option<LocalId> {
        let (accessed, _) = self.place_accesses(place, Use::Write).pop()?;
        let record = self.new_record_local(span);
        self.push_statement(
            StatementKind::BeginAccess {
                place: accessed,
                exclusive: true,
                record,
                holder: None,
            },
            span,
        );
        Some(record)
    }

    /// Ends the access of a write that [`Self::begin_write_access`] began.
    pub(super) fn end_write_access(&mut self, record: Option<LocalId>, span: Span) {
        let Some(record) = record else {
            return;
        };
        if self.current.is_none() {
            return;
        }
        self.push_statement(
            StatementKind::EndAccesses {
                start: record,
                end: None,
                handed_over: false,
            },
            span,
        );
        let none = Rvalue::Use(Operand::Constant(crate::mir::Constant::Long(-1)));
        self.assign(Place::local(record), none, span);
    }

    /// Whether a call of `callee` whose result is `destination` is bracketed by depth records,
    /// so that the caller ends the accesses the callee leaves held with its result (D5): a
    /// call of Prism code whose result holds a reference.
    pub(super) fn brackets_call(&self, callee: &Callee, destination: &Place) -> bool {
        matches!(
            callee,
            Callee::Function(_) | Callee::Value(..) | Callee::Default { .. }
        ) && holds_reference(&self.place_type(destination))
    }

    /// The record of the depth before a bracketed call, owned by the scope of its result.
    pub(super) fn begin_call_bracket(
        &mut self,
        access_scope: Option<usize>,
        destination: &Place,
        span: Span,
    ) -> (LocalId, usize) {
        self.pending_access_scope = access_scope;
        let scope = self.access_scope(destination.as_local());
        let record = self.new_record_local(span);
        self.push_statement(
            StatementKind::AccessDepth {
                record,
                holder: None,
            },
            span,
        );
        (record, scope)
    }

    /// The record of the depth after a bracketed call, which ends what the call left held,
    /// tied to its result `destination`.
    pub(super) fn end_call_bracket(
        &mut self,
        (start, scope): (LocalId, usize),
        destination: &Place,
        span: Span,
    ) {
        if self.current.is_none() {
            return;
        }
        let end = self.new_access_record(scope, Some(start), span);
        self.push_statement(
            StatementKind::AccessDepth {
                record: end,
                holder: Some(destination.local),
            },
            span,
        );
    }

    /// Records in `extended_accesses` the borrows, calls and closures whose value may be the
    /// value of `value`, the initializer of a binding of the innermost scope, through
    /// coercions, conversions, the places borrowed, branches and block tails: their accesses
    /// last as long as the binding (D3 and D5). A record taken on some paths only is `-1` on
    /// the others.
    pub(super) fn extend_accesses(&mut self, value: ExpressionId) {
        let scope = self.scope_depth() - 1;
        let mut pending = vec![value];
        while let Some(id) = pending.pop() {
            let expression = self.expression(id);
            match &expression.kind {
                ExpressionKind::Coerce { value, .. }
                | ExpressionKind::Temporary { value }
                | ExpressionKind::SafeNavigation { chain: value, .. } => pending.push(*value),
                ExpressionKind::Borrow { place, .. } => {
                    self.extended_accesses.insert(id, scope);
                    pending.push(*place);
                }
                ExpressionKind::Field { base, .. } => pending.push(*base),
                ExpressionKind::Deref { pointer } => pending.push(*pointer),
                ExpressionKind::NonNullPayload { nullable } => pending.push(*nullable),
                ExpressionKind::SmartCast { place } => pending.push(*place),
                ExpressionKind::PropertyPayload { storage, .. } => pending.push(*storage),
                ExpressionKind::Call(call) => {
                    self.extended_accesses.insert(id, scope);
                    // A borrowed receiver's accesses last as long as the result that may
                    // borrow it, as a getter's lent field (D5).
                    if call.has_receiver && holds_reference(&expression.ty) {
                        let index = usize::from(call.has_context);
                        if let Some(prism_typed_tree::Argument::Written(receiver)) =
                            call.arguments.get(index)
                        {
                            if let ExpressionKind::Borrow { .. } = self.expression(*receiver).kind {
                                self.extended_accesses.insert(*receiver, scope);
                            }
                        }
                    }
                }
                ExpressionKind::Closure { .. } => {
                    self.extended_accesses.insert(id, scope);
                }
                ExpressionKind::If {
                    then_branch,
                    else_branch: Some(else_branch),
                    ..
                } => {
                    pending.push(*then_branch);
                    pending.push(*else_branch);
                }
                ExpressionKind::When { branches, .. } => {
                    pending.extend(branches.iter().map(|branch| branch.body));
                }
                ExpressionKind::Elvis { nullable, fallback } => {
                    pending.push(*nullable);
                    pending.push(*fallback);
                }
                ExpressionKind::Block {
                    tail: Some(tail), ..
                } => pending.push(*tail),
                _ => {}
            }
        }
    }

    /// Whether the place expression `id` is reached through a shared layer, so that a write of
    /// it takes an access (D4): a shared reference, a top-level value, or a capture through a
    /// shared reference.
    pub(super) fn writes_through_shared_layer(&self, mut id: ExpressionId) -> bool {
        loop {
            match &self.expression(id).kind {
                ExpressionKind::Field { base, .. } => id = *base,
                ExpressionKind::NonNullPayload { nullable } => id = *nullable,
                ExpressionKind::SmartCast { place } => id = *place,
                ExpressionKind::PropertyPayload { storage, .. } => id = *storage,
                ExpressionKind::Deref { pointer } => {
                    if matches!(
                        self.expression(*pointer).ty,
                        Type::Reference { mutable: false, .. } | Type::Rc(_)
                    ) {
                        return true;
                    }
                    id = *pointer;
                }
                ExpressionKind::TopLevelValue(_) => return true,
                ExpressionKind::Local(binding) => {
                    let root = match self.bindings.get(binding) {
                        Some(place) => Some(place.local),
                        None => self
                            .path_bindings
                            .iter()
                            .find(|((captured, _), _)| captured == binding)
                            .map(|(_, local)| *local),
                    };
                    return root.is_some_and(|local| self.shared_captures.contains(&local));
                }
                _ => return false,
            }
        }
    }

    /// Whether the expression `id` borrows a place through a guarded field outside closures, or
    /// calls a function whose result can hold a borrow and so the accesses it hands over,
    /// memoized so that each node is visited once per body: a call whose operands do ends their
    /// accesses with itself when its result holds no borrow (D6).
    pub(super) fn borrows_guarded_field(&mut self, id: ExpressionId) -> bool {
        if let Some(&known) = self.borrows_guarded.get(&id) {
            return known;
        }
        let kind = self.expression(id).kind.clone();
        let found = match kind {
            ExpressionKind::Field { base, index, .. } => {
                let guarded = match &self.expression(base).ty {
                    Type::Struct { id, .. } => self.types.is_guarded_field(id, index),
                    _ => false,
                };
                guarded || self.borrows_guarded_field(base)
            }
            ExpressionKind::Closure { .. } => false,
            // A call whose result can hold a borrow may hand the accesses its callee took over
            // to this body (D5), as a getter lending a guarded field does.
            ExpressionKind::Call(_) if holds_reference(&self.expression(id).ty) => true,
            kind => {
                let mut statements = Vec::new();
                kind.children(&mut statements)
                    .into_iter()
                    .any(|child| self.borrows_guarded_field(child))
            }
        };
        self.borrows_guarded.insert(id, found);
        found
    }
}

/// Whether a value of type `ty` holds a reference outside function types: what a result that
/// can carry a borrow through a field access is (D5). A function value that a body returns or
/// that escapes owns its captures, and holds no borrow.
pub(super) fn holds_reference(ty: &Type) -> bool {
    match ty {
        Type::Reference { .. } => true,
        Type::Nullable(inner) | Type::Heap(inner) | Type::Rc(inner) => holds_reference(inner),
        _ => false,
    }
}

/// The place made of the local of `place` and its first `length` projections.
fn prefix(place: &Place, length: usize) -> Place {
    Place {
        local: place.local,
        projections: place.projections[..length].to_vec(),
    }
}
