//! Lowering `try` / `catch` / `finally` expressions to MIR (`exceptions-surface`, D3, D4).
//!
//! A `try` body is outlined into a local borrowing [`BodyOwner::Try`] function called through
//! [`TerminatorKind::ProtectedCall`] (`prism_rt_protected_call`). It reads and writes enclosing
//! locals in place through a stack-allocated pointer environment (zero heap allocation), returns
//! an `Int` exit tag (`0` for normal completion, `1..=K` for `return`, `break`, or `continue`
//! targeting an enclosing scope/loop), and writes any normal or `return` value into a caller
//! frame slot via [`StatementKind::WriteOut`] right before returning.
//!
//! When a `finally` block is present, `try` and its `catch` clauses are outlined together once
//! more (or `try` alone when there are no `catch` clauses), so `finally` runs inline in the
//! enclosing body however the guarded region ended. Pending normal value, return value, and
//! error are held across `finally` in always-initialized nullable slots (`V.nullable()`,
//! `R.nullable()`, `Any?`) inside a scope around `finally`, so `finally` exiting early or
//! raising releases any pending value or error cleanly with zero leaks.

use super::groups::RegionKind;
use super::scope::Scope;
use super::Builder;
use crate::mir::{
    BlockId, BodyId, BodyOwner, Callee, Constant, GroupStep, LocalDeclaration, LocalId, LocalKind,
    Operand, Place, Projection, Rvalue, StatementKind, TerminatorKind, TryExitKind,
    TryExitProtocol, TryOutSlot,
};
use prism_ast::Span;
use prism_typed_tree::{
    BuiltinFunction, CaptureMode as TreeCaptureMode, CatchClause, ExpressionId, ExpressionKind,
    LocalId as TreeLocalId, ParameterKind, StatementId, StatementKind as TreeStatementKind, Type,
};
use std::collections::{HashMap, HashSet};

/// An exit out of an outlined [`BodyOwner::Try`] body into its enclosing body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TryExit {
    Return,
    Break(StatementId),
    Continue(StatementId),
}

/// State held on a [`Builder`] while lowering an outlined [`BodyOwner::Try`] body.
pub(super) struct TryContext {
    /// Return type of the enclosing Prism function/closure that `return` targets.
    pub(super) enclosing_return_type: Type,
    /// Enclosing loops (outermost to innermost) that `break`/`continue` can target.
    pub(super) outer_loops: Vec<StatementId>,
    /// Distinct exits actually taken inside this outlined body, in tag order (`1..=exits.len()`).
    pub(super) exits: Vec<TryExit>,
    /// Whether a `return` exit was taken and `enclosing_return_type` holds a value.
    pub(super) needs_return_slot: bool,
}

impl TryContext {
    /// Registers `exit` and returns its 1-based exit tag.
    pub(super) fn register_exit(&mut self, exit: TryExit) -> u32 {
        if let Some(pos) = self.exits.iter().position(|e| *e == exit) {
            return (pos + 1) as u32;
        }
        self.exits.push(exit);
        self.exits.len() as u32
    }
}

/// What outlining a guarded region produced.
struct OutlinedTry {
    body_id: BodyId,
    captures: Vec<Place>,
    exits: Vec<TryExit>,
    has_normal: bool,
    has_result_slot: bool,
    has_return_slot: bool,
}

impl Builder<'_> {
    /// The return type of the enclosing Prism function or closure (looking past any active
    /// outlined `BodyOwner::Try` bodies).
    pub(super) fn enclosing_return_type(&self) -> Type {
        match &self.try_context {
            Some(ctx) => ctx.enclosing_return_type.clone(),
            None => self.local_type(LocalId::RETURN).clone(),
        }
    }

    /// All loops open around the current point, outermost to innermost, including loops outside
    /// any active outlined `BodyOwner::Try` bodies.
    fn all_enclosing_loops(&self) -> Vec<StatementId> {
        let mut loops = self
            .try_context
            .as_ref()
            .map(|ctx| ctx.outer_loops.clone())
            .unwrap_or_default();
        loops.extend(self.loops.iter().map(|l| l.statement));
        loops
    }

    /// Lowers `try { body } catch ... [finally { finally }]` into `destination`.
    pub(super) fn lower_try(
        &mut self,
        destination: Option<&Place>,
        body: ExpressionId,
        catches: &[CatchClause],
        finally: Option<ExpressionId>,
        ty: &Type,
        span: Span,
    ) {
        if let Some(finally) = finally {
            self.lower_try_with_finally(destination, body, catches, finally, ty, span);
        } else {
            self.lower_try_catch(destination, body, catches, ty, span);
        }
    }

    /// Peels smart-cast and non-null narrowing wrappers down to an underlying `ExpressionKind::Local`.
    fn root_local_peeling_casts(&self, mut expr: ExpressionId) -> Option<TreeLocalId> {
        loop {
            match &self.tree.expressions[expr].kind {
                ExpressionKind::Local(local) => return Some(*local),
                ExpressionKind::SmartCast { place }
                | ExpressionKind::NonNullPayload { nullable: place } => expr = *place,
                _ => return None,
            }
        }
    }

    /// Returns the `T?` capture local if `expr` refers (directly or through smart-cast / non-null
    /// narrowing) to a binding in `self.move_captures` (an outer local moved inside this
    /// `BodyOwner::Try` body).
    pub(super) fn move_capture_for(&self, expr: ExpressionId) -> Option<LocalId> {
        if self.move_captures.is_empty() {
            return None;
        }
        let local = self.root_local_peeling_casts(expr)?;
        self.move_captures.get(&local).copied()
    }

    /// Lowers `try { body } catch ...` without `finally` (single outlining).
    fn lower_try_catch(
        &mut self,
        destination: Option<&Place>,
        body: ExpressionId,
        catches: &[CatchClause],
        ty: &Type,
        span: Span,
    ) {
        let result_ty = Self::value_slot_type(destination, ty);
        let mut outer = Vec::new();
        let mut seen = HashSet::new();
        self.collect_outer_locals_expr(body, &mut seen, &mut outer);
        let mut moved = HashSet::new();
        self.collect_moved_outer_locals_expr(body, &mut moved);
        let needs_move_scope = !moved.is_empty();
        if needs_move_scope {
            self.push_scope(span);
        }
        let move_slots = self.prepare_move_slots(&outer, &moved, span);

        let outlined = self.outline_try_region(
            &outer,
            &move_slots,
            result_ty.clone(),
            span,
            |inner, res_dst| {
                inner.expression_into(res_dst, body);
            },
        );

        let result_slot = outlined
            .has_result_slot
            .then(|| self.new_unscoped_temp(result_ty.clone().unwrap(), span));
        let enclosing_ret = self.enclosing_return_type();
        let return_slot = outlined
            .has_return_slot
            .then(|| self.new_unscoped_temp(enclosing_ret.clone(), span));

        let normal_block = outlined.has_normal.then(|| self.new_block());
        let exit_blocks: Vec<(u32, BlockId)> = (0..outlined.exits.len())
            .map(|i| ((i + 1) as u32, self.new_block()))
            .collect();
        let on_error_block = self.new_block();

        self.terminate(
            TerminatorKind::ProtectedCall {
                body: outlined.body_id,
                captures: outlined.captures,
                result_slot,
                return_slot,
                normal: normal_block,
                exits: exit_blocks.clone(),
                on_error: on_error_block,
            },
            span,
        );

        let mut ends: Vec<Option<BlockId>> = Vec::with_capacity(1 + catches.len());

        // Normal completion successor.
        if let Some(normal) = normal_block {
            self.current = Some(normal);
            if let Some(rs) = result_slot {
                self.assign(Place::local(rs), Rvalue::TryResult, span);
                if let Some(dest) = destination {
                    let op = self.move_or_copy(Place::local(rs), span);
                    self.assign(dest.clone(), Rvalue::Use(op), span);
                }
                self.push_statement(StatementKind::StorageDead(rs), span);
            } else if let Some(dest) = destination {
                self.assign_unit(dest, span);
            }
            if let Some(rets) = return_slot {
                self.push_statement(StatementKind::StorageDead(rets), span);
            }
            ends.push(self.current);
        }

        // Exit successors (return, break, continue).
        for (exit, &(_, block)) in outlined.exits.iter().zip(&exit_blocks) {
            self.current = Some(block);
            match *exit {
                TryExit::Return => {
                    if let Some(rets) = return_slot {
                        self.assign(Place::local(rets), Rvalue::TryResult, span);
                        if let Some(rs) = result_slot {
                            self.push_statement(StatementKind::StorageDead(rs), span);
                        }
                        self.perform_return_from_unscoped(Some(rets), span);
                    } else {
                        if let Some(rs) = result_slot {
                            self.push_statement(StatementKind::StorageDead(rs), span);
                        }
                        self.perform_return_from_unscoped(None, span);
                    }
                }
                TryExit::Break(loop_stmt) => {
                    if let Some(rs) = result_slot {
                        self.push_statement(StatementKind::StorageDead(rs), span);
                    }
                    if let Some(rets) = return_slot {
                        self.push_statement(StatementKind::StorageDead(rets), span);
                    }
                    self.lower_break(Some(loop_stmt), span);
                }
                TryExit::Continue(loop_stmt) => {
                    if let Some(rs) = result_slot {
                        self.push_statement(StatementKind::StorageDead(rs), span);
                    }
                    if let Some(rets) = return_slot {
                        self.push_statement(StatementKind::StorageDead(rets), span);
                    }
                    self.lower_continue(Some(loop_stmt), span);
                }
            }
        }

        // Error successor: catch chain.
        self.current = Some(on_error_block);
        let err = self.new_unscoped_temp(Type::Any, span);
        self.assign(Place::local(err), Rvalue::CaughtError, span);
        if let Some(rs) = result_slot {
            self.push_statement(StatementKind::StorageDead(rs), span);
        }
        if let Some(rets) = return_slot {
            self.push_statement(StatementKind::StorageDead(rets), span);
        }

        let any_catch_composes = catches.iter().any(|c| self.composes(c.body));
        let try_ordinal = any_catch_composes.then(|| self.region_ordinal(RegionKind::Try));

        for (index, clause) in catches.iter().enumerate() {
            let matched = self.new_unscoped_temp(Type::Bool, clause.span);
            self.assign(
                Place::local(matched),
                Rvalue::ErrorMatches(Place::local(err), clause.class.clone()),
                clause.span,
            );
            let (match_block, next_block) = self.switch_on_bool(
                Operand::Move(Place::local(matched), clause.span),
                clause.span,
            );
            self.current = Some(match_block);
            self.push_statement(StatementKind::StorageDead(matched), clause.span);

            self.push_scope(clause.span);
            if let Some(ordinal) = try_ordinal {
                if self.composes(clause.body) {
                    self.open_region(
                        GroupStep::Catch {
                            ordinal,
                            clause: index as u32,
                        },
                        clause.span,
                    );
                }
            }
            if clause.binding_used {
                let catch_local = self.declare_binding(clause.local, clause.span);
                self.emit_call(
                    Callee::Builtin(BuiltinFunction::MaterializeError),
                    vec![Operand::Move(Place::local(err), clause.span)],
                    vec![Type::Any],
                    vec![ParameterKind::Plain],
                    Vec::new(),
                    Place::local(catch_local),
                    false,
                    true,
                    clause.span,
                );
                self.push_statement(StatementKind::StorageDead(err), clause.span);
            } else {
                // D9: when the catch binding is unused, drop the error directly without
                // materializing a Kotlin exception object.
                self.emit_drop(Place::local(err), clause.span);
                self.push_statement(StatementKind::StorageDead(err), clause.span);
            }
            self.expression_into(destination, clause.body);
            self.pop_scope_into(destination);
            ends.push(self.current);

            self.current = Some(next_block);
            self.push_statement(StatementKind::StorageDead(matched), clause.span);
        }

        // Unmatched error: re-raise unchanged.
        self.emit_re_raise(Operand::Move(Place::local(err), span), span);

        self.join(&ends, span);
        if needs_move_scope {
            if self.current.is_some() {
                self.pop_scope();
            } else {
                self.discard_scope();
            }
        }
    }

    /// Lowers `try { body } [catch ...] finally { finally }` (single outlining when `catches` is
    /// empty, double outlining when `catches` is non-empty).
    fn lower_try_with_finally(
        &mut self,
        destination: Option<&Place>,
        body: ExpressionId,
        catches: &[CatchClause],
        finally: ExpressionId,
        ty: &Type,
        span: Span,
    ) {
        let result_ty = Self::value_slot_type(destination, ty);
        let mut outer = Vec::new();
        let mut seen = HashSet::new();
        self.collect_outer_locals_expr(body, &mut seen, &mut outer);
        for clause in catches {
            self.collect_outer_locals_expr(clause.body, &mut seen, &mut outer);
        }
        let mut moved = HashSet::new();
        self.collect_moved_outer_locals_expr(body, &mut moved);
        for clause in catches {
            self.collect_moved_outer_locals_expr(clause.body, &mut moved);
        }

        let enclosing_ret = self.enclosing_return_type();
        let finally_span = self.expression(finally).span;

        // Pending scope holds always-initialized nullable slots across `finally` (and any
        // move-capture slots for outer locals moved inside the guarded region) so any early exit
        // or raise inside `finally` releases pending values/errors cleanly with zero leaks.
        self.push_scope(finally_span);
        let move_slots = self.prepare_move_slots(&outer, &moved, span);

        let outlined = self.outline_try_region(
            &outer,
            &move_slots,
            result_ty.clone(),
            span,
            |inner, res_dst| {
                if catches.is_empty() {
                    inner.expression_into(res_dst, body);
                } else {
                    inner.lower_try_catch(res_dst, body, catches, ty, span);
                }
            },
        );
        let pending_result = if outlined.has_result_slot {
            let v_ty = result_ty.clone().unwrap();
            let slot_ty = v_ty.clone().nullable();
            Some((self.new_temporary(slot_ty, span), v_ty))
        } else {
            None
        };
        let pending_return = if outlined.has_return_slot {
            let slot_ty = enclosing_ret.clone().nullable();
            Some((self.new_temporary(slot_ty, span), enclosing_ret.clone()))
        } else {
            None
        };
        let pending_error = self.new_temporary(Type::Any.nullable(), span);
        let outcome = self.new_temporary(Type::Int, span);

        let raw_res = outlined
            .has_result_slot
            .then(|| self.new_unscoped_temp(result_ty.clone().unwrap(), span));
        let raw_ret = outlined
            .has_return_slot
            .then(|| self.new_unscoped_temp(enclosing_ret.clone(), span));

        let normal_block = outlined.has_normal.then(|| self.new_block());
        let exit_blocks: Vec<(u32, BlockId)> = (0..outlined.exits.len())
            .map(|i| ((i + 1) as u32, self.new_block()))
            .collect();
        let on_error_block = self.new_block();
        let run_finally = self.new_block();
        let error_tag: i64 = (outlined.exits.len() + 1) as i64;

        self.terminate(
            TerminatorKind::ProtectedCall {
                body: outlined.body_id,
                captures: outlined.captures,
                result_slot: raw_res,
                return_slot: raw_ret,
                normal: normal_block,
                exits: exit_blocks.clone(),
                on_error: on_error_block,
            },
            span,
        );

        // Normal completion -> store pending_result, null others, outcome = 0 -> run_finally.
        if let Some(normal) = normal_block {
            self.current = Some(normal);
            if let (Some(rs), Some((pending, v_ty))) = (raw_res, &pending_result) {
                self.assign(Place::local(rs), Rvalue::TryResult, span);
                self.store_into_nullable_slot(*pending, v_ty, rs, span);
                self.push_statement(StatementKind::StorageDead(rs), span);
            }
            if let Some(rets) = raw_ret {
                self.push_statement(StatementKind::StorageDead(rets), span);
            }
            if let Some((pending, _)) = &pending_return {
                self.assign_null(*pending, span);
            }
            self.assign_null(pending_error, span);
            self.assign(
                Place::local(outcome),
                Rvalue::Use(Operand::Constant(Constant::Int(0))),
                span,
            );
            self.goto(run_finally, span);
        }

        // Exits -> store pending_return (if Return), null others, outcome = tag -> run_finally.
        for (exit, &(tag, block)) in outlined.exits.iter().zip(&exit_blocks) {
            self.current = Some(block);
            if *exit == TryExit::Return {
                if let (Some(rets), Some((pending, r_ty))) = (raw_ret, &pending_return) {
                    self.assign(Place::local(rets), Rvalue::TryResult, span);
                    self.store_into_nullable_slot(*pending, r_ty, rets, span);
                    self.push_statement(StatementKind::StorageDead(rets), span);
                }
            } else {
                if let Some(rets) = raw_ret {
                    self.push_statement(StatementKind::StorageDead(rets), span);
                }
                if let Some((pending, _)) = &pending_return {
                    self.assign_null(*pending, span);
                }
            }
            if let Some(rs) = raw_res {
                self.push_statement(StatementKind::StorageDead(rs), span);
            }
            if let Some((pending, _)) = &pending_result {
                self.assign_null(*pending, span);
            }
            self.assign_null(pending_error, span);
            self.assign(
                Place::local(outcome),
                Rvalue::Use(Operand::Constant(Constant::Int(tag as i64))),
                span,
            );
            self.goto(run_finally, span);
        }

        // Error -> check fatal (D6: fatal errors bypass finally immediately), else store pending_error.
        self.current = Some(on_error_block);
        let raw_err = self.new_unscoped_temp(Type::Any, span);
        self.assign(Place::local(raw_err), Rvalue::CaughtError, span);
        if let Some(rs) = raw_res {
            self.push_statement(StatementKind::StorageDead(rs), span);
        }
        if let Some(rets) = raw_ret {
            self.push_statement(StatementKind::StorageDead(rets), span);
        }
        let is_fatal = self.new_unscoped_temp(Type::Bool, span);
        self.assign(
            Place::local(is_fatal),
            Rvalue::ErrorIsFatal(Place::local(raw_err)),
            span,
        );
        let (fatal_block, catchable_block) =
            self.switch_on_bool(Operand::Move(Place::local(is_fatal), span), span);

        self.current = Some(fatal_block);
        self.push_statement(StatementKind::StorageDead(is_fatal), span);
        self.emit_re_raise(Operand::Move(Place::local(raw_err), span), span);

        self.current = Some(catchable_block);
        self.push_statement(StatementKind::StorageDead(is_fatal), span);
        self.assign(
            Place::local(pending_error),
            Rvalue::WrapNullable(Operand::Move(Place::local(raw_err), span)),
            span,
        );
        self.push_statement(StatementKind::StorageDead(raw_err), span);
        if let Some((pending, _)) = &pending_result {
            self.assign_null(*pending, span);
        }
        if let Some((pending, _)) = &pending_return {
            self.assign_null(*pending, span);
        }
        self.assign(
            Place::local(outcome),
            Rvalue::Use(Operand::Constant(Constant::Int(error_tag))),
            span,
        );
        self.goto(run_finally, span);

        // Run `finally` inline with `pending_scope` open on `self.scopes`.
        self.current = Some(run_finally);
        self.push_scope(finally_span);
        if self.composes(finally) {
            let ordinal = self.region_ordinal(RegionKind::Try);
            self.open_region(GroupStep::Finally { ordinal }, finally_span);
        }
        self.expression_into(None, finally);
        self.pop_scope();

        // Pop `pending_scope` now so each post-finally resume arm emits its exit once before
        // performing any outer return/break/continue.
        let pending_scope = self.scopes.pop().expect("pending_scope is open");
        if self.current.is_none() {
            // `finally` itself always exited or threw: its exit already exited `pending_scope`.
            return;
        }

        // Dispatch on `outcome` after `finally` completes normally.
        let error_resume = self.new_block();
        let mut switch_targets: Vec<(u64, BlockId)> = Vec::new();
        let normal_resume = outlined.has_normal.then(|| {
            let b = self.new_block();
            switch_targets.push((0, b));
            b
        });
        let mut exit_resumes: Vec<(TryExit, BlockId)> = Vec::with_capacity(outlined.exits.len());
        for (i, exit) in outlined.exits.iter().enumerate() {
            let b = self.new_block();
            switch_targets.push(((i + 1) as u64, b));
            exit_resumes.push((*exit, b));
        }
        if switch_targets.is_empty() {
            self.goto(error_resume, finally_span);
        } else {
            self.terminate(
                TerminatorKind::SwitchInt {
                    value: Operand::Copy(Place::local(outcome), finally_span),
                    targets: switch_targets,
                    otherwise: error_resume,
                },
                finally_span,
            );
        }

        // 1. Normal completion resume.
        let mut normal_end = None;
        if let Some(block) = normal_resume {
            self.current = Some(block);
            if let Some((pending, v_ty)) = &pending_result {
                if let Some(dest) = destination {
                    let op = self.take_from_nullable_slot(*pending, v_ty, finally_span);
                    self.assign(dest.clone(), Rvalue::Use(op), finally_span);
                }
            } else if let Some(dest) = destination {
                self.assign_unit(dest, finally_span);
            }
            self.exit_detached_scope(&pending_scope, finally_span);
            normal_end = self.current;
        }

        // 2. Pending exit resumes (return, break, continue).
        for (exit, block) in exit_resumes {
            self.current = Some(block);
            match exit {
                TryExit::Return => {
                    if let Some((pending, r_ty)) = &pending_return {
                        let hold = self.new_unscoped_temp(r_ty.clone(), finally_span);
                        let op = self.take_from_nullable_slot(*pending, r_ty, finally_span);
                        self.assign(Place::local(hold), Rvalue::Use(op), finally_span);
                        self.exit_detached_scope(&pending_scope, finally_span);
                        self.perform_return_from_unscoped(Some(hold), finally_span);
                    } else {
                        self.exit_detached_scope(&pending_scope, finally_span);
                        self.perform_return_from_unscoped(None, finally_span);
                    }
                }
                TryExit::Break(loop_stmt) => {
                    self.exit_detached_scope(&pending_scope, finally_span);
                    self.lower_break(Some(loop_stmt), finally_span);
                }
                TryExit::Continue(loop_stmt) => {
                    self.exit_detached_scope(&pending_scope, finally_span);
                    self.lower_continue(Some(loop_stmt), finally_span);
                }
            }
        }

        // 3. Pending error resume: re-raise original error unchanged.
        self.current = Some(error_resume);
        let err_hold = self.new_unscoped_temp(Type::Any, finally_span);
        self.assign(
            Place::local(err_hold),
            Rvalue::Use(Operand::Move(
                Place::local(pending_error).project(Projection::Payload),
                finally_span,
            )),
            finally_span,
        );
        self.exit_detached_scope(&pending_scope, finally_span);
        self.emit_re_raise(
            Operand::Move(Place::local(err_hold), finally_span),
            finally_span,
        );

        self.current = normal_end;
    }

    /// Moves each outer local in `moved` into a fresh initialized nullable slot in the current
    /// scope so the outlined body can take ownership atomically via `Rvalue::TakeNullable`.
    /// When `binding` is already a `MoveSlot` capture in an enclosing `BodyOwner::Try`, this
    /// atomically takes it via `TakeNullable(existing_cap)` so the outer body's borrow checker
    /// records the move and rejects any subsequent read/move in `catch`, `finally`, or later code.
    fn prepare_move_slots(
        &mut self,
        outer_locals: &[TreeLocalId],
        moved: &HashSet<TreeLocalId>,
        span: Span,
    ) -> HashMap<TreeLocalId, (LocalId, Type)> {
        let mut slots = HashMap::new();
        for &binding in outer_locals {
            if !moved.contains(&binding) {
                continue;
            }
            if let Some(&existing_cap) = self.move_captures.get(&binding) {
                let orig_ty = self.tree.locals[binding].ty.clone();
                let slot_ty = self.local_type(existing_cap).clone();
                let slot_local = self.new_temporary(slot_ty, span);
                self.assign(
                    Place::local(slot_local),
                    Rvalue::TakeNullable(Place::local(existing_cap)),
                    span,
                );
                slots.insert(binding, (slot_local, orig_ty));
                continue;
            }
            let Some(parent_place) = self.bindings.get(&binding).cloned() else {
                continue;
            };
            let orig_ty = self.place_type(&parent_place);
            let slot_ty = orig_ty.clone().nullable();
            let slot_local = self.new_temporary(slot_ty.clone(), span);
            let op = self.move_or_copy(parent_place, span);
            let rv = if slot_ty == orig_ty {
                Rvalue::Use(op)
            } else {
                Rvalue::WrapNullable(op)
            };
            self.assign(Place::local(slot_local), rv, span);
            slots.insert(binding, (slot_local, orig_ty));
        }
        slots
    }

    /// Outlines a guarded region into a [`BodyOwner::Try`] child body of `self`.
    fn outline_try_region(
        &mut self,
        outer_locals: &[TreeLocalId],
        move_slots: &HashMap<TreeLocalId, (LocalId, Type)>,
        result_ty: Option<Type>,
        span: Span,
        build: impl FnOnce(&mut Builder<'_>, Option<&Place>),
    ) -> OutlinedTry {
        let index = self.try_count;
        self.try_count += 1;
        let try_id = self.bodies.reserve();
        let owner = BodyOwner::Try {
            parent: self.id,
            index,
        };
        let enclosing_ret = self.enclosing_return_type();
        let outer_loops = self.all_enclosing_loops();

        // Collect capture specifications from `self` before mutably borrowing `self.bodies`.
        enum CaptureSpec {
            Cell {
                binding: TreeLocalId,
                decl: LocalDeclaration,
                parent: Place,
            },
            MoveSlot {
                binding: TreeLocalId,
                orig_ty: Type,
                decl: LocalDeclaration,
                parent: Place,
            },
            Whole {
                binding: TreeLocalId,
                decl: LocalDeclaration,
                shared: bool,
                parent: Place,
            },
            Path {
                binding: TreeLocalId,
                projs: Vec<Projection>,
                decl: LocalDeclaration,
                shared: bool,
                parent: Place,
            },
        }
        let mut capture_specs: Vec<CaptureSpec> = Vec::new();
        for &binding in outer_locals {
            let tree_local = &self.tree.locals[binding];
            if let Some(&(slot_local, ref orig_ty)) = move_slots.get(&binding) {
                let slot_ty = self.local_type(slot_local).clone();
                capture_specs.push(CaptureSpec::MoveSlot {
                    binding,
                    orig_ty: orig_ty.clone(),
                    decl: LocalDeclaration {
                        ty: slot_ty,
                        kind: LocalKind::Capture,
                        mutable: true,
                        is_cell: false,
                        name: Some(tree_local.name.clone()),
                        binding: Some(binding),
                        parameter_kind: ParameterKind::Plain,
                        is_inline_parameter: false,
                        span: tree_local.span,
                        scope_rank: 0,
                    },
                    parent: Place::local(slot_local),
                });
                continue;
            }
            if let Some(parent_place) = self.bindings.get(&binding) {
                if tree_local.is_cell {
                    let mut cell_place = parent_place.clone();
                    if matches!(cell_place.projections.last(), Some(Projection::Deref)) {
                        cell_place.projections.pop();
                    }
                    capture_specs.push(CaptureSpec::Cell {
                        binding,
                        decl: LocalDeclaration {
                            ty: Type::Rc(Box::new(tree_local.ty.clone())),
                            kind: LocalKind::Capture,
                            mutable: false,
                            is_cell: true,
                            name: Some(tree_local.name.clone()),
                            binding: Some(binding),
                            parameter_kind: ParameterKind::Plain,
                            is_inline_parameter: false,
                            span: tree_local.span,
                            scope_rank: 0,
                        },
                        parent: cell_place,
                    });
                } else {
                    let ty = self.place_type(parent_place);
                    let mutable = self.locals[parent_place.local].mutable;
                    let parameter_kind = self.locals[parent_place.local].parameter_kind;
                    let is_inline_parameter = self.locals[parent_place.local].is_inline_parameter;
                    let shared = self.shared_captures.contains(&parent_place.local);
                    capture_specs.push(CaptureSpec::Whole {
                        binding,
                        decl: LocalDeclaration {
                            ty,
                            kind: LocalKind::Capture,
                            mutable,
                            is_cell: false,
                            name: Some(tree_local.name.clone()),
                            binding: Some(binding),
                            parameter_kind,
                            is_inline_parameter,
                            span: tree_local.span,
                            scope_rank: 0,
                        },
                        shared,
                        parent: parent_place.clone(),
                    });
                }
            } else if self.path_captured.contains(&binding) {
                let mut paths: Vec<(Vec<Projection>, LocalId)> = self
                    .path_bindings
                    .iter()
                    .filter(|((b, _), _)| *b == binding)
                    .map(|((_, projs), &local)| (projs.clone(), local))
                    .collect();
                paths.sort_by_key(|(_, local)| *local);
                for (projs, parent_cap) in paths {
                    let decl = &self.locals[parent_cap];
                    let shared = self.shared_captures.contains(&parent_cap);
                    capture_specs.push(CaptureSpec::Path {
                        binding,
                        projs,
                        decl: LocalDeclaration {
                            ty: decl.ty.clone(),
                            kind: LocalKind::Capture,
                            mutable: decl.mutable,
                            is_cell: false,
                            name: decl.name.clone(),
                            binding: Some(binding),
                            parameter_kind: decl.parameter_kind,
                            is_inline_parameter: decl.is_inline_parameter,
                            span: decl.span,
                            scope_rank: 0,
                        },
                        shared,
                        parent: Place::local(parent_cap),
                    });
                }
            }
        }

        let mut inner = Builder::new(
            self.file,
            self.types,
            &mut *self.bodies,
            self.tree,
            try_id,
            owner,
            span,
        );
        inner.type_parameters = self.type_parameters.clone();
        inner.set_return_type(Type::Int, span);
        // Forward `@TrackCaller` location into the outlined body as its only argument (`_1`).
        if self.caller_location {
            inner.add_argument(
                Type::Long,
                Some(super::CALLER_LOCATION.to_string()),
                None,
                span,
            );
            inner.caller_location = true;
        }
        inner.try_context = Some(TryContext {
            enclosing_return_type: enclosing_ret.clone(),
            outer_loops,
            exits: Vec::new(),
            needs_return_slot: false,
        });

        // Bind captured outer locals as `LocalKind::Capture` locals in `inner` and record the
        // corresponding places in `self`.
        let mut captures: Vec<Place> = Vec::with_capacity(capture_specs.len());
        for spec in capture_specs {
            match spec {
                CaptureSpec::Cell {
                    binding,
                    decl,
                    parent,
                } => {
                    let cap_local = inner.add_local(decl);
                    inner.capture_count += 1;
                    inner
                        .bindings
                        .insert(binding, Place::local(cap_local).project(Projection::Deref));
                    captures.push(parent);
                }
                CaptureSpec::MoveSlot {
                    binding,
                    orig_ty,
                    decl,
                    parent,
                } => {
                    let slot_ty = decl.ty.clone();
                    let cap_local = inner.add_local(decl);
                    inner.capture_count += 1;
                    inner.move_captures.insert(binding, cap_local);
                    inner.move_capture_locals.insert(cap_local);
                    let place = if slot_ty == orig_ty {
                        Place::local(cap_local)
                    } else {
                        Place::local(cap_local).project(Projection::Payload)
                    };
                    inner.bindings.insert(binding, place);
                    captures.push(parent);
                }
                CaptureSpec::Whole {
                    binding,
                    decl,
                    shared,
                    parent,
                } => {
                    let cap_local = inner.add_local(decl);
                    inner.capture_count += 1;
                    if shared {
                        inner.shared_captures.insert(cap_local);
                    }
                    inner.bindings.insert(binding, Place::local(cap_local));
                    captures.push(parent);
                }
                CaptureSpec::Path {
                    binding,
                    projs,
                    decl,
                    shared,
                    parent,
                } => {
                    let cap_local = inner.add_local(decl);
                    inner.capture_count += 1;
                    if shared {
                        inner.shared_captures.insert(cap_local);
                    }
                    inner.path_bindings.insert((binding, projs), cap_local);
                    inner.path_captured.insert(binding);
                    captures.push(parent);
                }
            }
        }

        // Lower the guarded region. When it produces a value, hold `res_tmp` in an outer scope
        // around the body scope so:
        // - inner locals and drop hooks finish BEFORE `WriteOut(Result)` runs (if a drop hook
        //   throws, `res_tmp` is owned by `inner`'s shadow frame and released cleanly), and
        // - `return`/`break`/`continue` exits from inside the body exit the outer scope too,
        //   leaving `res_tmp` `StorageDead` on every path to `Return` (its drop is elided by
        //   drop elaboration since it is uninitialized on early-exit paths).
        inner.push_scope(span);
        let res_tmp = result_ty
            .as_ref()
            .map(|ty| inner.new_temporary(ty.clone(), span));
        inner.push_scope(span);
        let res_place = res_tmp.map(Place::local);
        build(&mut inner, res_place.as_ref());
        inner.pop_scope();

        let has_normal = inner.current.is_some();
        let has_result_slot = has_normal && result_ty.is_some();
        if has_normal {
            if let Some(res_local) = res_tmp {
                let op = inner.move_or_copy(Place::local(res_local), span);
                inner.push_statement(
                    StatementKind::WriteOut {
                        slot: TryOutSlot::Result,
                        value: op,
                    },
                    span,
                );
                inner.record_moved(res_local);
            }
            inner.pop_scope();
            inner.assign(
                Place::return_place(),
                Rvalue::Use(Operand::Constant(Constant::Int(0))),
                span,
            );
            match inner.return_block {
                Some(block) => inner.goto(block, span),
                None => inner.emit_return(),
            }
        } else {
            inner.discard_scope();
        }
        if let Some(block) = inner.return_block {
            inner.current = Some(block);
            inner.emit_return();
        }

        let ctx = inner.try_context.take().expect("try_context is set");
        let exits = ctx.exits;
        let exit_kinds: Vec<TryExitKind> = exits
            .iter()
            .map(|exit| match *exit {
                TryExit::Return => TryExitKind::Return,
                TryExit::Break(loop_stmt) => {
                    let depth = ctx
                        .outer_loops
                        .iter()
                        .position(|l| *l == loop_stmt)
                        .unwrap_or(0) as u32;
                    TryExitKind::Break(depth)
                }
                TryExit::Continue(loop_stmt) => {
                    let depth = ctx
                        .outer_loops
                        .iter()
                        .position(|l| *l == loop_stmt)
                        .unwrap_or(0) as u32;
                    TryExitKind::Continue(depth)
                }
            })
            .collect();
        let has_return_slot = ctx.needs_return_slot;

        let mut body = inner.finish();
        if has_result_slot {
            body.try_result_type = result_ty;
        }
        if has_return_slot {
            body.try_return_type = Some(enclosing_ret);
        }
        body.try_exits = Some(TryExitProtocol {
            has_normal,
            exits: exit_kinds,
        });
        self.bodies.fill(try_id, body);

        OutlinedTry {
            body_id: try_id,
            captures,
            exits,
            has_normal,
            has_result_slot,
            has_return_slot,
        }
    }

    /// Handles `return` inside an outlined [`BodyOwner::Try`] body.
    pub(super) fn lower_try_return(&mut self, value: Option<ExpressionId>, span: Span) {
        let enclosing_ret = self
            .try_context
            .as_ref()
            .expect("try_context is active")
            .enclosing_return_type
            .clone();
        let has_value = enclosing_ret != Type::Unit && enclosing_ret != Type::Nothing;
        let hold = if has_value {
            // Evaluate the return expression in an inner scope so all locals of the `try` body
            // remain live while computing it, then move into an unscoped temp that stays alive
            // while exiting inner scopes (so if a drop hook throws, `hold` is released cleanly).
            self.push_scope(span);
            let val_tmp = self.new_temporary(enclosing_ret.clone(), span);
            if let Some(value) = value {
                self.expression_into(Some(&Place::local(val_tmp)), value);
            }
            if self.current.is_none() {
                self.pop_scope();
                return;
            }
            let hold = self.new_unscoped_temp(enclosing_ret, span);
            let op = self.move_or_copy(Place::local(val_tmp), span);
            self.assign(Place::local(hold), Rvalue::Use(op), span);
            self.record_moved(val_tmp);
            self.pop_scope();
            Some(hold)
        } else {
            if let Some(value) = value {
                self.expression_into(None, value);
            }
            if self.current.is_none() {
                return;
            }
            None
        };
        self.perform_return_from_unscoped(hold, span);
    }

    /// Performs a `return` (with optional unscoped, already-initialized value `hold`) in the
    /// current body — either returning directly from a function/closure, or writing `Return`
    /// out-slot and returning the `Return` exit tag if `self` is itself a [`BodyOwner::Try`].
    pub(super) fn perform_return_from_unscoped(&mut self, hold: Option<LocalId>, span: Span) {
        if let Some(ctx) = self.try_context.as_mut() {
            let tag = ctx.register_exit(TryExit::Return);
            if hold.is_some() {
                ctx.needs_return_slot = true;
            }
            self.exit_scopes_returning(1, span);
            if self.current.is_none() {
                return;
            }
            if let Some(hold) = hold {
                let op = self.move_or_copy(Place::local(hold), span);
                self.push_statement(
                    StatementKind::WriteOut {
                        slot: TryOutSlot::Return,
                        value: op,
                    },
                    span,
                );
                self.push_statement(StatementKind::StorageDead(hold), span);
            }
            self.assign(
                Place::return_place(),
                Rvalue::Use(Operand::Constant(Constant::Int(tag as i64))),
                span,
            );
            let mut block = self.return_block.take();
            self.goto_lazy(&mut block, span);
            self.return_block = block;
        } else {
            if let Some(hold) = hold {
                let op = self.move_or_copy(Place::local(hold), span);
                self.assign(Place::return_place(), Rvalue::Use(op), span);
                self.push_statement(StatementKind::StorageDead(hold), span);
            } else {
                self.assign_unit(&Place::return_place(), span);
            }
            self.exit_scopes_returning(1, span);
            let mut block = self.return_block.take();
            self.goto_lazy(&mut block, span);
            self.return_block = block;
        }
    }

    /// Handles `break` / `continue` targeting an enclosing loop outside this [`BodyOwner::Try`].
    pub(super) fn lower_try_loop_exit(&mut self, exit: TryExit, span: Span) {
        let tag = self
            .try_context
            .as_mut()
            .expect("try_context is active")
            .register_exit(exit);
        self.exit_scopes_to(1, Some(span));
        if self.current.is_none() {
            return;
        }
        self.assign(
            Place::return_place(),
            Rvalue::Use(Operand::Constant(Constant::Int(tag as i64))),
            span,
        );
        let mut block = self.return_block.take();
        self.goto_lazy(&mut block, span);
        self.return_block = block;
    }

    /// Emits `Call(BuiltinFunction::ReRaise, [err], target: None)`.
    fn emit_re_raise(&mut self, error: Operand, span: Span) {
        let dest = Place::local(self.new_unscoped_temp(Type::Nothing, span));
        self.emit_call(
            Callee::Builtin(BuiltinFunction::ReRaise),
            vec![error],
            vec![Type::Any],
            vec![ParameterKind::Plain],
            Vec::new(),
            dest,
            false,
            false,
            span,
        );
    }

    /// Allocates a temporary local and marks it `StorageLive` WITHOUT adding it to `self.scopes`.
    /// The caller explicitly emits `StorageDead` on every non-diverging path.
    fn new_unscoped_temp(&mut self, ty: Type, span: Span) -> LocalId {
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
        self.rank(local);
        self.push_statement(StatementKind::StorageLive(local), span);
        local
    }

    /// `Operand::Copy` if `place`'s type is `Copy`, else `Operand::Move`.
    fn move_or_copy(&self, place: Place, span: Span) -> Operand {
        let ty = self.place_type(&place);
        if self.is_copy(&ty) {
            Operand::Copy(place, span)
        } else {
            Operand::Move(place, span)
        }
    }

    /// Assigns `Constant::Null` of `slot`'s nullable type to `slot`.
    fn assign_null(&mut self, slot: LocalId, span: Span) {
        let ty = self.local_type(slot).clone();
        self.assign(
            Place::local(slot),
            Rvalue::Use(Operand::Constant(Constant::Null(ty))),
            span,
        );
    }

    /// Moves/copies `raw` (type `inner_ty`) into `slot` (type `inner_ty.nullable()`), wrapping
    /// with `Rvalue::WrapNullable` only when `slot`'s type is not already `inner_ty`.
    fn store_into_nullable_slot(
        &mut self,
        slot: LocalId,
        inner_ty: &Type,
        raw: LocalId,
        span: Span,
    ) {
        let op = self.move_or_copy(Place::local(raw), span);
        let rvalue = if self.local_type(slot) == inner_ty {
            Rvalue::Use(op)
        } else {
            Rvalue::WrapNullable(op)
        };
        self.assign(Place::local(slot), rvalue, span);
    }

    /// Moves/copies `inner_ty` out of `slot` (type `inner_ty.nullable()`), projecting
    /// `Projection::Payload` only when `slot`'s type is not already `inner_ty`.
    fn take_from_nullable_slot(&self, slot: LocalId, inner_ty: &Type, span: Span) -> Operand {
        let place = if self.local_type(slot) == inner_ty {
            Place::local(slot)
        } else {
            Place::local(slot).project(Projection::Payload)
        };
        if self.is_copy(inner_ty) {
            Operand::Copy(place, span)
        } else {
            Operand::Move(place, span)
        }
    }

    /// Returns `Some(ty)` if a `try` expression needs a normal-completion result slot.
    fn value_slot_type(destination: Option<&Place>, ty: &Type) -> Option<Type> {
        if destination.is_some() && *ty != Type::Unit && *ty != Type::Nothing {
            Some(ty.clone())
        } else {
            None
        }
    }

    /// Emits drops and `StorageDead`s for a `Scope` already popped from `self.scopes`.
    fn exit_detached_scope(&mut self, scope: &Scope, span: Span) {
        self.exit_scope_data(scope, Some(span));
    }

    /// Collects outer `TreeLocalId`s (those already present in `self.bindings` or
    /// `self.path_captured`) referenced anywhere inside `expr`.
    fn collect_outer_locals_expr(
        &self,
        expr: ExpressionId,
        seen: &mut HashSet<TreeLocalId>,
        out: &mut Vec<TreeLocalId>,
    ) {
        let node = &self.tree.expressions[expr];
        match &node.kind {
            ExpressionKind::Local(local) => {
                if (self.bindings.contains_key(local) || self.path_captured.contains(local))
                    && seen.insert(*local)
                {
                    out.push(*local);
                }
            }
            ExpressionKind::Closure { captures, .. } => {
                for capture in captures {
                    let local = capture.local;
                    if (self.bindings.contains_key(&local) || self.path_captured.contains(&local))
                        && seen.insert(local)
                    {
                        out.push(local);
                    }
                }
            }
            kind => {
                let mut statements = Vec::new();
                let children = kind.children(&mut statements);
                for child in children {
                    self.collect_outer_locals_expr(child, seen, out);
                }
                for statement in statements {
                    self.collect_outer_locals_stmt(statement, seen, out);
                }
            }
        }
    }

    fn collect_outer_locals_stmt(
        &self,
        stmt: StatementId,
        seen: &mut HashSet<TreeLocalId>,
        out: &mut Vec<TreeLocalId>,
    ) {
        for child in self.tree.statements[stmt].kind.children() {
            self.collect_outer_locals_expr(child, seen, out);
        }
    }

    /// Collects outer non-cell locals moved anywhere inside `expr` (including through smart-cast /
    /// non-null narrowing, `when` pattern moves, destructuring moves, and owning closure captures).
    fn collect_moved_outer_locals_expr(
        &self,
        expr: ExpressionId,
        moved: &mut HashSet<TreeLocalId>,
    ) {
        let node = &self.tree.expressions[expr];
        match &node.kind {
            ExpressionKind::Move { place } => {
                if let Some(local) = self.root_local_peeling_casts(*place) {
                    if self.bindings.contains_key(&local) && !self.tree.locals[local].is_cell {
                        moved.insert(local);
                    }
                } else {
                    self.collect_moved_outer_locals_expr(*place, moved);
                }
            }
            ExpressionKind::When {
                subject, branches, ..
            } => {
                if let Some(subj) = subject {
                    if branches
                        .iter()
                        .any(|b| b.patterns.iter().any(prism_typed_tree::Pattern::moves))
                    {
                        if let Some(local) = self.root_local_peeling_casts(*subj) {
                            if self.bindings.contains_key(&local)
                                && !self.tree.locals[local].is_cell
                            {
                                moved.insert(local);
                            }
                        }
                    }
                    self.collect_moved_outer_locals_expr(*subj, moved);
                }
                for branch in branches {
                    let mut exprs = Vec::new();
                    for pat in &branch.patterns {
                        pat.expressions(&mut exprs);
                    }
                    for e in exprs {
                        self.collect_moved_outer_locals_expr(e, moved);
                    }
                    if let Some(guard) = branch.guard {
                        self.collect_moved_outer_locals_expr(guard, moved);
                    }
                    self.collect_moved_outer_locals_expr(branch.body, moved);
                }
            }
            ExpressionKind::Closure { captures, .. } => {
                for capture in captures {
                    if capture.mode == TreeCaptureMode::Moved
                        && capture.projections.is_empty()
                        && self.bindings.contains_key(&capture.local)
                        && !self.tree.locals[capture.local].is_cell
                    {
                        moved.insert(capture.local);
                    }
                }
            }
            kind => {
                let mut statements = Vec::new();
                for child in kind.children(&mut statements) {
                    self.collect_moved_outer_locals_expr(child, moved);
                }
                for statement in statements {
                    self.collect_moved_outer_locals_stmt(statement, moved);
                }
            }
        }
    }

    fn collect_moved_outer_locals_stmt(&self, stmt: StatementId, moved: &mut HashSet<TreeLocalId>) {
        let kind = &self.tree.statements[stmt].kind;
        if let TreeStatementKind::Destructure { pattern, value } = kind {
            if pattern.moves() {
                if let Some(local) = self.root_local_peeling_casts(*value) {
                    if self.bindings.contains_key(&local) && !self.tree.locals[local].is_cell {
                        moved.insert(local);
                    }
                }
            }
        }
        for child in kind.children() {
            self.collect_moved_outer_locals_expr(child, moved);
        }
    }
}
