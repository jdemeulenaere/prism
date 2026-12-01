//! Scopes, storage markers and scope-exit drops (D6 and D7 of `mir-lowering`).
//!
//! Every local and temporary belongs to the innermost scope open when it is created: a body's
//! arguments to its first scope, a binding to its block's scope, a temporary to the innermost
//! temporary scope (a statement, a block's tail, a body's value, or a part evaluated
//! conditionally or repeatedly). Where a scope ends, by falling through or by a jump out of it,
//! each of its locals is dropped, in reverse order of creation, when its type needs a drop, then
//! marked dead. Those drops and storage ends carry the span of where control leaves the scope
//! (D15 of `borrowck-exclusivity`): a braced block's closing brace when it falls through, the
//! jump's span for a `return`, `break` or `continue`, and otherwise the scope's own span.
//!
//! The record of a field access (D3 of `mutable-fields-through-references`) is a local of the
//! scope it ends with: where its
//! scope ends, its accesses end, or, on the way out of a body whose result can hold a borrow, are
//! handed over to the caller (D5).

use super::Builder;
use crate::mir::{
    Capture, LocalDeclaration, LocalId, LocalKind, Operand, Place, Rvalue, StatementKind,
    TerminatorKind,
};
use prism_ast::Span;
use prism_typed_tree::ParameterKind;
use prism_typed_tree::Type;
use std::collections::HashMap;

/// A local owned by a scope.
#[derive(Debug, Clone)]
struct ScopedLocal {
    local: LocalId,
    /// Whether the lowering moved the whole temporary out itself, so it needs no drop (D6).
    moved: bool,
    /// Whether the local has storage markers (every local but the arguments).
    marked: bool,
    /// For the record of a field access, the accesses its end ends (D3 of
    /// `mutable-fields-through-references`).
    access: Option<AccessEnd>,
}

/// The accesses the end of an access record ends: from the position `start` holds, through
/// the depth `end` holds, or the one access at `start`.
#[derive(Debug, Clone, Copy)]
struct AccessEnd {
    start: LocalId,
    end: Option<LocalId>,
}

/// A scope: the locals it owns, in creation order, and the span its exit statements carry when
/// control falls through its end.
#[derive(Debug, Clone)]
pub(super) struct Scope {
    exit: Span,
    locals: Vec<ScopedLocal>,
    /// The region of a composable body this scope holds, which ends wherever the scope is left
    /// (D6 of `compose-transform`).
    pub(super) region: Option<crate::mir::GroupId>,
    /// The position of each of `locals` by local, so that a statement with many temporaries
    /// finds each in constant time.
    positions: HashMap<LocalId, usize>,
}

impl Scope {
    /// A scope whose exit statements carry `exit` when it falls through.
    pub(super) fn new(exit: Span) -> Self {
        Self {
            exit,
            locals: Vec::new(),
            region: None,
            positions: HashMap::new(),
        }
    }

    /// Adds a local without storage markers (an argument).
    pub(super) fn add_unmarked(&mut self, local: LocalId) {
        self.push(ScopedLocal {
            local,
            moved: false,
            marked: false,
            access: None,
        });
    }

    fn push(&mut self, scoped: ScopedLocal) {
        self.positions.insert(scoped.local, self.locals.len());
        self.locals.push(scoped);
    }

    /// The scope's entry for `local`, if it owns it.
    fn find_mut(&mut self, local: LocalId) -> Option<&mut ScopedLocal> {
        let position = *self.positions.get(&local)?;
        Some(&mut self.locals[position])
    }
}

impl Builder<'_> {
    /// Opens a scope that is not a braced block: its exit statements carry `span`.
    pub(super) fn push_scope(&mut self, span: Span) {
        self.scopes.push(Scope::new(span));
    }

    /// Opens the scope of a braced block, whose exit statements carry the span of its closing
    /// brace `close_brace` when it falls through.
    pub(super) fn push_block_scope(&mut self, close_brace: Span) {
        self.scopes.push(Scope::new(close_brace));
    }

    /// Ends the innermost scope: drops and marks dead its locals on the current path.
    pub(super) fn pop_scope(&mut self) {
        let index = self.scopes.len() - 1;
        self.exit_scope(index, None);
        if let Some(scope) = self.scopes.pop() {
            if scope.region.is_some() {
                self.regions.open.pop();
            }
        }
    }

    /// Removes the innermost scope without emitting anything: its locals are ended by the caller
    /// on each path that leaves it.
    pub(super) fn discard_scope(&mut self) {
        if let Some(scope) = self.scopes.pop() {
            assert!(scope.region.is_none(), "a region's scope is popped");
        }
    }

    /// The number of open scopes.
    pub(super) fn scope_depth(&self) -> usize {
        self.scopes.len()
    }

    /// Emits, on the current path, the drops and storage markers of every scope from the
    /// innermost down to the one at index `depth`, leaving them open: the exit of a jump to a
    /// point where only `depth` scopes are open. They carry the span of the jump `jump`, or
    /// each scope's own exit span without one.
    pub(super) fn exit_scopes_to(&mut self, depth: usize, jump: Option<Span>) {
        for index in (depth..self.scopes.len()).rev() {
            self.exit_scope(index, jump);
        }
    }

    /// Emits the drops and storage markers of the scope at `index`, in reverse creation order,
    /// at the span of the jump `jump` that leaves it, or at its exit span without one.
    pub(super) fn exit_scope(&mut self, index: usize, jump: Option<Span>) {
        let scope = self.scopes[index].clone();
        self.exit_scope_data(&scope, jump);
    }

    /// Emits the drops and storage markers of `scope`, in reverse creation order, at `jump` or
    /// `scope.exit`.
    pub(super) fn exit_scope_data(&mut self, scope: &Scope, jump: Option<Span>) {
        let span = jump.unwrap_or(scope.exit);
        for scoped in scope.locals.iter().rev() {
            if let Some(access) = scoped.access {
                self.end_access_record(access, span);
            }
            if !scoped.moved {
                let ty = self.local_type(scoped.local).clone();
                if self.needs_drop(&ty) {
                    self.emit_drop(Place::local(scoped.local), span);
                }
            }
            if scoped.marked {
                self.push_statement(StatementKind::StorageDead(scoped.local), span);
            }
        }
        // A region ends after what was created in it is dropped.
        if let Some(group) = scope.region {
            self.push_statement(StatementKind::GroupEnd(group), span);
        }
    }

    /// The number of locals the scope at `index` owns so far.
    pub(super) fn scope_local_count(&self, index: usize) -> usize {
        self.scopes[index].locals.len()
    }

    /// Marks live, on the current path, the locals of the scope at `index` after its first
    /// `count`: a jump that skipped their declarations to a point where they are in scope (a
    /// `continue` to a `do`/`while` condition) leaves them live and uninitialized.
    pub(super) fn mark_live_from(&mut self, index: usize, count: usize, span: Span) {
        let locals = self.scopes[index].locals[count..].to_vec();
        for scoped in locals {
            if scoped.marked {
                self.push_statement(StatementKind::StorageLive(scoped.local), span);
            }
        }
    }

    /// Ends the current block with a drop of `place` and continues in a new block.
    pub(super) fn emit_drop(&mut self, place: Place, span: Span) {
        if self.current.is_none() {
            return;
        }
        let target = self.new_block();
        self.terminate(TerminatorKind::Drop { place, target }, span);
        self.current = Some(target);
    }

    /// Gives `local`, just put into a scope, the next scope rank: a `return` drops the locals of
    /// the scopes it leaves innermost scope first and each scope's in reverse order of entry,
    /// which is descending rank (D5 of `error-unwinding`).
    pub(super) fn rank(&mut self, local: LocalId) {
        self.locals[local].scope_rank = self.next_scope_rank;
        self.next_scope_rank += 1;
    }

    /// Adds `local` to the innermost scope and marks it live.
    pub(super) fn schedule(&mut self, local: LocalId, span: Span) {
        let scope = self.scopes.last_mut().expect("a scope is open");
        scope.push(ScopedLocal {
            local,
            moved: false,
            marked: true,
            access: None,
        });
        self.rank(local);
        self.push_statement(StatementKind::StorageLive(local), span);
    }

    /// A new access record owned by the scope at `scope_index`: where that scope ends, the
    /// access it records ends, or, after `range_start`, the accesses from the position that
    /// record holds through the depth this one holds (D3 and D5 of
    /// `mutable-fields-through-references`). A record is `-1` from the body's entry, so it
    /// may be taken on some paths through its scope only.
    pub(super) fn new_access_record(
        &mut self,
        scope_index: usize,
        range_start: Option<LocalId>,
        span: Span,
    ) -> LocalId {
        let local = self.new_record_local(span);
        let access = match range_start {
            Some(start) => AccessEnd {
                start,
                end: Some(local),
            },
            None => AccessEnd {
                start: local,
                end: None,
            },
        };
        self.scopes[scope_index].push(ScopedLocal {
            local,
            moved: false,
            marked: false,
            access: Some(access),
        });
        self.rank(local);
        local
    }

    /// A new record local, `-1` from the body's entry and without storage markers.
    pub(super) fn new_record_local(&mut self, span: Span) -> LocalId {
        let local = self.add_local(LocalDeclaration {
            ty: Type::Long,
            kind: LocalKind::AccessRecord,
            mutable: false,
            is_cell: false,
            name: None,
            binding: None,
            parameter_kind: ParameterKind::Plain,
            is_inline_parameter: false,
            span,
            scope_rank: 0,
        });
        self.access_records.push(local);
        local
    }

    /// Ends the accesses of the record `access` on the current path, unless they are handed
    /// over to the caller with a returned borrow, and makes its records `-1` again (D3 and D5
    /// of `mutable-fields-through-references`).
    fn end_access_record(&mut self, access: AccessEnd, span: Span) {
        let handed_over = self.returning && self.returns_borrow;
        self.push_statement(
            StatementKind::EndAccesses {
                start: access.start,
                end: access.end,
                handed_over,
            },
            span,
        );
        if !handed_over {
            let none = Rvalue::Use(Operand::Constant(crate::mir::Constant::Long(-1)));
            self.assign(Place::local(access.start), none, span);
        }
    }

    /// The index of the scope that owns `local`, if an open one does.
    pub(super) fn scope_of(&self, local: LocalId) -> Option<usize> {
        self.scopes
            .iter()
            .rposition(|scope| scope.positions.contains_key(&local))
    }

    /// Adds `local` to the innermost scope without marking it live: the caller marks it live on
    /// each path that enters the scope (the locals of a `when` branch, D15 of
    /// `payload-patterns`).
    pub(super) fn schedule_unstarted(&mut self, local: LocalId) {
        let scope = self.scopes.last_mut().expect("a scope is open");
        scope.push(ScopedLocal {
            local,
            moved: false,
            marked: true,
            access: None,
        });
        self.rank(local);
    }

    /// A new temporary of type `ty` in the innermost scope, marked live. After a diverging
    /// expression, where nothing is lowered, it is the return place, which nothing reads.
    pub(super) fn new_temporary(&mut self, ty: Type, span: Span) -> LocalId {
        if self.current.is_none() {
            return LocalId::RETURN;
        }
        let local = self.add_local(LocalDeclaration {
            ty,
            kind: LocalKind::Temporary,
            mutable: false,
            is_cell: false,
            name: None,
            binding: None,
            parameter_kind: ParameterKind::Plain,
            is_inline_parameter: false,
            span,
            scope_rank: 0,
        });
        self.schedule(local, span);
        local
    }

    /// A new temporary of type `ty` owned by the scope at `scope_index`, which drops it where it
    /// ends: the share a borrow of a `var` string field lends lives as the access of a guarded
    /// field would (D11 of `strings-as-objects`).
    pub(super) fn new_temporary_in(&mut self, scope_index: usize, ty: Type, span: Span) -> LocalId {
        let local = self.add_local(LocalDeclaration {
            ty,
            kind: LocalKind::Temporary,
            mutable: false,
            is_cell: false,
            name: None,
            binding: None,
            parameter_kind: ParameterKind::Plain,
            is_inline_parameter: false,
            span,
            scope_rank: 0,
        });
        self.scopes[scope_index].push(ScopedLocal {
            local,
            moved: false,
            marked: true,
            access: None,
        });
        self.rank(local);
        self.push_statement(StatementKind::StorageLive(local), span);
        local
    }

    /// Records that `local`, a temporary of the innermost scope, was moved out of as a whole by
    /// the lowering itself, so its scope does not drop it (D6).
    pub(super) fn record_moved(&mut self, local: LocalId) {
        if let Some(scoped) = self
            .scopes
            .last_mut()
            .and_then(|scope| scope.find_mut(local))
        {
            scoped.moved = true;
        }
    }

    /// Records that `local`, a temporary of any open scope, was moved out of as a whole by the
    /// lowering itself on every path where it holds a value, so its scope does not drop it.
    pub(super) fn record_moved_in_any_scope(&mut self, local: LocalId) {
        if self.locals[local].kind != LocalKind::Temporary {
            return;
        }
        for scope in self.scopes.iter_mut().rev() {
            if let Some(scoped) = scope.find_mut(local) {
                scoped.moved = true;
                return;
            }
        }
    }

    /// Whether `local` is a temporary owned by the innermost scope.
    pub(super) fn is_temporary_of_innermost_scope(&self, local: LocalId) -> bool {
        self.locals[local].kind == LocalKind::Temporary
            && self
                .scopes
                .last()
                .is_some_and(|scope| scope.positions.contains_key(&local))
    }

    /// Records the temporaries `operand` moves out of as a whole.
    pub(super) fn record_operand_moved(&mut self, operand: &Operand) {
        if let Operand::Move(place, _) = operand {
            if let Some(local) = place.as_local() {
                if self.locals[local].kind == LocalKind::Temporary {
                    self.record_moved(local);
                }
            }
        }
    }

    /// Records the temporaries the operands of `rvalue` move out of as a whole.
    pub(super) fn record_operands_moved(&mut self, rvalue: &Rvalue) {
        match rvalue {
            Rvalue::Use(operand)
            | Rvalue::Unary(_, operand)
            | Rvalue::Convert(operand)
            | Rvalue::Box(operand)
            | Rvalue::Unbox(operand)
            | Rvalue::UnboxOrNull(operand)
            | Rvalue::IsType(operand, _)
            | Rvalue::WrapNullable(operand)
            | Rvalue::Subtype(operand)
            | Rvalue::Keep(operand) => self.record_operand_moved(operand),
            Rvalue::Binary(_, left, right) | Rvalue::Bits(_, left, right) => {
                self.record_operand_moved(left);
                self.record_operand_moved(right);
            }
            Rvalue::Share(_) => {}
            Rvalue::Aggregate(_, operands) => {
                for operand in operands {
                    self.record_operand_moved(operand);
                }
            }
            Rvalue::Template(_) => {
                for operand in rvalue.template_operands() {
                    self.record_operand_moved(operand);
                }
            }
            Rvalue::Closure { captures, .. } => {
                for capture in captures {
                    if let Capture::Owned(operand) = capture {
                        self.record_operand_moved(operand);
                    }
                }
            }
            Rvalue::Borrow { .. }
            | Rvalue::Discriminant(_)
            | Rvalue::TryResult
            | Rvalue::CaughtError
            | Rvalue::ErrorMatches(..)
            | Rvalue::ErrorIsFatal(_)
            | Rvalue::TakeNullable(_) => {}
        }
    }

    /// Moves the locals of the scope at `index` to the scope below it, which then owns them: the
    /// temporaries a `?.` chain evaluated before its first test belong to the enclosing scope
    /// (D7).
    pub(super) fn move_locals_to_parent(&mut self, index: usize) {
        let locals = std::mem::take(&mut self.scopes[index].locals);
        self.scopes[index].positions.clear();
        for scoped in locals {
            self.scopes[index - 1].push(scoped.clone());
            self.rank(scoped.local);
        }
    }
}
