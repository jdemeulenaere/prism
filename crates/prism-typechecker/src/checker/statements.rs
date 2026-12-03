//! Statements and control flow: blocks, local declarations, loops, `when`, and the
//! expressions whose value is discarded.

use super::ownership::Adjustment;
use super::{patterns, Origin, TypeChecker};
use crate::builder::LoopJumps;
use crate::error::TypeError;
use crate::exhaustiveness;
use crate::flow::FactList;
use crate::scope::Mutability;
use crate::types::{NominalId, Type, TypeRelations};
use prism_ast::expr::{Expr, ExprKind, PatternKind, WhenBranch, WhenPattern};
use prism_ast::statement::{Block, Statement, StatementKind};
use prism_ast::Span;
use prism_typed_tree::{
    ExpressionId, ExpressionKind, ForIteration, LocalKind, Pattern, StatementId,
    StatementKind as TreeStatementKind,
};

/// The name of the `val` that holds a `when`'s subject that is not a path, for Kotlin's
/// conditions to read (D12 of `data-enum-sealed`); no source can spell it.
const HIDDEN_SUBJECT: &str = "when#subject";

/// How the value of a `when` is used.
#[derive(Debug, Clone, Copy)]
pub(super) enum WhenUse<'a> {
    /// The value is discarded: no `else` or common branch type is needed.
    Statement,
    /// The value is used, and its type is the join of the branch types.
    Infer,
    /// The value is used, and every branch is checked against the expected type.
    Check(&'a Type),
    /// The value is used, and every branch is checked against `written` in ABI calling form
    /// `erased` (D13 of `shared-function-values`).
    CheckInForm { written: &'a Type, erased: &'a Type },
}

/// How the value of a `try` is used.
#[derive(Debug, Clone, Copy)]
pub(super) enum TryUse<'a> {
    /// The value is discarded: branches need no common type and the result is `Unit`.
    Statement,
    /// The value is used, and its type is the join of the `try` and `catch` bodies.
    Infer,
    /// The value is used, and the `try` and `catch` bodies are checked against `expected`.
    Check(&'a Type),
    /// The value is used, and the `try` and `catch` bodies are checked against `written` in ABI
    /// calling form `erased` (D13 of `shared-function-values`).
    CheckInForm { written: &'a Type, erased: &'a Type },
}

impl TypeChecker {
    // Also ownership: an initializer is consumed, and a `Copy` property read is copied out.
    /// Typechecks a local declaration and binds it in the current scope.
    pub(super) fn check_local(
        &mut self,
        is_var: bool,
        is_weak: bool,
        name: &str,
        annotation: Option<&prism_ast::types::Type>,
        initializer: &Expr,
        span: Span,
    ) -> StatementId {
        let (mut initializer, var_ty) = if let Some(a) = annotation {
            self.check_annotation_names(a);
            let expected = self.lower_type(a);
            if is_weak {
                self.check_weak_type(&expected, a.span);
            }
            let id = self.with_consuming(true, |c| c.check_expr(initializer, &expected));
            (id, expected)
        } else {
            let id = self.with_consuming(true, |c| c.infer_expr(initializer));
            match self.ty(id) {
                // A property of a `Copy` type read into a binding is a copy of the value, as a
                // Kotlin property read is, even when its getter lends it (`val n =
                // count.value`, D14 of `library-state`): the getter's access ends with the copy.
                Type::Reference {
                    mutable: false,
                    inner,
                } if self.is_property_read(initializer) && self.is_copy(&inner) => {
                    let id = self.apply_adjustment(
                        id,
                        Adjustment::CopyOut {
                            layers: 1,
                            through_nullable: false,
                        },
                        &inner,
                    );
                    (id, *inner)
                }
                ty => (id, ty),
            }
        };

        let var_ty = if is_weak && annotation.is_none() {
            let weak_ty = self.infer_weak_type(var_ty, span, true);
            if weak_ty != self.ty(initializer) && weak_ty != Type::Error {
                initializer = self.coerce_to(initializer, &weak_ty);
            }
            weak_ty
        } else {
            var_ty
        };
        if is_weak && var_ty != Type::Error && self.ty(initializer) != Type::Error {
            initializer = self.add(
                ExpressionKind::WeakMake { value: initializer },
                var_ty.clone(),
                span,
            );
        }

        let mutability = if is_var {
            Mutability::Var
        } else {
            Mutability::Val
        };
        let sym = self.bind_local_weak(name, var_ty, mutability, LocalKind::Let, is_weak, span);
        let local = Self::local_of(&sym).expect("a bound local");
        self.define_local(sym);
        // A local of nullable type initialized by a value that is not `null` is not `null`
        // (D2 of `smart-casts`), except a `@Weak` local whose target may be gone by the next read.
        if !is_weak {
            self.learn_from_initializer(local, initializer);
        }
        self.builder
            .add_statement(TreeStatementKind::Let { local, initializer }, span)
    }

    /// Typechecks a statement of a block into `statements`, after the statements its check put
    /// before it (a destructuring through `componentN` declares several locals, D7 of
    /// `data-enum-sealed`).
    pub(super) fn check_statement_into(
        &mut self,
        statement: &Statement,
        statements: &mut Vec<StatementId>,
    ) {
        let id = self.check_statement(statement);
        statements.append(&mut self.statements_before);
        statements.push(id);
    }

    /// Typechecks a statement of a block.
    pub(super) fn check_statement(&mut self, statement: &Statement) -> StatementId {
        match &statement.kind {
            StatementKind::Local {
                is_var,
                name,
                ty,
                initializer,
                delegate: Some(by_span),
            } => self.check_delegated_local(
                *is_var,
                name,
                ty.as_ref(),
                initializer,
                *by_span,
                statement.span,
            ),
            StatementKind::Local {
                is_var,
                name,
                ty,
                initializer,
                delegate: None,
            } => {
                let is_weak =
                    prism_ast::has_annotation(&statement.annotations, prism_ast::WEAK_ANNOTATION);
                self.check_local(
                    *is_var,
                    is_weak,
                    name,
                    ty.as_ref(),
                    initializer,
                    statement.span,
                )
            }
            StatementKind::Destructure {
                is_var,
                entries,
                initializer,
            } => self.check_destructure(*is_var, entries, initializer, statement.span),
            StatementKind::Assign { target, value } => {
                let checked = self.check_assignment(target, value, statement.span);
                // A target inferred while looking for `set` is taken by then.
                self.preinferred_places.clear();
                checked
            }
            StatementKind::CompoundAssign {
                operator,
                target,
                value,
            } => {
                let checked =
                    self.check_compound_assignment(*operator, target, value, statement.span);
                self.preinferred_places.clear();
                checked
            }
            // `x++` as a statement is the compound assignment `x += 1` (D10 of
            // `kotlin-spellings`).
            StatementKind::Expression(Expr {
                kind:
                    ExprKind::Increment {
                        target, decrement, ..
                    },
                ..
            }) => self.check_increment(target, *decrement, statement.span),
            StatementKind::Expression(expr) => {
                let value = self.infer_discarded_expr(expr);
                self.builder
                    .add_statement(TreeStatementKind::Expression { value }, statement.span)
            }
            StatementKind::While { condition, body } => {
                // The condition runs before every iteration: it is checked in the loop, and
                // what it gives when true holds in the body (D6 of `smart-casts`).
                self.builder.flow.enter_loop();
                self.builder.flow.open();
                let condition = self.check_operand(condition, &Type::Bool);
                let implications = self.builder.flow.take_condition(condition);
                self.builder.flow.assume(&implications.when_true);
                let when_false = self.builder.flow.retain_current(implications.when_false);
                let id = self.builder.reserve_statement(statement.span);
                let (body, jumps) = self.check_loop_body(body, id);
                let iteration = self.builder.flow.close();
                self.builder.flow.absorb(iteration);
                self.builder.flow.exit_loop();
                // The loop ends when its condition is false, unless a `break` left it: the
                // condition ran last, whatever the body assigned before.
                if !jumps.breaks {
                    self.builder.flow.assume_now(&when_false);
                }
                self.builder
                    .set_statement(id, TreeStatementKind::While { condition, body });
                id
            }
            StatementKind::DoWhile { body, condition } => {
                // The condition is checked in the body's scope, so it sees the body's locals.
                self.env.enter_scope();
                self.builder.flow.enter_loop();
                self.builder.flow.open();
                let id = self.builder.reserve_statement(statement.span);
                self.builder.loops.push(id);
                self.builder.loop_jumps.push(Default::default());
                let mut statements = Vec::new();
                for statement in &body.statements {
                    self.check_statement_into(statement, &mut statements);
                }
                if let Some(tail) = &body.tail {
                    statements.push(self.check_discarded_tail(tail));
                }
                self.builder.loops.pop();
                let jumps = self.builder.loop_jumps.pop().unwrap_or_default();
                let kind = ExpressionKind::Block {
                    statements,
                    tail: None,
                    close_brace: body.close_brace,
                };
                let body_id = self.add(kind, Type::Unit, body.span);
                // A `continue` reaches the condition from the middle of the body: the
                // condition then sees what the body assigned, and none of what it learned (D6
                // of `smart-casts`).
                if jumps.continues {
                    let iteration = self.builder.flow.close();
                    self.builder.flow.absorb(iteration);
                    self.builder.flow.flush_kept();
                    self.builder.flow.open();
                }
                let condition = self.check_operand(condition, &Type::Bool);
                let implications = self.builder.flow.take_condition(condition);
                let when_false = self.builder.flow.retain_current(implications.when_false);
                let iteration = self.builder.flow.close();
                self.builder.flow.absorb(iteration);
                self.builder.flow.exit_loop();
                if !jumps.breaks {
                    self.builder.flow.assume_now(&when_false);
                }
                self.env.exit_scope();
                self.builder.set_statement(
                    id,
                    TreeStatementKind::DoWhile {
                        body: body_id,
                        condition,
                    },
                );
                id
            }
            StatementKind::For {
                variable,
                variable_span,
                iterable,
                body,
                ..
            } => {
                // The hidden locals of Kotlin's protocol live in a scope of the loop's own.
                self.env.enter_scope();
                let (iterable_id, iteration, variable_ty) = self.check_iterable(iterable);
                let shared = match &iteration {
                    ForIteration::Cursor(protocol) => !protocol.mutable,
                    ForIteration::Range | ForIteration::String | ForIteration::Protocol(_) => false,
                };
                if shared {
                    self.shared_loop_variables
                        .insert(*variable_span, iterable.to_string());
                }
                // The loop variable sits in a scope level above the body, so the body may
                // shadow it, as a function body may shadow a parameter.
                self.env.enter_scope();
                let sym = self.bind_local(
                    variable,
                    variable_ty,
                    Mutability::Val,
                    LocalKind::ForVariable,
                    *variable_span,
                );
                let local = Self::local_of(&sym).expect("a bound local");
                self.define_local(sym);
                let id = self.builder.reserve_statement(statement.span);
                self.builder.flow.enter_loop();
                self.builder.flow.open();
                let (body, _) = self.check_loop_body(body, id);
                let pass = self.builder.flow.close();
                self.builder.flow.absorb(pass);
                self.builder.flow.exit_loop();
                self.env.exit_scope();
                self.env.exit_scope();
                self.builder.set_statement(
                    id,
                    TreeStatementKind::For {
                        variable: local,
                        iterable: iterable_id,
                        iteration,
                        body,
                    },
                );
                id
            }
        }
    }

    // Also ownership: the loop borrows the list, and its variable is a reference.
    /// Checks the iterable of a `for` loop (the `loops` spec, "For Loops Over Ranges", and D9 of
    /// `collections`): read in place when it is a place and evaluated into a temporary
    /// otherwise, then read through its `&`, `&mut` and `Heap<T>` layers. A `Range` is iterated
    /// by value, binding an `Int`. A list is borrowed for the whole loop, mutably when the
    /// iterable is a `&mut` (`&mut xs`, or a `&mut List<T>` parameter), binding a `&T` or
    /// `&mut T`. Anything else is `E4002`. Returns the iterable's node, how the loop iterates and
    /// the variable's type.
    fn check_iterable(&mut self, iterable: &Expr) -> (ExpressionId, ForIteration, Type) {
        let id = self.with_origin(Origin::Value, |c| c.infer_read(iterable));
        let iterable_ty = self.ty(id);
        let peeled = self.peel_indirection_nodes(id);
        let range = Type::plain_struct(NominalId::builtin_range());
        match self.ty(peeled) {
            // The loop holds a reference to the string, a share of a place, so that a body that
            // assigns the place goes on over the string it started with (D16 of
            // `strings-as-objects`).
            Type::String => (self.consume(peeled), ForIteration::String, Type::Char),
            ty if ty.is_assignable_in(&range, &self.types) => (
                self.coerce_to(peeled, &range),
                ForIteration::Range,
                Type::Int,
            ),
            Type::Error => (self.wrap_error(peeled), ForIteration::Range, Type::Int),
            // A collection's elements are values, not places: a written `&mut` iterable has
            // nothing to lend (D11 of `kotlin-collections`).
            ty if matches!(
                &iterable.kind,
                ExprKind::Unary {
                    op: prism_ast::expr::UnaryOp::BorrowMut,
                    ..
                }
            ) && self.is_collection(&ty) =>
            {
                let help = "a collection's elements are values, not places: write 'for (i in xs.indices) xs[i] = ...' on a 'MutableList' to change them".to_string();
                self.with_origin(Origin::Value, |c| {
                    c.report_mismatch_with_help(&range, ty, iterable.span, Some(help))
                });
                (self.wrap_error(peeled), ForIteration::Range, Type::Int)
            }
            // Kotlin's protocol, unless the type's `hasNext` takes a cursor (D6 of
            // `kotlin-collections`).
            ty if self.takes_kotlin_iteration(&ty) => self.kotlin_iteration(iterable, peeled),
            ty => {
                // Any other type iterates through its cursor protocol (D11 of
                // `operator-conventions`).
                if let Some(iteration) = self.cursor_iteration(iterable, peeled, &iterable_ty) {
                    return iteration;
                }
                let mut help = "a 'for' loop iterates a 'Range', a 'List<T>', a 'String' or a type with the operators 'iterator', 'hasNext' and 'next'".to_string();
                if let Some(import) = self.unimported_module_help(&ty) {
                    help = format!("{}; {} if it declares them", help, import);
                }
                self.with_origin(Origin::Value, |c| {
                    c.report_mismatch_with_help(&range, ty, iterable.span, Some(help))
                });
                (self.wrap_error(peeled), ForIteration::Range, Type::Int)
            }
        }
    }

    /// Typechecks the body of the `while` or `for` loop `id`, whose value is discarded.
    /// Returns its node and the jumps that target the loop.
    fn check_loop_body(&mut self, body: &Block, id: StatementId) -> (ExpressionId, LoopJumps) {
        self.builder.loops.push(id);
        self.builder.loop_jumps.push(LoopJumps::default());
        let body = self.check_block(body, Some(&Type::Unit));
        self.builder.loops.pop();
        let jumps = self.builder.loop_jumps.pop().unwrap_or_default();
        (body, jumps)
    }

    /// The last expression of a block whose value is discarded, as the statement it then is:
    /// an increment is its compound assignment (D10 of `kotlin-spellings`), and anything else
    /// an expression statement.
    fn check_discarded_tail(&mut self, tail: &Expr) -> StatementId {
        if let ExprKind::Increment {
            target, decrement, ..
        } = &tail.kind
        {
            return self.check_increment(target, *decrement, tail.span);
        }
        let value = self.infer_discarded_expr(tail);
        self.builder
            .add_statement(TreeStatementKind::Expression { value }, tail.span)
    }

    /// Typechecks an expression whose value is discarded. Only `when` and `if`/`else` differ
    /// from value position: a `when` needs no `else`, and neither needs a common branch type,
    /// as in Kotlin, where `if (c) xs.removeAt(i) else i += 1` is a statement.
    fn infer_discarded_expr(&mut self, expr: &Expr) -> ExpressionId {
        match &expr.kind {
            // An increment whose value nothing uses is its compound assignment alone (D10 of
            // `kotlin-spellings`): the last expression of a lambda expected to give `Unit`, a
            // branch of an `if` used as a statement, an unbraced loop body.
            ExprKind::Increment {
                target, decrement, ..
            } => {
                let statement = self.check_increment(target, *decrement, expr.span);
                let kind = ExpressionKind::Block {
                    statements: vec![statement],
                    tail: None,
                    close_brace: expr.span,
                };
                self.add(kind, Type::Unit, expr.span)
            }
            ExprKind::When {
                subject,
                target,
                branches,
            } => self.infer_when_expr(
                subject.as_deref(),
                target.as_deref(),
                branches,
                WhenUse::Statement,
                expr.span,
            ),
            ExprKind::If {
                cond,
                then_branch,
                else_branch: Some(else_branch),
            } => {
                let condition = self.check_operand(cond, &Type::Bool);
                let (then_id, else_id) = self.in_branches(
                    condition,
                    |c| c.with_consuming(false, |c| c.infer_discarded_branch(then_branch)),
                    |c| c.with_consuming(false, |c| c.infer_discarded_branch(else_branch)),
                );
                let kind = ExpressionKind::If {
                    condition,
                    then_branch: then_id,
                    else_branch: Some(else_id),
                };
                self.add(kind, Type::Unit, expr.span)
            }
            ExprKind::Try {
                body,
                catches,
                finally,
            } => self.infer_try_expr(
                body,
                catches,
                finally.as_deref(),
                TryUse::Statement,
                expr.span,
            ),
            _ => self.infer_expr(expr),
        }
    }

    /// Typechecks a branch of an `if`/`else` statement, whose value is discarded: a block as
    /// one expected to produce `Unit` (its last expression a statement, so a nested `if` or
    /// `when` there is a statement too), and anything else, an `else if` included, as a
    /// discarded expression.
    fn infer_discarded_branch(&mut self, branch: &Expr) -> ExpressionId {
        match &branch.kind {
            ExprKind::Block(block) => self.check_block(block, Some(&Type::Unit)),
            _ => self.infer_discarded_expr(branch),
        }
    }

    // Also ownership: the tail takes the block's consuming mode.
    /// Typechecks a block. With an expected type its final expression is checked against it,
    /// except that a block expected to produce `Unit` (the body of a `Unit` function or of a
    /// closure expected to return `Unit`) discards its final value: the expression is
    /// typechecked as a statement and its type ignored (D8 of `typechecker-soundness`), and the
    /// block's node holds it as a statement, with no tail (D9 of `typed-tree`).
    pub(super) fn check_block(&mut self, block: &Block, expected: Option<&Type>) -> ExpressionId {
        // The tail produces the block's value, so it is consumed when the block is.
        let tail_consuming = std::mem::replace(&mut self.consuming, false);
        let saved_parent = std::mem::replace(&mut self.parent_consuming, false);
        self.env.enter_scope();
        let mut statements = self.with_origin(Origin::Value, |checker| {
            let mut statements = Vec::with_capacity(block.statements.len());
            for statement in &block.statements {
                checker.check_statement_into(statement, &mut statements);
            }
            statements
        });

        // The tail of a block whose expected type is `Unit` is a statement too. A checked tail
        // produces the block's value, so it keeps the expectation origin.
        let (tail, result_ty) = match (&block.tail, expected) {
            (Some(tail), Some(Type::Unit)) => {
                statements.push(self.with_origin(Origin::Value, |c| c.check_discarded_tail(tail)));
                (None, Type::Unit)
            }
            (Some(tail), Some(exp)) => {
                let id = self.with_consuming(tail_consuming, |c| c.check_expr(tail, exp));
                (Some(id), self.ty(id))
            }
            (Some(tail), None) => {
                let id = self.with_origin(Origin::Value, |c| {
                    c.with_consuming(tail_consuming, |c| c.infer_expr(tail))
                });
                (Some(id), self.ty(id))
            }
            // A block without a tail is `Unit`. When a value was expected, the mismatch is
            // reported at the last statement, which is where the value is missing.
            (None, Some(exp)) if exp != &Type::Unit && exp != &Type::Error => {
                match block.statements.last() {
                    Some(last) => {
                        self.report_mismatch(exp, Type::Unit, last.span);
                        (None, Type::Error)
                    }
                    None => (None, Type::Unit),
                }
            }
            (None, _) => (None, Type::Unit),
        };

        self.env.exit_scope();
        self.parent_consuming = saved_parent;
        let kind = ExpressionKind::Block {
            statements,
            tail,
            close_brace: block.close_brace,
        };
        self.add(kind, result_ty, block.span)
    }

    /// Checks a block whose tail expression is checked against `written` in ABI calling form
    /// `erased` (D13 of `shared-function-values`), preserving direct word-form lambda compilation
    /// and part-closure recognition through blocks, `try`, and `catch` bodies.
    pub(super) fn check_block_in_form(
        &mut self,
        block: &Block,
        written: &Type,
        erased: &Type,
        origin: Origin,
    ) -> ExpressionId {
        let tail_consuming = std::mem::replace(&mut self.consuming, false);
        let saved_parent = std::mem::replace(&mut self.parent_consuming, false);
        self.env.enter_scope();
        let statements = self.with_origin(Origin::Value, |checker| {
            let mut statements = Vec::with_capacity(block.statements.len());
            for statement in &block.statements {
                checker.check_statement_into(statement, &mut statements);
            }
            statements
        });

        let (tail, result_ty) = match &block.tail {
            Some(tail) => {
                let id = self.with_consuming(tail_consuming, |c| {
                    c.check_expr_in_form(tail, written, erased, origin)
                });
                (Some(id), self.ty(id))
            }
            None if written != &Type::Unit && written != &Type::Error => {
                match block.statements.last() {
                    Some(last) => {
                        self.report_mismatch(written, Type::Unit, last.span);
                        (None, Type::Error)
                    }
                    None => (None, Type::Unit),
                }
            }
            None => (None, Type::Unit),
        };

        self.env.exit_scope();
        self.parent_consuming = saved_parent;
        let kind = ExpressionKind::Block {
            statements,
            tail,
            close_brace: block.close_brace,
        };
        self.add(kind, result_ty, block.span)
    }

    // Also ownership: branches take the consuming mode, and a guard freezes its bindings.
    /// Typechecks a `when`. When its value is used it must be exhaustive (`E4009`), and its
    /// branches either join to a common type (`WhenUse::Infer`) or are each checked against the
    /// expected type (`WhenUse::Check`). As a statement its value is discarded, so neither
    /// applies and its type is `Unit`.
    ///
    /// Each pattern is checked against the subject (`patterns.rs`); the bindings of a branch are
    /// defined, read-only, for its guard and then for its body (D9 and D10 of
    /// `payload-patterns`). A pattern that moves a part takes the subject apart, which must then
    /// be a whole owned value (D6).
    ///
    /// `when (val x = e)` declares its subject (D9 of `smart-casts`): a `val` initialized as a
    /// local is, in a scope around the `when`, whose branches match and narrow it. Its node is
    /// a block holding the declaration and the `when`.
    pub(super) fn infer_when_expr(
        &mut self,
        declared: Option<&prism_ast::WhenSubject>,
        target: Option<&Expr>,
        branches: &[WhenBranch],
        use_: WhenUse,
        span: Span,
    ) -> ExpressionId {
        // Kotlin's conditions read the subject once each (D12 of `data-enum-sealed`): a
        // subject that is not a path is first held in a `val` of the `when`, as
        // `when (val x = e)` holds it, so that it is evaluated once.
        let hidden;
        let declared = match (declared, target) {
            (None, Some(subject))
                if Self::uses_subject_conditions(branches) && !Self::is_re_readable(subject) =>
            {
                hidden = prism_ast::WhenSubject {
                    name: HIDDEN_SUBJECT.to_string(),
                    ty: None,
                    span: subject.span,
                };
                Some(&hidden)
            }
            (declared, _) => declared,
        };
        let (Some(declared), Some(initializer)) = (declared, target) else {
            return self.infer_when(target, branches, use_, span);
        };
        self.env.enter_scope();
        let declaration_span = declared.span.merge(initializer.span);
        let declaration = self.with_origin(Origin::Value, |c| {
            c.check_local(
                false,
                false,
                &declared.name,
                declared.ty.as_ref(),
                initializer,
                declaration_span,
            )
        });
        let subject = Expr::new(ExprKind::Ident(declared.name.clone()), declared.span);
        let when = self.infer_when(Some(&subject), branches, use_, span);
        self.env.exit_scope();
        let ty = self.ty(when);
        // A block whose value is discarded holds its last expression as a statement (D9 of
        // `typed-tree`).
        let (statements, tail) = if ty == Type::Unit {
            let discarded = self
                .builder
                .add_statement(TreeStatementKind::Expression { value: when }, span);
            (vec![declaration, discarded], None)
        } else {
            (vec![declaration], Some(when))
        };
        let kind = ExpressionKind::Block {
            statements,
            tail,
            close_brace: span,
        };
        self.add(kind, ty, span)
    }

    fn infer_when(
        &mut self,
        target: Option<&Expr>,
        branches: &[WhenBranch],
        use_: WhenUse,
        span: Span,
    ) -> ExpressionId {
        let value_position = !matches!(use_, WhenUse::Statement);
        // The branches produce the value, so they are consumed when it is.
        let branch_consuming = value_position && self.parent_consuming;
        // The subject and the patterns are operands, so their expectations are plain values.
        let branch_origin = self.origin;
        self.origin = Origin::Value;
        // Patterns match the borrowed value, so a `&Enum` or `&mut Enum` subject matches as
        // `Enum`; the subject is read in place through its dereferences (D9 of `typed-tree`),
        // and the layers peeled decide the binding modes (D5 of `payload-patterns`).
        let mut layers = Vec::new();
        // A subject matched against `null` is read at its declared type, as the operand of a
        // test against `null` is (D15 of `smart-casts`).
        let tests_null = branches.iter().any(|branch| {
            branch.patterns.iter().any(|pattern| {
                matches!(
                    pattern,
                    WhenPattern::Pattern(prism_ast::Pattern {
                        kind: PatternKind::Value(Expr {
                            kind: ExprKind::Literal(prism_ast::Literal::Null),
                            ..
                        }),
                        ..
                    })
                )
            })
        });
        // So is the subject of a `when` with an `else` branch, which covers `null`: its
        // patterns match a nullable as they match its payload, so no fact is needed (D29). A
        // binding at the top of a branch takes the subject's type, and keeps the narrowed
        // one.
        let covers_null = !tests_null && {
            let mut has_else = false;
            let mut binds_whole = false;
            for pattern in branches.iter().flat_map(|branch| &branch.patterns) {
                match pattern {
                    WhenPattern::Else => has_else = true,
                    WhenPattern::Pattern(prism_ast::Pattern {
                        kind: PatternKind::Binding { .. },
                        ..
                    }) => binds_whole = true,
                    WhenPattern::Pattern(_) => {}
                }
            }
            has_else && !binds_whole
        };
        let mut subject = target.map(|t| {
            let mut id = if tests_null || covers_null {
                self.infer_declared_read(t)
            } else {
                self.infer_read(t)
            };
            while let Type::Reference { mutable, .. } = self.builder.type_of(id) {
                layers.push(*mutable);
                id = self.deref(id);
            }
            let ty = self.ty(id);
            // Matching on variants needs the enum's definition, which needs its module.
            if self.reject_unimported_members(&ty, t.span) {
                self.wrap_error(id)
            } else {
                id
            }
        });
        let mode = Self::subject_mode(&layers);
        let subject_ty = subject.map(|id| self.ty(id));
        // A pattern that does not check covers nothing reliably: its `when` is not reported as
        // non-exhaustive on top of its own error.
        let errors_before = self.errors.len();
        let mut pattern_errors = false;
        let mut unified_ty: Option<Type> = None;
        let mut tree_branches = Vec::new();
        // A `when` is checked as the chain of `if`s it means (D9 of `smart-casts`): each
        // branch in a scope under what its patterns give when they match, and what follows it
        // in a scope under what they give when they do not. The scopes are joined, from the
        // last branch back, once every branch is checked.
        let mut ended = Vec::new();
        // Whether an unguarded branch whose only pattern is `null` came before: a binding at
        // the top of a later branch then binds the payload.
        let mut after_null = false;

        // What the subject's value says when it is not `null`, observed here, where it is
        // read: the branches test that value, whatever their guards and patterns assign.
        let subject_facts = subject.map(|id| match self.builder.type_of(id) {
            Type::Nullable(_) => self.non_null_facts(id),
            _ => FactList::default(),
        });

        for branch in branches {
            let mut patterns = Vec::new();
            // The bindings of the branch's first pattern, which its alternatives must repeat.
            let mut first: Option<Vec<patterns::PatternBinding>> = None;
            // A pattern after the first is evaluated only when those before it did not match:
            // it is checked in a scope of its own, under what they give when they do not. What
            // it learns holds nowhere else, and what it assigns may have been assigned.
            let mut operands = 0;
            for pattern in &branch.patterns {
                let pattern = match pattern {
                    WhenPattern::Else => {
                        patterns.push(Pattern::Else);
                        continue;
                    }
                    WhenPattern::Pattern(pattern) => pattern,
                };
                if let Some(previous) = patterns.last() {
                    self.builder.flow.open();
                    operands += 1;
                    if let Pattern::Condition(previous) = previous {
                        let unmatched = self.builder.flow.condition_when_false(*previous);
                        self.builder.flow.assume(&unmatched);
                    }
                }
                let Some(s_ty) = &subject_ty else {
                    patterns.push(self.condition_pattern(pattern));
                    continue;
                };
                let mut bindings = patterns::PatternBindings {
                    bound: Vec::new(),
                    first: first.clone(),
                };
                let checked = match (s_ty, &pattern.kind) {
                    // Kotlin's `is T`, `!is T`, `in e` and `!in e`, conditions on the subject
                    // (D12 of `data-enum-sealed`).
                    (_, PatternKind::IsType { .. } | PatternKind::In { .. }) => {
                        let subject = target.expect("a when with a subject type has a subject");
                        self.subject_condition(subject, pattern)
                    }
                    // After a `null` branch, the subject a binding takes is not `null`: it
                    // binds the payload (D9 of `smart-casts`).
                    (Type::Nullable(payload), PatternKind::Binding { .. }) if after_null => {
                        let inner = self.check_pattern(pattern, payload, mode, &mut bindings);
                        Pattern::NonNull(Box::new(inner))
                    }
                    _ => self.check_pattern(pattern, s_ty, mode, &mut bindings),
                };
                patterns.push(checked);
                match &first {
                    None => first = Some(bindings.bound),
                    Some(first) => {
                        self.check_alternative_bindings(first, &bindings.bound, pattern.span)
                    }
                }
            }
            for _ in 0..operands {
                let operand = self.builder.flow.close();
                self.builder.flow.absorb(operand);
            }
            let bindings = first.unwrap_or_default();
            pattern_errors |= self.errors.len() > errors_before;

            let (matched, unmatched) =
                self.branch_facts(subject_facts.as_ref(), &patterns, branch.guard.is_some());
            after_null |= branch.guard.is_none()
                && matches!(patterns.as_slice(), [only] if self.is_null_pattern(only));

            // A guard runs when the patterns match, as the right operand of `&&` does: it is
            // checked under what they give, in a scope of its own that ends before the
            // branch's opens. What it assigns may have been assigned whether or not the
            // branch then runs, so the branches that follow see it.
            let guard = branch.guard.as_ref().map(|guard| {
                let (guard, _) = self.in_operand(&matched, |c| {
                    c.env.enter_scope();
                    for binding in &bindings {
                        c.define_local(binding.symbol(true));
                    }
                    let guarded = bindings.iter().map(|b| (b.local, b.mode)).collect();
                    let saved = std::mem::replace(&mut c.guard_bindings, guarded);
                    let guard = c.check_operand(guard, &Type::Bool);
                    c.guard_bindings = saved;
                    c.env.exit_scope();
                    guard
                });
                guard
            });
            // The branches that follow read the subject again, where it is: a smart cast in
            // it must have outlived this branch's patterns and guard (D25 of `smart-casts`).
            if let Some(subject) = subject {
                self.recheck_place(subject);
            }
            self.builder.flow.open();
            self.builder.flow.assume(&matched);
            if let Some(guard) = guard {
                // What the guard gives when true holds in the body.
                let implications = self.builder.flow.take_condition(guard);
                self.builder.flow.assume(&implications.when_true);
            }

            self.env.enter_scope();
            for binding in &bindings {
                self.define_local(binding.symbol(false));
            }
            let body = match use_ {
                WhenUse::Check(expected) => self.with_consuming(branch_consuming, |c| {
                    c.check_expr_at(&branch.body, expected, branch_origin)
                }),
                WhenUse::CheckInForm { written, erased } => self
                    .with_consuming(branch_consuming, |c| {
                        c.check_expr_in_form(&branch.body, written, erased, branch_origin)
                    }),
                WhenUse::Statement | WhenUse::Infer => {
                    let body =
                        self.with_consuming(branch_consuming, |c| c.infer_expr(&branch.body));
                    let branch_ty = self.ty(body);
                    if value_position && branch_ty != Type::Nothing {
                        if let Some(current) = &unified_ty {
                            if let Some(joined) = current.join_in(&branch_ty, &self.types) {
                                unified_ty = Some(joined);
                            } else {
                                self.errors.push(TypeError::TypeMismatch {
                                    expected: current.clone(),
                                    found: branch_ty.clone(),
                                    span: branch.span,
                                    help: None,
                                });
                            }
                        } else {
                            unified_ty = Some(branch_ty);
                        }
                    }
                    body
                }
            };
            self.env.exit_scope();
            ended.push(self.builder.flow.close());
            self.builder.flow.open();
            self.builder.flow.assume(&unmatched);
            tree_branches.push(prism_typed_tree::WhenBranch {
                patterns,
                guard,
                body,
                span: branch.span,
            });
        }

        // A pattern that moves a part takes the whole subject apart (D6 of `payload-patterns`).
        let takes_apart = tree_branches
            .iter()
            .any(|branch| branch.patterns.iter().any(Pattern::moves));
        if let (true, Some(target), Some(id)) = (takes_apart, target, subject) {
            let hooked = tree_branches.iter().find_map(|branch| {
                branch
                    .patterns
                    .iter()
                    .find_map(|pattern| self.hooked_type_taken_apart(pattern))
            });
            match hooked {
                Some(type_name) => self.errors.push(TypeError::TakeApartWithDropHook {
                    type_name,
                    help: format!("match on a borrow of it instead: 'when (&{})'", target),
                    span: target.span,
                }),
                None => self.check_take_apart_source(target, "match on"),
            }
            subject = Some(self.as_place(id));
        }

        self.origin = branch_origin;
        let missing = match subject_ty {
            Some(Type::Error) => None,
            _ => self.missing_value(subject_ty.as_ref(), &tree_branches),
        };
        let covered = missing.is_none();
        // When the branches cover every value, no path leaves the `when` without running one.
        if covered {
            self.builder.flow.mark_exit();
        }
        while let Some(branch) = ended.pop() {
            let rest = self.builder.flow.close();
            self.builder.flow.join(branch, rest);
        }
        let build = |checker: &mut Self, branches, ty| {
            let kind = ExpressionKind::When {
                subject,
                branches,
                exhaustive: covered,
            };
            checker.add(kind, ty, span)
        };
        // A statement over an enum class or a sealed type must be exhaustive too, as in Kotlin
        // since 1.7 (D12 of `data-enum-sealed`); over any other subject it needs no coverage.
        let statement_kind = subject_ty.as_ref().and_then(|ty| {
            let mut ty = ty;
            while let Type::Reference { inner, .. } | Type::Nullable(inner) = ty {
                ty = inner;
            }
            match ty {
                Type::EnumClass(_) => Some("an enum class"),
                Type::Class { id, .. } | Type::Interface { id, .. }
                    if self.classes.get(id).is_some_and(|info| info.is_sealed) =>
                {
                    Some("a sealed type")
                }
                _ => None,
            }
        });
        if let (false, Some(kind), false, false) =
            (value_position, statement_kind, covered, pattern_errors)
        {
            if let Some(missing) = &missing {
                self.errors.push(TypeError::NonExhaustiveWhen {
                    message: format!(
                        "'when' over {} must be exhaustive: '{}' is not covered",
                        kind, missing
                    ),

                    witness: Some(missing.clone()),
                    span,
                });
            }
        }
        if !value_position {
            for branch in &mut tree_branches {
                branch.body = self.discard_branch(branch.body);
            }
            return build(self, tree_branches, Type::Unit);
        }

        // Exhaustiveness check: a `when` in value position needs an `else` or every variant. A
        // subject whose type is already an error has nothing more to report.
        let is_exhaustive = covered || subject_ty == Some(Type::Error) || pattern_errors;

        if !is_exhaustive {
            let message = match (&missing, target) {
                (Some(missing), Some(_)) => format!(
                    "'when' expression in value position is not exhaustive: '{}' is not covered",
                    missing
                ),
                _ => "'when' expression without a subject in value position must have an 'else' branch"
                    .to_string(),
            };
            self.errors.push(TypeError::NonExhaustiveWhen {
                message,
                witness: missing.filter(|_| target.is_some()),
                span,
            });
        }
        match use_ {
            WhenUse::Check(expected) => build(self, tree_branches, expected.clone()),
            WhenUse::CheckInForm { erased, .. } => build(self, tree_branches, erased.clone()),
            _ => {
                let ty = unified_ty.unwrap_or(Type::Unit);
                // Each branch is coerced to the join (D6 of `typed-tree`).
                for branch in &mut tree_branches {
                    branch.body = self.coerce_to(branch.body, &ty);
                }
                build(self, tree_branches, ty)
            }
        }
    }

    /// Typechecks a `try { ... } catch (e: T) { ... }* [finally { ... }]` expression
    /// (`exceptions-surface`, D3, D8).
    ///
    /// - Each `catch` parameter type must be a concrete non-null subtype of
    ///   `/prism/core/exceptions::Throwable` (`E4050`, rejecting nullable types, type parameters,
    ///   and erased non-star generic type arguments).
    /// - The `try` block (and `catch` blocks when `finally` is present, because `try` + `catch`
    ///   are outlined together for `finally`) are checked outside composable context so any
    ///   `@Composable` call or getter reports `E4008` with `try`-specific help (D8).
    /// - Flow facts: facts learned inside `try` do not hold in `catch` or `finally`, while
    ///   writes in `try` (even before a `throw`/`return`) invalidate pre-`try` facts in `catch`
    ///   and `finally`; post-`try` facts hold where every non-exiting branch agrees, followed by
    ///   `finally`'s own writes and learned facts.
    pub(super) fn infer_try_expr(
        &mut self,
        body: &Block,
        catches: &[prism_ast::CatchClause],
        finally: Option<&Block>,
        use_: TryUse<'_>,
        span: Span,
    ) -> ExpressionId {
        let finally_exits = finally.is_some_and(Self::block_always_exits);
        let branch_use = if finally_exits {
            TryUse::Statement
        } else {
            use_
        };
        let value_position = !matches!(branch_use, TryUse::Statement);
        let branch_consuming = value_position && self.parent_consuming;
        let branch_origin = self.origin;

        let check_branch = |checker: &mut Self, block: &Block| -> ExpressionId {
            match branch_use {
                TryUse::Statement => checker.with_origin(Origin::Value, |c| {
                    c.with_consuming(false, |c| c.check_block(block, Some(&Type::Unit)))
                }),
                TryUse::Check(expected) => {
                    let mut id = checker.with_origin(branch_origin, |c| {
                        c.with_consuming(branch_consuming, |c| c.check_block(block, Some(expected)))
                    });
                    let found = checker.ty(id);
                    if found != Type::Error && !found.is_assignable_in(expected, &checker.types) {
                        checker.with_origin(branch_origin, |c| {
                            c.report_mismatch(expected, found, block.span);
                        });
                        id = checker.wrap_error(id);
                    } else if found != Type::Error && found != *expected {
                        id = checker.coerce_to(id, expected);
                    }
                    id
                }
                TryUse::CheckInForm { written, erased } => {
                    let mut id = checker.with_origin(branch_origin, |c| {
                        c.with_consuming(branch_consuming, |c| {
                            c.check_block_in_form(block, written, erased, branch_origin)
                        })
                    });
                    let found = checker.ty(id);
                    if found != Type::Error && found != *erased {
                        if found.is_assignable_in(erased, &checker.types) {
                            id = checker.coerce_to(id, erased);
                        } else {
                            checker.with_origin(branch_origin, |c| {
                                c.report_mismatch(written, found, block.span);
                            });
                            id = checker.wrap_error(id);
                        }
                    }
                    id
                }
                TryUse::Infer => checker.with_origin(Origin::Value, |c| {
                    c.with_consuming(branch_consuming, |c| c.check_block(block, None))
                }),
            }
        };

        if finally.is_some() {
            self.builder.flow.push_write_log();
            self.builder.flow.open();
        }
        self.builder.flow.push_write_log();
        self.builder.flow.open();
        self.push_try_context(crate::error::TryComposeContext::TryBlock);
        let mut body_id = check_branch(self, body);
        self.pop_try_context();
        let try_writes = self.builder.flow.pop_write_log();
        let mut ended = vec![self.builder.flow.close()];
        self.builder.flow.open();

        let mut unified_ty: Option<Type> = None;
        if matches!(branch_use, TryUse::Infer) {
            let body_ty = self.ty(body_id);
            if body_ty != Type::Nothing {
                unified_ty = Some(body_ty);
            }
        }

        let mut tree_catches = Vec::with_capacity(catches.len());
        for clause in catches {
            self.check_annotation_names(&clause.ty);
            let resolved = self.lower_type(&clause.ty);
            let (catch_ty, catch_class) = match &resolved {
                Type::Error => (
                    Type::Error,
                    NominalId {
                        module: String::new(),
                        name: String::new(),
                    },
                ),
                Type::Class { id, arguments } if self.types.is_throwable_class(id) => {
                    if arguments.iter().any(|arg| !arg.is_star()) {
                        let stars = vec!["*"; arguments.len()].join(", ");
                        self.errors.push(TypeError::NotAThrowable {
                            found: resolved.clone(),
                            nullable_throwable: false,
                            is_catch: true,
                            erased: true,
                            help: Some(format!(
                                "catch '{}<{}>' instead, or catch a non-generic exception class",
                                id.name, stars
                            )),
                            span: clause.ty.span,
                        });
                        (
                            Type::Error,
                            NominalId {
                                module: String::new(),
                                name: String::new(),
                            },
                        )
                    } else {
                        (resolved.clone(), id.clone())
                    }
                }
                Type::Parameter(_) => {
                    self.errors.push(TypeError::NotAThrowable {
                        found: resolved.clone(),
                        nullable_throwable: false,
                        is_catch: true,
                        erased: true,
                        help: Some(
                            "catch a concrete subtype of 'Throwable' (from '/prism/core/exceptions') instead of a type parameter"
                                .to_string(),
                        ),
                        span: clause.ty.span,
                    });
                    (
                        Type::Error,
                        NominalId {
                            module: String::new(),
                            name: String::new(),
                        },
                    )
                }
                Type::Nullable(inner) if self.types.is_throwable_type(inner) => {
                    self.errors.push(TypeError::NotAThrowable {
                        found: resolved.clone(),
                        nullable_throwable: true,
                        is_catch: true,
                        erased: false,
                        help: Some(format!("remove '?' and catch '{}' instead", inner)),
                        span: clause.ty.span,
                    });
                    (
                        Type::Error,
                        NominalId {
                            module: String::new(),
                            name: String::new(),
                        },
                    )
                }
                _ => {
                    self.errors.push(TypeError::NotAThrowable {
                        found: resolved.clone(),
                        nullable_throwable: false,
                        is_catch: true,
                        erased: false,
                        help: Some(
                            "catch parameters must be 'Throwable' (from '/prism/core/exceptions') or a concrete subclass of it"
                                .to_string(),
                        ),
                        span: clause.ty.span,
                    });
                    (
                        Type::Error,
                        NominalId {
                            module: String::new(),
                            name: String::new(),
                        },
                    )
                }
            };

            self.builder.flow.open();
            self.builder.flow.replay_writes(&try_writes);
            self.env.enter_scope();
            let sym = self.bind_local(
                &clause.name,
                catch_ty.clone(),
                Mutability::Val,
                LocalKind::Let,
                clause.name_span,
            );
            let catch_local = Self::local_of(&sym).expect("a bound local");
            if clause.name != "_" {
                self.define_local(sym);
            }
            if finally.is_some() {
                self.push_try_context(crate::error::TryComposeContext::CatchUnderFinally);
            }
            let expr_start = self.builder.body().expressions.len();
            let mut catch_body = check_branch(self, &clause.body);
            if finally.is_some() {
                self.pop_try_context();
            }
            let binding_used = clause.name != "_"
                && (expr_start..self.builder.body().expressions.len()).any(|i| {
                    matches!(
                        self.builder.body().expressions[ExpressionId(i as u32)].kind,
                        ExpressionKind::Local(l) if l == catch_local
                    )
                });
            if matches!(branch_use, TryUse::Infer) {
                let branch_ty = self.ty(catch_body);
                if branch_ty != Type::Nothing {
                    if let Some(current) = &unified_ty {
                        if let Some(joined) = current.join_in(&branch_ty, &self.types) {
                            unified_ty = Some(joined);
                        } else {
                            self.errors.push(TypeError::TypeMismatch {
                                expected: current.clone(),
                                found: branch_ty,
                                span: clause.body.span,
                                help: None,
                            });
                            catch_body = self.wrap_error(catch_body);
                        }
                    } else {
                        unified_ty = Some(branch_ty);
                    }
                }
            }
            self.env.exit_scope();
            ended.push(self.builder.flow.close());
            self.builder.flow.open();
            tree_catches.push(prism_typed_tree::CatchClause {
                local: catch_local,
                ty: catch_ty,
                class: catch_class,
                binding_used,
                body: catch_body,
                span: clause.span,
            });
        }

        self.builder.flow.mark_exit();
        while let Some(branch) = ended.pop() {
            let rest = self.builder.flow.close();
            self.builder.flow.join(branch, rest);
        }

        let finally_id = if let Some(finally_block) = finally {
            let tc_branch = self.builder.flow.close();
            let all_writes = self.builder.flow.pop_write_log();
            self.builder.flow.open();
            self.builder.flow.replay_writes(&all_writes);
            self.builder.flow.open();
            let id = self.with_origin(Origin::Value, |c| {
                c.with_consuming(false, |c| c.check_block(finally_block, Some(&Type::Unit)))
            });
            let fin_branch = self.builder.flow.close();
            let env_branch = self.builder.flow.close();
            self.builder
                .flow
                .finish_finally(tc_branch, env_branch, fin_branch);
            Some(id)
        } else {
            None
        };

        if finally_exits {
            let node_ty = if matches!(use_, TryUse::Statement) {
                Type::Unit
            } else {
                Type::Nothing
            };
            let try_id = self.add(
                ExpressionKind::Try {
                    body: body_id,
                    catches: tree_catches,
                    finally: finally_id,
                },
                node_ty,
                span,
            );
            return match use_ {
                TryUse::Check(expected) if expected != &Type::Nothing => {
                    self.coerce_to(try_id, expected)
                }
                TryUse::CheckInForm { erased, .. } if erased != &Type::Nothing => {
                    self.coerce_to(try_id, erased)
                }
                _ => try_id,
            };
        }

        let result_ty = match use_ {
            TryUse::Statement => Type::Unit,
            TryUse::Check(expected) => expected.clone(),
            TryUse::CheckInForm { erased, .. } => erased.clone(),
            TryUse::Infer => {
                let ty = unified_ty.unwrap_or(Type::Nothing);
                if ty != Type::Error && ty != Type::Nothing {
                    if self.ty(body_id) != Type::Error {
                        body_id = self.coerce_to(body_id, &ty);
                    }
                    for clause in &mut tree_catches {
                        if self.ty(clause.body) != Type::Error {
                            clause.body = self.coerce_to(clause.body, &ty);
                        }
                    }
                }
                ty
            }
        };

        self.add(
            ExpressionKind::Try {
                body: body_id,
                catches: tree_catches,
                finally: finally_id,
            },
            result_ty,
            span,
        )
    }

    /// Whether `block` unconditionally exits its enclosing scope via `return`, `throw`,
    /// `break`, or `continue` (excluding `break`/`continue` inside an inner loop or exits
    /// inside a closure). Used so `fun f(): Int { try { println("hi") } finally { return 2 } }`
    /// recognizes that `try` never completes normally.
    fn block_always_exits(block: &Block) -> bool {
        block.statements.iter().any(Self::stmt_always_exits)
            || block.tail.as_deref().is_some_and(Self::expr_always_exits)
    }

    fn stmt_always_exits(stmt: &Statement) -> bool {
        match &stmt.kind {
            StatementKind::Expression(expr) => Self::expr_always_exits(expr),
            StatementKind::Local { initializer, .. }
            | StatementKind::Destructure { initializer, .. } => {
                Self::expr_always_exits(initializer)
            }
            StatementKind::Assign { target, value }
            | StatementKind::CompoundAssign { target, value, .. } => {
                Self::expr_always_exits(target) || Self::expr_always_exits(value)
            }
            StatementKind::While { condition, .. } => Self::expr_always_exits(condition),
            StatementKind::DoWhile { .. } => false,
            StatementKind::For { iterable, .. } => Self::expr_always_exits(iterable),
        }
    }

    fn expr_always_exits(expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Return(_, _) | ExprKind::Throw(_) | ExprKind::Break | ExprKind::Continue => {
                true
            }
            ExprKind::Block(block) => Self::block_always_exits(block),
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                Self::expr_always_exits(cond)
                    || (Self::expr_always_exits(then_branch)
                        && else_branch.as_deref().is_some_and(Self::expr_always_exits))
            }
            ExprKind::When {
                target, branches, ..
            } => {
                target.as_deref().is_some_and(Self::expr_always_exits)
                    || (branches.iter().any(|b| {
                        b.guard.is_none()
                            && b.patterns.iter().any(|p| matches!(p, WhenPattern::Else))
                    }) && branches.iter().all(|b| Self::expr_always_exits(&b.body)))
            }
            ExprKind::Try {
                body,
                catches,
                finally,
            } => {
                finally.as_deref().is_some_and(Self::block_always_exits)
                    || (Self::block_always_exits(body)
                        && catches.iter().all(|c| Self::block_always_exits(&c.body)))
            }
            _ => false,
        }
    }

    /// Whether a branch of `branches` tests the subject with Kotlin's `is`, `!is`, `in` or
    /// `!in` (D12 of `data-enum-sealed`).
    fn uses_subject_conditions(branches: &[WhenBranch]) -> bool {
        branches.iter().any(|branch| {
            branch.patterns.iter().any(|pattern| {
                matches!(
                    pattern,
                    WhenPattern::Pattern(prism_ast::Pattern {
                        kind: PatternKind::IsType { .. } | PatternKind::In { .. },
                        ..
                    })
                )
            })
        })
    }

    /// Whether `subject` may be read again by each condition of its `when` with the same
    /// result: a name, `this`, or a property path of them, which a condition does not write.
    fn is_re_readable(subject: &Expr) -> bool {
        match &subject.kind {
            ExprKind::Ident(_) | ExprKind::This => true,
            ExprKind::MemberAccess {
                target,
                is_safe_nav: false,
                ..
            } => Self::is_re_readable(target),
            _ => false,
        }
    }

    /// The condition `subject is T`, `subject !is T`, `subject in e` or `subject !in e` that
    /// the branch pattern `pattern` writes, checked as written: a type test that gives the
    /// subject's path its facts, or a `contains` call (D12 of `data-enum-sealed`).
    fn subject_condition(&mut self, subject: &Expr, pattern: &prism_ast::Pattern) -> Pattern {
        let condition = match &pattern.kind {
            PatternKind::IsType { ty, negated } => ExprKind::TypeTest {
                expr: Box::new(subject.clone()),
                ty: ty.clone(),
                negated: *negated,
            },
            PatternKind::In {
                collection,
                negated,
            } => ExprKind::Binary {
                op: if *negated {
                    prism_ast::BinaryOp::NotIn
                } else {
                    prism_ast::BinaryOp::In
                },
                left: Box::new(subject.clone()),
                right: Box::new(collection.clone()),
            },
            _ => unreachable!("only conditions are checked here"),
        };
        let condition = Expr::new(condition, pattern.span);
        Pattern::Condition(self.check_operand(&condition, &Type::Bool))
    }

    /// A branch pattern of a `when` without a subject: a condition. A range is not one: its
    /// ends are checked as a range's, and the range rejected.
    fn condition_pattern(&mut self, pattern: &prism_ast::Pattern) -> Pattern {
        match &pattern.kind {
            PatternKind::InRange { start, end, .. } => {
                let start = self.check_operand(start, &Type::Int);
                let end = self.check_operand(end, &Type::Int);
                let span = self.builder.span_of(start).merge(self.builder.span_of(end));
                self.report_mismatch(
                    &Type::Bool,
                    Type::plain_struct(NominalId::builtin_range()),
                    span,
                );
                Pattern::Condition(self.error_node(vec![start, end], span))
            }
            PatternKind::Value(condition) => {
                Pattern::Condition(self.check_operand(condition, &Type::Bool))
            }
            // The parser accepts only conditions and ranges without a subject.
            _ => Pattern::Condition(self.error_node(Vec::new(), pattern.span)),
        }
    }

    /// Whether the branches cover every value of the subject (D11 of `payload-patterns`): with
    /// a subject, by the usefulness check, which also names a value no branch covers; without
    /// one, only `else` covers everything, since conditions cover nothing.
    fn missing_value(
        &self,
        subject_ty: Option<&Type>,
        tree_branches: &[prism_typed_tree::WhenBranch],
    ) -> Option<String> {
        let Some(subject_ty) = subject_ty else {
            let has_else = tree_branches
                .iter()
                .any(|b| b.patterns.iter().any(|p| matches!(p, Pattern::Else)));
            return (!has_else).then(|| "_".to_string());
        };
        let rows: Vec<exhaustiveness::Row> = tree_branches
            .iter()
            .map(|branch| exhaustiveness::Row {
                patterns: branch.patterns.iter().collect(),
                guarded: branch.guard.is_some(),
            })
            .collect();
        let literal = |mut id: ExpressionId| loop {
            match self.builder.kind(id) {
                ExpressionKind::Coerce { value, .. } => id = *value,
                ExpressionKind::Literal(literal) => return Some(literal.clone()),
                _ => return None,
            }
        };
        // Kotlin's `is T` on the subject (D12 of `data-enum-sealed`).
        let type_test = |id: ExpressionId| match self.builder.kind(id) {
            ExpressionKind::TypeTest {
                target,
                negated: false,
                ..
            } => Some(target.clone()),
            _ => None,
        };
        // A value that reads an object's instance.
        let object = |mut id: ExpressionId| loop {
            match self.builder.kind(id) {
                ExpressionKind::Coerce { value, .. } => id = *value,
                ExpressionKind::Copy { place }
                | ExpressionKind::Move { place }
                | ExpressionKind::Share { place } => id = *place,
                ExpressionKind::TopLevelValue(_) => {
                    return match self.builder.type_of(id) {
                        Type::Class { id, .. } if self.is_object(id) => Some(id.clone()),
                        _ => None,
                    }
                }
                _ => return None,
            }
        };
        let sealed = |id: &NominalId| self.sealed_subtypes(id);
        let facts = exhaustiveness::Facts::new(&literal, &type_test, &object, &sealed);

        exhaustiveness::missing_value(&self.types, subject_ty, &rows, &facts)
    }

    /// The direct subtypes of the sealed type `id` this file may name, and how many others it
    /// has (D11 of `data-enum-sealed`); `None` when `id` is not sealed.
    pub(super) fn sealed_subtypes(&self, id: &NominalId) -> Option<exhaustiveness::Sealed> {
        let info = self.classes.get(id).filter(|info| info.is_sealed)?;
        let subtypes = info
            .sealed_subtypes
            .iter()
            .map(|subtype| {
                let sub = self.classes.get(subtype);
                exhaustiveness::SealedSubtype {
                    id: subtype.clone(),
                    ty: if sub.is_some_and(|sub| sub.is_interface()) {
                        Type::Interface {
                            id: subtype.clone(),
                            arguments: Vec::new(),
                        }
                    } else {
                        Type::plain_class(subtype.clone())
                    },
                    is_object: sub.is_some_and(|sub| sub.object.is_some()),
                }
            })
            .collect();
        Some(exhaustiveness::Sealed {
            subtypes,
            hidden: info.hidden_sealed_subtypes,
        })
    }

    /// The branch `id` of an `if` without `else` or of a `when` statement, whose value is
    /// discarded: a block among them holds its last expression as a statement, with no tail, as
    /// a block checked against `Unit` does (D9 of `typed-tree`). Only the node changes; the
    /// branch was checked as before.
    pub(super) fn discard_branch(&mut self, id: ExpressionId) -> ExpressionId {
        if let ExpressionKind::Block {
            statements,
            tail: Some(tail),
            close_brace,
        } = self.builder.kind(id).clone()
        {
            let span = self.builder.span_of(tail);
            let statement = self
                .builder
                .add_statement(TreeStatementKind::Expression { value: tail }, span);
            let mut statements = statements;
            statements.push(statement);
            let expression = self.builder.expression_mut(id);
            expression.kind = ExpressionKind::Block {
                statements,
                tail: None,
                close_brace,
            };
            expression.ty = Type::Unit;
        }
        id
    }

    /// A block that evaluates `discarded` as a statement, then has the value `value`.
    pub(super) fn discard_then(
        &mut self,
        discarded: ExpressionId,
        value: ExpressionId,
    ) -> ExpressionId {
        let span = self.builder.span_of(discarded);
        let statement = self
            .builder
            .add_statement(TreeStatementKind::Expression { value: discarded }, span);
        let (ty, value_span) = (self.ty(value), self.builder.span_of(value));
        let kind = ExpressionKind::Block {
            statements: vec![statement],
            tail: Some(value),
            close_brace: value_span,
        };
        self.add(kind, ty, value_span)
    }
}
