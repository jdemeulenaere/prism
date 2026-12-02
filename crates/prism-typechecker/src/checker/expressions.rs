//! Expressions: the two entry points of bidirectional checking, [`TypeChecker::check_expr`]
//! and [`TypeChecker::infer_expr`], and their dispatch on the kind of expression.
//!
//! The built-in binary and unary operators, indexing and places are here; calls, member
//! accesses, closures, templates, `when` and operator functions are in their own modules.

use super::closures::ClosureReturn;
use super::ownership::{is_move_leaf, nullable_view, peel_indirection, Site};
use super::statements::{TryUse, WhenUse};
use super::{Origin, TypeChecker, THIS};
use crate::error::{MissingImplicitParameter, TypeError};
use crate::flow::{FactList, Implications};
use crate::scope::{Mutability, SymbolKind};
use crate::types::{NominalId, Type, TypeRelations};
use prism_ast::expr::{BinaryOp, Expr, ExprKind, Literal, UnaryOp};
use prism_ast::Span;
use prism_typed_tree::{
    BinaryOperator, BuiltinFunction, ExpressionId, ExpressionKind, LocalKind, LogicalOperator,
    UnaryOperator,
};

impl TypeChecker {
    /// Runs `f` with the expectation origin set to `origin`, restoring it afterwards.
    pub(super) fn with_origin<T>(&mut self, origin: Origin, f: impl FnOnce(&mut Self) -> T) -> T {
        let prev = std::mem::replace(&mut self.origin, origin);
        let result = f(self);
        self.origin = prev;
        result
    }

    /// Checks `expr` against `expected` with the expectation origin `origin`.
    /// Checks the operand of a `return` in a block body without a return type, which returns
    /// `Unit`: a value of another type is `E4005` as in any `Unit` function, with help naming the
    /// type to declare, since no return type is written (D3 of `unit-return-inference`).
    fn check_return_from_unit_body(&mut self, expr: &Expr) -> ExpressionId {
        let first_new_error = self.errors.len();
        let value = self.check_expr_at(expr, &Type::Unit, Origin::Return);
        for error in &mut self.errors[first_new_error..] {
            if let TypeError::ReturnTypeMismatch {
                expected: Type::Unit,
                found,
                help: help @ None,
                ..
            } = error
            {
                // `null` alone has no type worth suggesting (`Nothing?`).
                let suggestion = match found {
                    Type::Nothing | Type::Error => String::new(),
                    Type::Nullable(inner) if **inner == Type::Nothing => String::new(),
                    found => format!(", as in ': {}'", found),
                };
                *help = Some(format!(
                    "a block body without a return type returns 'Unit'; declare the type it returns{}",
                    suggestion
                ));
            }
        }
        value
    }

    // Also ownership: a returned value and an argument are consumed.
    pub(super) fn check_expr_at(
        &mut self,
        expr: &Expr,
        expected: &Type,
        origin: Origin,
    ) -> ExpressionId {
        // A returned value and an argument are consumed.
        let consuming = origin != Origin::Value || self.consuming;
        self.with_origin(origin, |checker| {
            checker.consuming = consuming;
            checker.check_expr(expr, expected)
        })
    }

    /// Checks `expr` against its written type `written` while compiling it directly into the
    /// ABI calling form `erased` when possible (D13 of `shared-function-values`): a direct
    /// lambda compiles directly in `erased` form with zero adapter allocation, `null` takes the
    /// nullable erased type directly, and an `if`/`else` checks both branches in `erased` form;
    /// any other expression is checked against `written` and converted via
    /// [`TypeChecker::convert_to_form`].
    pub(super) fn check_expr_in_form(
        &mut self,
        expr: &Expr,
        written: &Type,
        erased: &Type,
        origin: Origin,
    ) -> ExpressionId {
        if written == erased || *written == Type::Error || *erased == Type::Error {
            return self.check_expr_at(expr, written, origin);
        }
        if super::generic_members::same_calling_form(written, erased) {
            let node = self.check_expr_at(expr, written, origin);
            return self.convert_to_form(node, erased, expr.span);
        }
        let consuming = origin != Origin::Value || self.consuming;
        if let ExprKind::Closure {
            params,
            arrow,
            body,
        } = &expr.kind
        {
            let (w_fn, w_null) = match written {
                Type::Nullable(inner) => (inner.as_ref(), true),
                other => (other, false),
            };
            let (e_fn, e_null) = match erased {
                Type::Nullable(inner) => (inner.as_ref(), true),
                other => (other, false),
            };
            if w_null == e_null {
                if let (
                    Type::Fn {
                        is_compose: w_compose,
                        receiver: w_receiver,
                        params: w_params,
                        ret: w_ret,
                    },
                    Type::Fn {
                        params: e_params,
                        ret: e_ret,
                        ..
                    },
                ) = (w_fn, e_fn)
                {
                    return self.with_origin(origin, |c| {
                        let prev = std::mem::replace(&mut c.parent_consuming, consuming);
                        c.consuming = false;
                        let result = c.counted(expr, |c| {
                            if expr.is_composable_lambda() && !*w_compose {
                                let (closure, _) = c.check_closure_with_form(
                                    params,
                                    arrow.is_some(),
                                    body,
                                    true,
                                    *w_receiver,
                                    w_params,
                                    ClosureReturn::Expected(w_ret),
                                    None,
                                    None,
                                    expr.span,
                                );
                                let found = c.ty(closure);
                                c.report_mismatch(written, found, expr.span);
                                return c.wrap_error(closure);
                            }
                            let (closure, _) = c.check_closure_with_form(
                                params,
                                arrow.is_some(),
                                body,
                                *w_compose,
                                *w_receiver,
                                w_params,
                                ClosureReturn::Expected(w_ret),
                                Some(e_params),
                                Some(e_ret),
                                expr.span,
                            );
                            if w_null {
                                c.coerce_to(closure, erased)
                            } else {
                                closure
                            }
                        });
                        c.parent_consuming = prev;
                        result
                    });
                }
            }
        }
        if matches!(expr.kind, ExprKind::Literal(Literal::Null))
            && matches!(written, Type::Nullable(_))
            && matches!(erased, Type::Nullable(_))
        {
            return self.check_expr_at(expr, erased, origin);
        }
        if let ExprKind::If {
            cond,
            then_branch,
            else_branch: Some(else_b),
        } = &expr.kind
        {
            return self.with_origin(origin, |c| {
                let prev = std::mem::replace(&mut c.parent_consuming, consuming);
                c.consuming = false;
                let result = c.counted(expr, |c| {
                    let condition = c.check_operand(cond, &Type::Bool);
                    let (then_id, else_id) = c.in_branches(
                        condition,
                        |c| {
                            c.with_consuming(consuming, |c| {
                                c.check_expr_in_form(then_branch, written, erased, origin)
                            })
                        },
                        |c| {
                            Some(c.with_consuming(consuming, |c| {
                                c.check_expr_in_form(else_b, written, erased, origin)
                            }))
                        },
                    );
                    c.add(
                        ExpressionKind::If {
                            condition,
                            then_branch: then_id,
                            else_branch: else_id,
                        },
                        erased.clone(),
                        expr.span,
                    )
                });
                c.parent_consuming = prev;
                result
            });
        }
        if let ExprKind::When {
            subject,
            target,
            branches,
        } = &expr.kind
        {
            return self.with_origin(origin, |c| {
                let prev = std::mem::replace(&mut c.parent_consuming, consuming);
                c.consuming = false;
                let result = c.counted(expr, |c| {
                    c.infer_when_expr(
                        subject.as_deref(),
                        target.as_deref(),
                        branches,
                        WhenUse::CheckInForm { written, erased },
                        expr.span,
                    )
                });
                c.parent_consuming = prev;
                result
            });
        }
        if let ExprKind::Try {
            body,
            catches,
            finally,
        } = &expr.kind
        {
            return self.with_origin(origin, |c| {
                let prev = std::mem::replace(&mut c.parent_consuming, consuming);
                c.consuming = false;
                let result = c.counted(expr, |c| {
                    c.infer_try_expr(
                        body,
                        catches,
                        finally.as_deref(),
                        TryUse::CheckInForm { written, erased },
                        expr.span,
                    )
                });
                c.parent_consuming = prev;
                result
            });
        }
        if let ExprKind::Block(block) = &expr.kind {
            if block.tail.is_some() {
                return self.with_origin(origin, |c| {
                    let prev = std::mem::replace(&mut c.parent_consuming, consuming);
                    c.consuming = consuming;
                    let result = c.counted(expr, |c| {
                        c.check_block_in_form(block, written, erased, origin)
                    });
                    c.parent_consuming = prev;
                    result
                });
            }
        }
        let node = self.check_expr_at(expr, written, origin);
        self.convert_to_form(node, erased, expr.span)
    }

    /// Whether `expr` is a place, which a borrow refers to where it lives: a variable (local,
    /// parameter or top-level `val`) or a `.` field access from any root. Anything else (a
    /// literal, call, safe navigation, branch, block, `?:` or a string's character `s[i]`, which
    /// is computed) is a temporary (D2 of `reference-access`, D5 of
    /// `runtime-strings-and-drops`).
    pub(super) fn is_place(&self, expr: &Expr) -> bool {
        if let Some(field) = self.implicit_this_field(expr) {
            return self.is_place(&field);
        }
        match &expr.kind {
            ExprKind::This => self.env.lookup(THIS).is_some(),
            ExprKind::Ident(name) => {
                matches!(
                    self.env.lookup(name).map(|sym| &sym.kind),
                    Some(SymbolKind::Variable {
                        delegated: None,
                        ..
                    })
                ) && !self.variant_owners.contains_key(name)
            }
            ExprKind::MemberAccess {
                target,
                is_safe_nav: false,
                member,
            } => match self.type_name_symbol(target) {
                None => true,
                // `E.entries` of an enum class reads a top-level value (D9 of
                // `data-enum-sealed`).
                Some(sym) => {
                    member == "entries"
                        && matches!(sym.kind, SymbolKind::Enum { is_class: true, .. })
                }
            },
            // An element of a list, from any root, as a field path is (D7 of `collections`); a
            // string's character is a value, which reading in place makes a temporary.
            ExprKind::Index { .. } => true,
            _ => false,
        }
    }

    /// Infers a value that is read where it is rather than consumed: an operand, a `when`
    /// subject or the target of a member access. A place or a field access, `?.` included, is
    /// read in place (a field's own target is read the same way); anything else is a temporary,
    /// so its branches, block tail and `?:` operands are consuming (the `ownership` spec,
    /// "Consuming Positions"), as for a borrowed argument that is not a place.
    pub(super) fn infer_read(&mut self, expr: &Expr) -> ExpressionId {
        let read_in_place = self.is_place(expr)
            || self.names_object_instance(expr)
            || self.implicit_this_field(expr).is_some()
            || matches!(&expr.kind, ExprKind::MemberAccess { target, .. }
                if self.type_name_symbol(target).is_none());
        self.with_consuming(!read_in_place, |c| c.infer_expr(expr))
    }

    /// The node of `expr` when it is a name, `this` or a member access, read at its declared
    /// type: the place before any fact narrows it (D3 of `smart-casts`).
    fn infer_unnarrowed(&mut self, expr: &Expr) -> Option<ExpressionId> {
        Some(match &expr.kind {
            ExprKind::Ident(name) => {
                self.ensure_inferred(name, expr.span);
                self.infer_ident(name, expr.span)
            }
            ExprKind::This => match self.env.lookup(THIS).cloned() {
                Some(sym) => self.symbol_node(&sym, THIS, expr.span),
                None => {
                    self.errors
                        .push(TypeError::ThisOutsideExtension { span: expr.span });
                    self.error_node(Vec::new(), expr.span)
                }
            },
            ExprKind::MemberAccess {
                target,
                member,
                is_safe_nav,
            } => {
                let reported = self.errors.len();
                let id = self.infer_member_access(target, member, *is_safe_nav, expr.span);
                // A member of a nullable says why no test narrowed it (D12 of `smart-casts`).
                if self.errors.len() > reported {
                    self.explain_nullable_member(id);
                    self.explain_narrowed_member(id, member);
                }
                id
            }
            _ => return None,
        })
    }

    /// Infers `expr` as [`Self::infer_read`] does, except that its own place is read at its
    /// declared type, whatever is known of it: the operand of a test against `null` (D15 of
    /// `smart-casts`) and a place lent to a parameter of type `&T?` (D16). The places under
    /// it are narrowed as in any read.
    pub(super) fn infer_declared_read(&mut self, expr: &Expr) -> ExpressionId {
        self.counted(expr, |c| c.infer_declared_read_uncounted(expr))
    }

    /// [`Self::infer_declared_read`], inside its count (`overloads::counted`).
    fn infer_declared_read_uncounted(&mut self, expr: &Expr) -> ExpressionId {
        if let Some(field) = self.implicit_this_field(expr) {
            return self.infer_declared_read(&field);
        }
        if !matches!(
            expr.kind,
            ExprKind::Ident(_) | ExprKind::This | ExprKind::MemberAccess { .. }
        ) {
            return self.infer_read(expr);
        }
        // A place is read in place.
        self.consuming = false;
        let saved = std::mem::replace(&mut self.parent_consuming, false);
        let id = self
            .infer_unnarrowed(expr)
            .expect("a name, 'this' or a member access");
        self.parent_consuming = saved;
        id
    }

    /// Infers an operator operand or a condition. Operators read through references (D1 of
    /// `typechecker-soundness`) and boxes (D4 of `heap-boxes`), so every `&`, `&mut` and
    /// `Heap<T>` layer is peeled: with `a: &Int` or `a: Heap<Int>`, `a + 1` is an `Int`. Each
    /// peeled layer is an explicit dereference, and the operand is read in place (D5 of
    /// `typed-tree`).
    pub(super) fn infer_operand(&mut self, expr: &Expr) -> ExpressionId {
        let id = self.with_origin(Origin::Value, |c| c.infer_read(expr));
        self.peel_indirection_nodes(id)
    }

    /// Infers the operand of a test against `null` as [`Self::infer_operand`] does, its own
    /// place read at its declared type (D15 of `smart-casts`).
    fn infer_declared_operand(&mut self, expr: &Expr) -> ExpressionId {
        let id = self.with_origin(Origin::Value, |c| c.infer_declared_read(expr));
        self.peel_indirection_nodes(id)
    }

    /// Infers an operand of `==` or `!=` as [`Self::infer_operand`] does. A nullable is compared
    /// as it is, so its place is read at its declared type and no fact is needed (D29 of
    /// `smart-casts`), unless what it holds is a pointer: the operator reads through a
    /// reference, a box or a share, which it reaches once the place is narrowed.
    fn infer_equality_operand(&mut self, expr: &Expr) -> ExpressionId {
        let id = self.with_origin(Origin::Value, |c| c.infer_declared_read(expr));
        let id = match self.builder.type_of(id) {
            Type::Nullable(payload)
                if matches!(
                    **payload,
                    Type::Reference { .. } | Type::Heap(_) | Type::Rc(_)
                ) =>
            {
                self.narrowed(id)
            }
            _ => id,
        };
        self.peel_indirection_nodes(id)
    }

    /// Checks an operator operand or a condition against `expected`, reading through references
    /// like [`Self::infer_operand`]. A mismatch is a plain `E4002`.
    pub(super) fn check_operand(&mut self, expr: &Expr, expected: &Type) -> ExpressionId {
        let id = self.infer_operand(expr);
        let ty = self.ty(id);
        if ty.is_assignable_in(expected, &self.types) {
            return self.coerce_to(id, expected);
        }
        if ty != Type::Error {
            self.with_origin(Origin::Value, |c| {
                c.report_mismatch(expected, ty, expr.span)
            });
        }
        self.wrap_error(id)
    }

    // Also ownership: takes the consuming mode set for this expression.
    /// Checks an expression against an expected type in bidirectional checking mode, returning
    /// its node.
    pub fn check_expr(&mut self, expr: &Expr, expected: &Type) -> ExpressionId {
        self.counted(expr, |c| c.check_expr_uncounted(expr, expected))
    }

    /// [`Self::check_expr`], inside its count (`overloads::counted`).
    fn check_expr_uncounted(&mut self, expr: &Expr, expected: &Type) -> ExpressionId {
        if let Some(field) = self.implicit_this_field(expr) {
            return self.check_expr(&field, expected);
        }
        let consuming = std::mem::replace(&mut self.consuming, false);
        let saved = std::mem::replace(&mut self.parent_consuming, consuming);
        let id = self.check_expr_kind(expr, expected);
        self.parent_consuming = saved;
        id
    }

    // Also ownership: branches take the consuming mode, and values fit through `fit`.
    fn check_expr_kind(&mut self, expr: &Expr, expected: &Type) -> ExpressionId {
        if expected == &Type::Error {
            // Nothing is checked against the error type; the node keeps no child.
            return self.error_node(Vec::new(), expr.span);
        }

        // Special handling for null literal
        if let ExprKind::Literal(Literal::Null) = &expr.kind {
            let null = self.add(
                ExpressionKind::Literal(Literal::Null),
                Type::Nullable(Box::new(Type::Nothing)),
                expr.span,
            );
            if let Type::Nullable(_) = expected {
                return self.coerce_to(null, expected);
            } else {
                self.report_mismatch(expected, Type::Nullable(Box::new(Type::Nothing)), expr.span);
                return self.wrap_error(null);
            }
        }

        // A name that several functions share is the one whose type is the expected function
        // type (D10 of `overloads`).
        if let (ExprKind::Ident(name), true) = (&expr.kind, expects_function(expected)) {
            if self.names_overloaded_value(name) {
                let function = self.overloaded_value_node(name, Some(expected), expr.span);
                return self.fit(expr, function, expected, Site::Value, false);
            }
        }

        // A lambda where a `fun interface` is expected is an object of it (D18 of
        // `interfaces-and-inheritance`); where another interface is, it is no value of it.
        if let ExprKind::Closure {
            params,
            arrow,
            body,
        } = &expr.kind
        {
            let interface = match expected {
                Type::Nullable(inner) => inner.as_ref(),
                other => other,
            };
            if let Type::Interface { id, .. } = interface {
                if self.is_fun_interface(id) {
                    let object = self.infer_sam_conversion(
                        &interface.clone(),
                        super::object_expressions::SamSource::Lambda {
                            params,
                            has_header: arrow.is_some(),
                            body,
                        },
                        expr.span,
                    );
                    return self.coerce_to(object, expected);
                }
                let help = format!(
                    "'{}' is not a 'fun interface', so a lambda does not convert to it: declare it 'fun interface', or pass an object of a class that implements it",
                    id.name
                );
                self.report_mismatch_with_help(
                    expected,
                    Type::Opaque("a lambda".to_string()),
                    expr.span,
                    Some(help),
                );
                return self.error_node(Vec::new(), expr.span);
            }
        }

        // Special handling for closures checked against expected function type, also inside a
        // nullable one (`val f: ((Int) -> Int)? = { it + 1 }`), where the closure is checked
        // against the function type and then made nullable.
        if let ExprKind::Closure {
            params,
            arrow,
            body,
        } = &expr.kind
        {
            let (function_type, nullable) = match expected {
                Type::Nullable(inner) => (inner.as_ref(), true),
                other => (other, false),
            };
            if let Type::Fn {
                is_compose,
                receiver: expected_receiver,
                params: exp_params,
                ret: exp_ret,
            } = function_type
            {
                // A lambda marked `@Composable` is composable whatever is expected of it, so
                // against a plain function type it is the mismatch a composable function
                // value is (D6 of `kotlin-spellings`). Its body is still checked, as the
                // composable lambda it is.
                if expr.is_composable_lambda() && !*is_compose {
                    let closure = self.check_closure(
                        params,
                        arrow.is_some(),
                        body,
                        true,
                        *expected_receiver,
                        exp_params,
                        ClosureReturn::Expected(exp_ret),
                        expr.span,
                    );
                    let found = self.ty(closure);
                    self.report_mismatch(expected, found, expr.span);
                    return self.wrap_error(closure);
                }
                let closure = self.check_closure(
                    params,
                    arrow.is_some(),
                    body,
                    *is_compose,
                    *expected_receiver,
                    exp_params,
                    ClosureReturn::Expected(exp_ret),
                    expr.span,
                );
                return if nullable {
                    self.coerce_to(closure, expected)
                } else {
                    closure
                };
            }
        }

        // Special handling for if/else in check mode: each branch produces the checked value.
        if let ExprKind::If {
            cond,
            then_branch,
            else_branch,
        } = &expr.kind
        {
            let condition = self.check_operand(cond, &Type::Bool);
            let consuming = self.parent_consuming;
            let (mut then_id, else_id) = self.in_branches(
                condition,
                |c| c.with_consuming(consuming, |c| c.check_expr(then_branch, expected)),
                |c| {
                    else_branch.as_ref().map(|else_b| {
                        c.with_consuming(consuming, |c| c.check_expr(else_b, expected))
                    })
                },
            );
            if else_branch.is_none() {
                then_id = self.discard_branch(then_id);
            }
            let kind = ExpressionKind::If {
                condition,
                then_branch: then_id,
                else_branch: else_id,
            };
            if else_id.is_some() || expected == &Type::Unit {
                // Each branch fits the expected type, or reported why not.
                let ty = if else_id.is_some() {
                    expected.clone()
                } else {
                    Type::Unit
                };
                return self.add(kind, ty, expr.span);
            }
            // Without `else`, the `if` is a `Unit`, which must fit the expected type. Its
            // branch is checked once, above (D1 of `typed-tree`).
            let if_id = self.add(kind, Type::Unit, expr.span);
            return self.fit(expr, if_id, expected, Site::Value, false);
        }

        // Special handling for when in check mode: each branch produces the checked value
        if let ExprKind::When {
            subject,
            target,
            branches,
        } = &expr.kind
        {
            return self.infer_when_expr(
                subject.as_deref(),
                target.as_deref(),
                branches,
                WhenUse::Check(expected),
                expr.span,
            );
        }

        // Special handling for try in check mode: try and each catch produce the checked value
        if let ExprKind::Try {
            body,
            catches,
            finally,
        } = &expr.kind
        {
            return self.infer_try_expr(
                body,
                catches,
                finally.as_deref(),
                TryUse::Check(expected),
                expr.span,
            );
        }

        // A payload-free variant of a generic enum takes its type arguments from the expected
        // type (D8 of `generics`).
        if let Some((id, member)) = self.generic_unit_variant(expr) {
            return self.check_generic_unit_variant(expr, &id, &member, expected);
        }

        // A call is inferred knowing its expected type, from which a generic callee infers
        // type arguments (D8 of `generics`), then fitted like any other value. So is `?:`,
        // whose fallback may be such a call.
        if let ExprKind::Call { .. }
        | ExprKind::Binary {
            op: BinaryOp::Elvis,
            ..
        } = &expr.kind
        {
            let consuming = self.parent_consuming;
            let inferred = self.with_origin(Origin::Value, |c| {
                c.with_consuming(consuming, |c| c.infer_expr_expecting(expr, Some(expected)))
            });
            return self.fit(expr, inferred, expected, Site::Value, false);
        }

        // An expression of integer literals alone is typed from the expected integer type
        // (rule 4 of D3 of `numeric-tower`), tested once here at its root.
        if let Some(integer) = super::numbers::expected_integer(Some(expected)) {
            if super::numbers::is_integer_literal_expression(expr) {
                let integer = integer.clone();
                let inferred = self.with_origin(Origin::Value, |c| {
                    c.infer_literal_expression(expr, &integer)
                });
                return self.fit(expr, inferred, expected, Site::Value, false);
            }
        }

        // Default: infer, then fit the value to the expected type (copying out of a borrow if
        // needed). Expectations nested inside the inferred expression have their own origin. A
        // leaf's move check waits for the fit, which decides whether anything moves.
        let consuming = self.parent_consuming;
        let deferred_move = consuming && is_move_leaf(expr);
        // A place knows what is expected of it: one whose declared type fits is not narrowed
        // (D29 of `smart-casts`).
        let expectation = matches!(
            expr.kind,
            ExprKind::Ident(_) | ExprKind::This | ExprKind::MemberAccess { .. }
        )
        .then_some(expected);
        let inferred = self.with_origin(Origin::Value, |c| {
            c.with_consuming(consuming && !deferred_move, |c| {
                c.infer_expr_expecting(expr, expectation)
            })
        });
        self.fit(expr, inferred, expected, Site::Value, deferred_move)
    }

    /// Infers the type of an expression in inference mode, returning its node. A consumed place
    /// is wrapped in a move or a copy (D5 of `typed-tree`).
    pub fn infer_expr(&mut self, expr: &Expr) -> ExpressionId {
        self.infer_expr_expecting(expr, None)
    }

    // Also ownership: a consumed place is checked as a move source and moved or copied.
    /// Infers `expr` as [`Self::infer_expr`] does. A call uses `expected`, the type it is checked
    /// against, to infer the type arguments of a generic callee (D8 of `generics`); any other
    /// expression ignores it.
    pub(super) fn infer_expr_expecting(
        &mut self,
        expr: &Expr,
        expected: Option<&Type>,
    ) -> ExpressionId {
        self.counted(expr, |c| c.infer_expr_expecting_uncounted(expr, expected))
    }

    /// [`Self::infer_expr_expecting`], inside its count (`overloads::counted`).
    fn infer_expr_expecting_uncounted(
        &mut self,
        expr: &Expr,
        expected: Option<&Type>,
    ) -> ExpressionId {
        if let Some(field) = self.implicit_this_field(expr) {
            return self.infer_expr(&field);
        }
        let consuming = std::mem::replace(&mut self.consuming, false);
        let saved = std::mem::replace(&mut self.parent_consuming, consuming);
        let id = self.infer_expr_kind(expr, expected);
        self.parent_consuming = saved;
        // What follows an expression that never produces a value cannot be reached (D8 of
        // `smart-casts`).
        if *self.builder.type_of(id) == Type::Nothing {
            self.builder.flow.mark_exit();
        }
        if consuming {
            let ty = self.ty(id);
            if !self.is_word_read(id) {
                self.check_move_source(expr, &ty);
            }
            return self.consume(id);
        }
        id
    }

    // Also ownership: blocks, branches and returned values take the consuming mode.
    fn infer_expr_kind(&mut self, expr: &Expr, expected: Option<&Type>) -> ExpressionId {
        match &expr.kind {
            // The parser reads `super` only before `.name`: a read or a write of a member the
            // class inherits, through `this` as its supertype (D5 of
            // `interfaces-and-inheritance`).
            ExprKind::Super { qualifier } => self.infer_super_value(qualifier.as_ref(), expr.span),
            // An anonymous final class, declared here and constructed (D18 of
            // `interfaces-and-inheritance`).
            ExprKind::Object(object) => self.infer_object_expression(object, None, expr.span),
            // An integer literal takes its type from its value and what is expected (D3 of
            // `numeric-tower`).
            ExprKind::Literal(Literal::Int(value)) => {
                self.infer_integer_literal(*value, expected, expr.span)
            }
            ExprKind::Literal(lit) => {
                let ty = match lit {
                    Literal::Int(_) => unreachable!("typed by its value above"),
                    Literal::Long(_) => Type::Long,
                    Literal::Float(_) => Type::Float,
                    Literal::Double(_) => Type::Double,
                    Literal::String(_) => Type::String,
                    Literal::Char(_) => Type::Char,
                    Literal::Bool(_) => Type::Bool,
                    Literal::Null => Type::Nullable(Box::new(Type::Nothing)),
                };
                self.add(ExpressionKind::Literal(lit.clone()), ty, expr.span)
            }

            // A place read where a fact holds is a smart cast of it (D3 of `smart-casts`),
            // unless the type it is declared with is the type expected of it: a fact narrows
            // a read only where the narrowed type is needed (D29).
            ExprKind::Ident(_) | ExprKind::This | ExprKind::MemberAccess { .. } => {
                let id = self
                    .infer_unnarrowed(expr)
                    .expect("a name, 'this' or a member access");
                match expected {
                    Some(expected @ Type::Nullable(_))
                        if self
                            .builder
                            .type_of(id)
                            .is_assignable_in(expected, &self.types) =>
                    {
                        id
                    }
                    _ => self.narrowed_read(id),
                }
            }

            ExprKind::Binary { op, left, right } => {
                self.infer_binary_op(*op, left, right, expr.span, expected)
            }

            // `-literal` is typed with its literal (rule 3 of D3 of `numeric-tower`).
            ExprKind::Unary {
                op: UnaryOp::Neg, ..
            } if super::numbers::negated_literal(expr).is_some() => {
                let Some((negations, magnitude, literal_span)) =
                    super::numbers::negated_literal(expr)
                else {
                    unreachable!("matched above")
                };
                self.infer_negated_literal(&negations, magnitude, literal_span, expected)
            }
            ExprKind::Unary { op, expr: inner } => self.infer_unary_op(*op, inner, expr.span),

            ExprKind::Block(block) => {
                let consuming = self.parent_consuming;
                self.with_consuming(consuming, |c| c.check_block(block, None))
            }

            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let condition = self.check_operand(cond, &Type::Bool);
                let consuming = self.parent_consuming;
                let (then_id, else_id) = self.in_branches(
                    condition,
                    |c| c.with_consuming(consuming, |c| c.infer_expr(then_branch)),
                    |c| {
                        else_branch
                            .as_ref()
                            .map(|else_b| c.with_consuming(consuming, |c| c.infer_expr(else_b)))
                    },
                );
                let Some(else_id) = else_id else {
                    let then_id = self.discard_branch(then_id);
                    let kind = ExpressionKind::If {
                        condition,
                        then_branch: then_id,
                        else_branch: None,
                    };
                    return self.add(kind, Type::Unit, expr.span);
                };
                let (then_ty, else_ty) = (self.ty(then_id), self.ty(else_id));
                let (then_id, else_id, ty) =
                    if let Some(joined) = then_ty.join_in(&else_ty, &self.types) {
                        // Each branch is coerced to the join (D6 of `typed-tree`).
                        let then_id = self.coerce_to(then_id, &joined);
                        let else_id = self.coerce_to(else_id, &joined);
                        (then_id, else_id, joined)
                    } else {
                        self.errors.push(TypeError::TypeMismatch {
                            expected: then_ty,
                            found: else_ty,
                            span: expr.span,
                            help: None,
                        });
                        (then_id, else_id, Type::Error)
                    };
                let kind = ExpressionKind::If {
                    condition,
                    then_branch: then_id,
                    else_branch: Some(else_id),
                };
                self.add(kind, ty, expr.span)
            }

            ExprKind::When {
                subject,
                target,
                branches,
            } => self.infer_when_expr(
                subject.as_deref(),
                target.as_deref(),
                branches,
                WhenUse::Infer,
                expr.span,
            ),

            ExprKind::Try {
                body,
                catches,
                finally,
            } => self.infer_try_expr(body, catches, finally.as_deref(), TryUse::Infer, expr.span),

            ExprKind::Call {
                callee,
                type_arguments,
                args,
            } => self.infer_call_expr(callee, type_arguments, args, expr.span, expected.cloned()),

            ExprKind::Index { target, indices } => self.infer_index(target, indices, expr.span).0,

            ExprKind::Return(label, opt_expr) => {
                if !self.in_function {
                    self.errors.push(TypeError::ReturnTypeMismatch {
                        expected: Type::Unit,
                        found: Type::Error,
                        span: expr.span,
                        help: None,
                    });
                    return self.error_node(Vec::new(), expr.span);
                }
                // A `return` leaves the innermost lambda only, and says so by its label: without
                // one it would leave the enclosing function, as in Kotlin, which no lambda can do
                // until non-local returns exist. The value is still checked, against the lambda's
                // result, so that one mistake gives one error.
                let in_lambda = self.builder.in_closure();
                let lambda = self.builder.closure_label();
                let written = label.as_ref().map(|label| label.name.as_str());
                let targets_innermost_lambda = in_lambda && written.is_some() && written == lambda;
                if (in_lambda || written.is_some()) && (written.is_none() || written != lambda) {
                    self.errors.push(TypeError::ReturnInLambda {
                        written: written.map(str::to_string),
                        lambda: lambda.map(str::to_string),
                        in_lambda,
                        span: label.as_ref().map_or(expr.span, |label| label.span),
                    });
                }
                let expected = self.current_expected_return.clone();
                let active_erased = if targets_innermost_lambda {
                    self.closure_erased_return.clone()
                } else if !self.builder.in_closure() {
                    self.erased_return.clone()
                } else {
                    None
                };
                let mut inferred_referent_ty = None;
                let value = if let Some(e) = opt_expr {
                    Some(if let Some(exp) = &expected {
                        if self.unit_without_return_type && !self.builder.in_closure() {
                            self.check_return_from_unit_body(e)
                        } else if let Some(erased) = &active_erased {
                            self.check_expr_in_form(e, exp, erased, Origin::Return)
                        } else {
                            self.check_expr_at(e, exp, Origin::Return)
                        }
                    } else {
                        let id = self.with_consuming(true, |c| c.infer_expr(e));
                        if targets_innermost_lambda
                            && self.inferred_closure_referent
                            && matches!(self.ty(id), Type::Reference { .. })
                        {
                            let (fitted, referent) = self.copy_value_out_of_borrow(id, e);
                            inferred_referent_ty = Some(referent);
                            fitted
                        } else {
                            id
                        }
                    })
                } else {
                    if let Some(exp) = &expected {
                        if exp != &Type::Unit && exp != &Type::Error {
                            self.errors.push(TypeError::ReturnTypeMismatch {
                                expected: exp.clone(),
                                found: Type::Unit,
                                span: expr.span,
                                help: None,
                            });
                        }
                    }
                    None
                };
                let ret_id = self.add(ExpressionKind::Return { value }, Type::Nothing, expr.span);
                if targets_innermost_lambda && expected.is_none() {
                    self.inferred_closure_returns
                        .push((ret_id, expr.span, inferred_referent_ty));
                }
                ret_id
            }

            ExprKind::Throw(operand) => self.infer_throw(operand, expr.span),

            ExprKind::Break | ExprKind::Continue => {
                // A jump names the innermost loop around it (D9 of `typed-tree`).
                let target = self.builder.loops.last().copied();
                if target.is_none() {
                    let keyword = match expr.kind {
                        ExprKind::Break => "break",
                        _ => "continue",
                    };
                    self.errors.push(TypeError::BreakOutsideLoop {
                        keyword,
                        span: expr.span,
                    });
                }
                let kind = match expr.kind {
                    ExprKind::Break => ExpressionKind::Break { target },
                    _ => ExpressionKind::Continue { target },
                };
                // What the loop's condition gives when false does not hold after a `break`, and
                // a `continue` reaches the condition of a `do`/`while` without the body's facts
                // (D6 of `smart-casts`).
                if target.is_some() {
                    if let Some(jumps) = self.builder.loop_jumps.last_mut() {
                        match expr.kind {
                            ExprKind::Break => jumps.breaks = true,
                            _ => jumps.continues = true,
                        }
                    }
                }
                self.add(kind, Type::Nothing, expr.span)
            }

            ExprKind::Template(parts) => self.infer_template(parts, expr.span),

            ExprKind::Increment {
                target,
                decrement,
                prefix,
            } => self.infer_increment_value(target, *decrement, *prefix, expr.span),

            // Type tests and casts of words (`words.rs`).
            ExprKind::TypeTest {
                expr: operand,
                ty,
                negated,
            } => self.infer_type_test(operand, ty, *negated, expr.span),
            ExprKind::Cast {
                expr: operand,
                ty,
                safe,
            } => self.infer_cast(operand, ty, *safe, expr.span),

            ExprKind::Closure {
                params,
                arrow,
                body,
            } => {
                let missing = if arrow.is_some() {
                    MissingImplicitParameter::DeclaredParameters(
                        params.iter().map(|p| p.name.clone()).collect(),
                    )
                } else {
                    MissingImplicitParameter::NoExpectedType
                };
                // A lambda is composable by its expected type, and without one only when it is
                // marked `@Composable` (D6 of `kotlin-spellings`).
                let is_compose = expr.is_composable_lambda();
                let prev =
                    self.enter_closure(is_compose, None, None, false, Some(missing), expr.span);

                // Without an expected function type, only a parameter that writes its type has
                // one (D11 of `overloads`); nothing gives the others a type (D6 of
                // `typechecker-soundness`), which are bound to the error type so the body is
                // still checked for other errors.
                let mut param_types = Vec::new();
                let mut parameters = Vec::new();
                for parameter in params {
                    let name = &parameter.name;
                    let written = parameter.ty.as_ref().map(|ty| {
                        self.check_annotation_names(ty);
                        self.lower_type(ty)
                    });
                    let sym = self.bind_local(
                        name,
                        written.clone().unwrap_or(Type::Error),
                        Mutability::Val,
                        LocalKind::ClosureParameter,
                        parameter.span,
                    );
                    parameters.push(Self::local_of(&sym).expect("a bound local"));
                    match self.env.define(sym) {
                        Ok(()) if written.is_some() => {}
                        Ok(()) => self.errors.push(TypeError::CannotInferType {
                            help: None,
                            message: format!(
                                "cannot infer the type of closure parameter '{}'; write its type, as in '{{ {}: Int -> ... }}', or pass the closure where a function type is expected",
                                name, name
                            ),
                            span: expr.span,
                        }),
                        Err(err) => self.errors.push(err),
                    }
                    param_types.push(written.unwrap_or(Type::Error));
                }
                // The body's value is what the closure returns.
                let body_id = self.with_consuming(true, |c| c.check_block(body, None));
                let (body_id, ret_ty) = self.finish_inferred_closure_return(body_id, body.span);
                let captures = self.exit_closure(prev);

                let ty = Type::function(is_compose, param_types, ret_ty);
                let kind = ExpressionKind::Closure {
                    parameters,
                    body: body_id,
                    is_compose,
                    is_borrowing: false,
                    is_part: false,
                    captures,
                    ownership_reason: None,
                };
                self.add(kind, ty, expr.span)
            }
        }
    }

    // Also ownership: `?:` passes the consuming mode on and reads a borrowed nullable.
    /// Infers the binary operation `left op right`. `expected`, the type the operation is checked
    /// against, if any, is the expected type of the fallback of `?:`, which a generic call there
    /// infers its type arguments from (D8 of `generics`).
    fn infer_binary_op(
        &mut self,
        op: BinaryOp,
        left: &Expr,
        right: &Expr,
        span: Span,
        expected: Option<&Type>,
    ) -> ExpressionId {
        let binary = |checker: &mut Self, l: ExpressionId, r: ExpressionId, ty: Type| {
            let kind = ExpressionKind::Binary {
                operator: binary_operator(op),
                left: l,
                right: r,
            };
            checker.add(kind, ty, span)
        };
        match op {
            BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Mod
            | BinaryOp::Lt
            | BinaryOp::LtEq
            | BinaryOp::Gt
            | BinaryOp::GtEq => self.infer_operator_binary(op, left, right, span),

            // `===` and `!==` are `==` and `!=` on the values that have an identity: class
            // values and words (D16 of `classes`).
            BinaryOp::Eq | BinaryOp::NotEq | BinaryOp::Identical | BinaryOp::NotIdentical => {
                let positive = matches!(op, BinaryOp::Eq | BinaryOp::Identical);
                let identity = matches!(op, BinaryOp::Identical | BinaryOp::NotIdentical);
                // An operand compared with `null` is read at its declared type, so that a test
                // of a path already narrowed is the test it is in Kotlin (D15 of
                // `smart-casts`).
                let is_null = |expr: &Expr| matches!(expr.kind, ExprKind::Literal(Literal::Null));
                let tested = match (is_null(left), is_null(right)) {
                    (false, true) => Some(true),
                    (true, false) => Some(false),
                    _ => None,
                };
                // An integer literal compared with an integer takes its type when it fits
                // (rule 5 of D3 of `numeric-tower`): the other operand is typed first.
                let literal = |expr: &Expr| super::numbers::is_integer_literal_expression(expr);
                let literal_side = match (literal(left), literal(right)) {
                    (true, false) => Some(true),
                    (false, true) => Some(false),
                    _ => None,
                };
                let (left_id, right_id) = match literal_side {
                    Some(left_is_literal) => {
                        let other = if left_is_literal { right } else { left };
                        let other_id = if tested.is_some() {
                            self.infer_declared_operand(other)
                        } else {
                            self.infer_equality_operand(other)
                        };
                        let other_ty =
                            super::ownership::peel_indirection(&self.ty(other_id)).clone();
                        let literal_expr = if left_is_literal { left } else { right };
                        let literal_id = match super::numbers::expected_integer(Some(&other_ty)) {
                            Some(integer) => {
                                let integer = integer.clone();
                                self.infer_literal_expression(literal_expr, &integer)
                            }
                            None => self.infer_equality_operand(literal_expr),
                        };
                        if left_is_literal {
                            (literal_id, other_id)
                        } else {
                            (other_id, literal_id)
                        }
                    }
                    None => {
                        let left_id = if tested == Some(true) {
                            self.infer_declared_operand(left)
                        } else {
                            self.infer_equality_operand(left)
                        };
                        let right_id = if tested == Some(false) {
                            self.infer_declared_operand(right)
                        } else {
                            self.infer_equality_operand(right)
                        };
                        (left_id, right_id)
                    }
                };
                // A value of a word type parameter is compared as the word it holds (D6 of
                // `generic-classes`).
                let (left_id, right_id) = {
                    let word = |checker: &mut Self, id: ExpressionId| {
                        let ty = checker.ty(id);
                        if super::generic_members::is_word_parameter(
                            super::ownership::peel_indirection(&ty),
                        ) {
                            checker.word_value(id)
                        } else {
                            id
                        }
                    };
                    let left_id = word(self, left_id);
                    (left_id, word(self, right_id))
                };
                let (left_ty, right_ty) = (self.ty(left_id), self.ty(right_id));
                // What the test gives (D2 of `smart-casts`), once its node is built.
                let binary = |checker: &mut Self, l: ExpressionId, r: ExpressionId, ty: Type| {
                    let node = binary(checker, l, r, ty);
                    if let Some(left_tested) = tested {
                        let operand = if left_tested { left_id } else { right_id };
                        checker.record_null_test(node, operand, positive);
                    }
                    node
                };

                if left_ty == Type::Error || right_ty == Type::Error {
                    return binary(self, left_id, right_id, Type::Bool);
                }

                // Two entries of an enum class are identical exactly when they are equal (D9
                // of `data-enum-sealed`): `===` is `==` on their ordinals. The operands are
                // checked again as those of `==`; they are entries, which nothing moves.
                let entry = |ty: &Type| {
                    let peeled = super::ownership::peel_indirection(ty);
                    let peeled = match peeled {
                        Type::Nullable(inner) => inner.as_ref(),
                        other => other,
                    };
                    matches!(peeled, Type::EnumClass(_))
                };
                if identity && entry(&left_ty) && entry(&right_ty) {
                    let operator = binary_operator(if positive {
                        BinaryOp::Eq
                    } else {
                        BinaryOp::NotEq
                    });
                    let (left_id, right_id) = if right_ty.is_assignable_in(&left_ty, &self.types) {
                        (left_id, self.coerce_to(right_id, &left_ty))
                    } else if left_ty.is_assignable_in(&right_ty, &self.types) {
                        (self.coerce_to(left_id, &right_ty), right_id)
                    } else {
                        self.errors.push(TypeError::TypeMismatch {
                            expected: left_ty,
                            found: right_ty,
                            span,
                            help: None,
                        });
                        return self.error_node(vec![left_id, right_id], span);
                    };
                    let kind = ExpressionKind::Binary {
                        operator,
                        left: left_id,
                        right: right_id,
                    };
                    return self.add(kind, Type::Bool, span);
                }

                // Only objects have an identity: class values and what an `Any` holds, where
                // two boxes of one number are one value, and strings, whose identity is their
                // value (D14 of `strings-as-objects`). The other types get theirs with the stage
                // that makes them objects.
                if identity {
                    let null = Type::Nothing.nullable();
                    let has_identity = |ty: &Type| {
                        let mut peeled = ty;
                        while let Type::Reference { inner, .. } = peeled {
                            peeled = inner;
                        }
                        peeled.is_string_value()
                            || peeled.is_function_value()
                            || ty.is_class_value()
                            || ty.is_word()
                            || matches!(ty, Type::Nullable(inner) if inner.is_word())
                            || *ty == null
                    };
                    // A string, a function value (D8 of `shared-function-values`), and a data
                    // class of values (D5 of `data-enum-sealed`) have no identity typed code may
                    // test: whether two evaluations are one object is not specified. A test
                    // against `null` asks nothing of it.
                    let value_without_identity = |checker: &Self, ty: &Type| {
                        let mut peeled = ty;
                        while let Type::Reference { inner, .. } = peeled {
                            peeled = inner;
                        }
                        let peeled = match peeled {
                            Type::Nullable(inner) => inner.as_ref(),
                            other => other,
                        };
                        peeled.is_string_value()
                            || peeled.is_function_value()
                            || checker.is_data_class_of_values(peeled)
                    };
                    let against_null = left_ty == null || right_ty == null;
                    let hidden = [&left_ty, &right_ty]
                        .into_iter()
                        .find(|ty| value_without_identity(self, ty))
                        .filter(|_| !against_null)
                        .cloned();
                    if let Some(hidden) = hidden {
                        self.errors.push(TypeError::IdentityOfValue {
                            operator: op.as_str().to_string(),
                            left: left_ty,
                            right: right_ty,
                            span,
                            help: format!(
                                "a '{}' is a value, whose identity no code can test; compare values with '{} {} {}'",
                                hidden,
                                left,
                                if positive { "==" } else { "!=" },
                                right
                            ),
                        });
                        return self.error_node(vec![left_id, right_id], span);
                    }
                    if !has_identity(&left_ty) || !has_identity(&right_ty) {
                        // Kotlin's headline, as for a value without identity: a mismatch of
                        // `Int` and `Int` would name no difference.
                        self.errors.push(TypeError::IdentityOfValue {
                            operator: op.as_str().to_string(),
                            left: left_ty,
                            right: right_ty,
                            span,
                            help: format!(
                                "'{}' compares identities, which only objects have; compare values with '{} {} {}'",
                                op.as_str(),
                                left,
                                if positive { "==" } else { "!=" },
                                right
                            ),
                        });
                        return self.error_node(vec![left_id, right_id], span);
                    }
                }

                // A type parameter has no equality until traits exist (D5 of `generics`); only
                // a comparison with `null` reads a `T?`.
                // An object of a generic class (`this` in `Box<E>`) has an identity and an
                // `equals` whatever its arguments: only a value of the parameter itself is held
                // back.
                let null = Type::Nothing.nullable();
                let parameter_value = |ty: &Type| {
                    let peeled = super::ownership::peel_indirection(ty);
                    !peeled.is_class_value() && peeled.mentions_parameter_outside_functions()
                };
                let compares_parameters = parameter_value(&left_ty) || parameter_value(&right_ty);
                if compares_parameters && left_ty != null && right_ty != null {
                    let help = type_parameter_operator_help(op, &left_ty, &right_ty);
                    self.errors.push(TypeError::OperatorMismatch {
                        operator: operator_text(op).to_string(),
                        left: left_ty,
                        right: right_ty,
                        span,
                        help,
                    });
                    return binary(self, left_id, right_id, Type::Error);
                }

                // An object compared with a word is the word that holds it: another
                // reference to it, since the comparison only reads its operands (D16 of
                // `classes`).
                let as_word = |checker: &mut Self, id: ExpressionId, ty: &Type, other: &Type| {
                    let other_is_word = other.is_word()
                        || matches!(other, Type::Nullable(inner) if inner.is_word());
                    // An object or function value compared with a word (or an object compared
                    // with a supertype) is boxed or upcast, which reads a value: another
                    // reference to it (D16 of `classes`, D1 of `shared-function-values`).
                    if (ty.is_class_value() || ty.is_function_value())
                        && (other_is_word || ty != other)
                    {
                        checker.consume(id)
                    } else {
                        id
                    }
                };
                if right_ty.is_assignable_in(&left_ty, &self.types) {
                    // Both operands are compared at one type (D6 of `typed-tree`).
                    let right_id = as_word(self, right_id, &right_ty, &left_ty);
                    let right_id = self.coerce_to(right_id, &left_ty);
                    binary(self, left_id, right_id, Type::Bool)
                } else if left_ty.is_assignable_in(&right_ty, &self.types) {
                    let left_id = as_word(self, left_id, &left_ty, &right_ty);
                    let left_id = self.coerce_to(left_id, &right_ty);
                    binary(self, left_id, right_id, Type::Bool)
                } else if let Some(common) = self.nullable_common_type(&left_ty, &right_ty) {
                    // A nullable compared with a value of its payload's supertype, or the other
                    // way round (`Tone? == Any`, `Shape.Circle? == Shape`): both are compared at
                    // the supertype's nullable, as Kotlin compares them. An operand converted
                    // to it is read as a value: another reference to an object, a string or a
                    // word, or a copy.
                    let read = |checker: &mut Self, id: ExpressionId, ty: &Type| {
                        if *ty != common && (ty.is_shared_value() || checker.is_copy(ty)) {
                            checker.consume(id)
                        } else {
                            id
                        }
                    };
                    let left_id = read(self, left_id, &left_ty);
                    let left_id = self.coerce_to(left_id, &common);
                    let right_id = read(self, right_id, &right_ty);
                    let right_id = self.coerce_to(right_id, &common);
                    binary(self, left_id, right_id, Type::Bool)
                } else if self.related_objects(&left_ty, &right_ty) {
                    // Two objects whose classes are related with other arguments (`Box<Int>`
                    // and `Box<Long>`) are compared as the words they are (D6 of
                    // `generic-classes`): `equals` decides, as in Kotlin.
                    let word = Type::Any.nullable();
                    let left_id = as_word(self, left_id, &left_ty, &word);
                    let left_id = self.coerce_to(left_id, &word);
                    let right_id = as_word(self, right_id, &right_ty, &word);
                    let right_id = self.coerce_to(right_id, &word);
                    binary(self, left_id, right_id, Type::Bool)
                } else {
                    self.errors.push(TypeError::TypeMismatch {
                        expected: left_ty,
                        found: right_ty,
                        span,
                        help: None,
                    });
                    binary(self, left_id, right_id, Type::Error)
                }
            }

            BinaryOp::And | BinaryOp::Or => {
                let conjunction = op == BinaryOp::And;
                let left_id = self.check_operand(left, &Type::Bool);
                // The right operand runs only when the left one is true (`&&`) or false
                // (`||`), and is checked under what that gives (D2 of `smart-casts`).
                let Implications {
                    when_true: left_true,
                    when_false: left_false,
                } = self.builder.flow.take_condition(left_id);
                let (under, other) = if conjunction {
                    (left_true, left_false)
                } else {
                    (left_false, left_true)
                };
                let (right_id, exits) =
                    self.in_operand(&under, |c| c.check_operand(right, &Type::Bool));
                let Implications {
                    when_true: right_true,
                    when_false: right_false,
                } = self.builder.flow.take_condition(right_id);
                let (also, either) = if conjunction {
                    (right_true, right_false)
                } else {
                    (right_false, right_true)
                };
                let operator = if conjunction {
                    LogicalOperator::And
                } else {
                    LogicalOperator::Or
                };
                let kind = ExpressionKind::Logical {
                    operator,
                    left: left_id,
                    right: right_id,
                };
                let node = self.add(kind, Type::Bool, span);
                if exits {
                    // The right operand never returns: after the expression, the left one
                    // decided alone (D8).
                    self.builder.flow.assume(&other);
                } else {
                    // Both operands decided one outcome, either of them the other.
                    let both = self.builder.flow.concat(under, also);
                    let one = self.builder.flow.intersect(other, either);
                    let implications = if conjunction {
                        Implications {
                            when_true: both,
                            when_false: one,
                        }
                    } else {
                        Implications {
                            when_true: one,
                            when_false: both,
                        }
                    };
                    self.builder.flow.set_condition(node, implications);
                }
                node
            }

            BinaryOp::Elvis => {
                // Both sides produce the result, so both are consumed when it is. The left
                // side is tested against `null`: a place is read at its declared type, as the
                // operand of `== null` is (D15 and D29 of `smart-casts`).
                let consuming = self.parent_consuming;
                let left_is_path = matches!(
                    left.kind,
                    ExprKind::Ident(_) | ExprKind::This | ExprKind::MemberAccess { .. }
                );
                let left_id = if left_is_path {
                    let id = self.infer_declared_read(left);
                    if consuming {
                        let ty = self.ty(id);
                        self.check_move_source(left, &ty);
                        self.consume(id)
                    } else {
                        id
                    }
                } else {
                    self.with_consuming(consuming, |c| c.infer_expr(left))
                };
                // The right side is checked even when the left side cannot be null. A borrowed
                // nullable `&(T?)` is read as `(&T)?` (D8 of `reference-access`).
                // A word type parameter that may be `null` is read as its word (D6 of
                // `generic-classes`).
                let read_as_word = super::generic_members::is_word_parameter(&self.ty(left_id))
                    && super::generic_members::may_be_null(&self.ty(left_id));
                // The parameter the result is read back as when the fallback is one too (`b ?:
                // x` with `b: T?` and `x: T` is a `T`, as in Kotlin).
                let word_parameter = read_as_word.then(|| match self.ty(left_id) {
                    Type::Nullable(inner) => *inner,
                    other => other,
                });
                let left_id = if read_as_word {
                    self.word_value(left_id)
                } else {
                    left_id
                };
                let left_ty = self.ty(left_id);
                let (left_id, left_ty) = match nullable_view(&left_ty) {
                    Some(view) => (self.nullable_view_chain(left_id), view),
                    None => (left_id, left_ty),
                };
                let left_is_nullable = matches!(left_ty, Type::Nullable(_));
                let inner = match left_ty {
                    Type::Nullable(inner) => *inner,
                    other => other,
                };
                // The right side runs only when the left one is `null`. When it never returns,
                // the left side was not `null` after the expression (D8 of `smart-casts`); what
                // that proves is observed before the right side runs. A fallback that is a
                // literal or a name returns: nothing is observed for it, so that a body whose
                // only use of a nullable is `x ?: "none"` gives no path an id and stays idle
                // (D23).
                let returns = matches!(
                    right.kind,
                    ExprKind::Literal(_) | ExprKind::Ident(_) | ExprKind::This
                );
                let proved = if left_is_nullable && !returns {
                    self.non_null_facts(left_id)
                } else {
                    FactList::default()
                };
                let (right_id, exits) = self.in_operand(&FactList::default(), |c| {
                    c.with_consuming(consuming, |c| c.infer_expr_expecting(right, expected))
                });
                if exits {
                    self.builder.flow.assume(&proved);
                }
                let right_ty = self.ty(right_id);
                let parameter_result = word_parameter.filter(|parameter| {
                    right_ty != Type::Nothing
                        && right_ty != Type::Error
                        && right_ty.is_assignable_in(parameter, &self.types)
                });
                let mut fits = true;
                // A fallback of the parameter's type: the elvis is of words, `Any?`, since the
                // parameter's argument may be nullable, and is read back as the parameter.
                let ty = if parameter_result.is_some() {
                    super::generic_members::nullable_any()
                } else if inner == Type::Error || right_ty == Type::Error {
                    Type::Error
                } else if right_ty == Type::Nothing {
                    inner
                } else if inner == Type::Nothing {
                    right_ty
                } else if right_ty.is_assignable_in(&inner, &self.types) {
                    inner
                } else if inner.is_assignable_in(&right_ty, &self.types) {
                    right_ty
                } else {
                    self.errors.push(TypeError::TypeMismatch {
                        expected: inner.clone(),
                        found: right_ty,
                        span,
                        help: None,
                    });
                    fits = false;
                    inner
                };
                // Both sides are coerced to the result (D6 of `typed-tree`).
                let (left_id, right_id) = if fits {
                    let left_slot = if left_is_nullable {
                        ty.clone().nullable()
                    } else {
                        ty.clone()
                    };
                    // A fallback of the parameter's type is the word it holds (D3).
                    let right_id = if parameter_result.is_some() {
                        self.word_of(right_id)
                    } else {
                        self.coerce_to(right_id, &ty)
                    };
                    (self.coerce_to(left_id, &left_slot), right_id)
                } else {
                    (left_id, right_id)
                };
                let kind = ExpressionKind::Elvis {
                    nullable: left_id,
                    fallback: right_id,
                };
                let elvis = self.add(kind, ty, span);
                match parameter_result {
                    Some(parameter) => self.read_word(elvis, &parameter, false, span),
                    None => elvis,
                }
            }

            BinaryOp::In | BinaryOp::NotIn => self.infer_membership(op, left, right, span),

            // A half-open range has the same type; whether it excludes its end is a property
            // of the runtime value.
            BinaryOp::Range | BinaryOp::HalfOpenRange => {
                let start = self.check_operand(left, &Type::Int);
                let end = self.check_operand(right, &Type::Int);
                let kind = ExpressionKind::Range {
                    start,
                    end,
                    end_inclusive: op == BinaryOp::Range,
                };
                self.add(kind, Type::plain_struct(NominalId::builtin_range()), span)
            }
        }
    }

    /// The built-in arithmetic or ordering operation `op` of the operands `left_id` and
    /// `right_id`, read through their layers, reporting operand types it does not accept.
    pub(super) fn builtin_binary(
        &mut self,
        op: BinaryOp,
        left_id: ExpressionId,
        right_id: ExpressionId,
        span: Span,
    ) -> ExpressionId {
        let binary = |checker: &mut Self, l: ExpressionId, r: ExpressionId, ty: Type| {
            let kind = ExpressionKind::Binary {
                operator: binary_operator(op),
                left: l,
                right: r,
            };
            checker.add(kind, ty, span)
        };
        let (left_ty, right_ty) = (self.ty(left_id), self.ty(right_id));
        if matches!(
            op,
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod
        ) {
            let ty = if left_ty == Type::Error || right_ty == Type::Error {
                Type::Error
            } else if let Some(ty) = arithmetic_result(op, &left_ty, &right_ty) {
                return self.arithmetic(op, left_id, right_id, ty, span);
            } else if let Some(help) = type_parameter_operator_help(op, &left_ty, &right_ty) {
                // The operator, not an operand, does not apply (D5 of `generics`).
                self.errors.push(TypeError::OperatorMismatch {
                    operator: operator_text(op).to_string(),
                    left: left_ty,
                    right: right_ty,
                    span,
                    help: Some(help),
                });
                Type::Error
            } else {
                // Strict typing: no implicit widening (e.g. Int + Float rejected). An operand
                // that may be `null` says why no test narrowed it (D12 of `smart-casts`).
                let help = self.nullable_operand_help(left_id, right_id);
                self.errors.push(TypeError::TypeMismatch {
                    expected: left_ty,
                    found: right_ty,
                    span,
                    help,
                });
                Type::Error
            };
            binary(self, left_id, right_id, ty)
        } else {
            if let Some(compared) = ordering_type(&left_ty, &right_ty) {
                // Two numbers are compared at the higher rank (D5 of `numeric-tower`).
                let left_id = self.convert_number(left_id, &compared);
                let right_id = self.convert_number(right_id, &compared);
                return binary(self, left_id, right_id, Type::Bool);
            }
            let comparable = left_ty == Type::Error || right_ty == Type::Error;
            let ty = if comparable {
                Type::Bool
            } else {
                // Two `Bool`s or two `String`s must not read "expected 'Bool', found
                // 'Bool'": the operator, not an operand, does not apply.
                let help = type_parameter_operator_help(op, &left_ty, &right_ty)
                    .or_else(|| self.nullable_operand_help(left_id, right_id))
                    .or_else(|| {
                        Some(format!(
                            "'{}' needs two numbers or two 'Char's",
                            operator_text(op)
                        ))
                    });
                self.errors.push(TypeError::OperatorMismatch {
                    operator: operator_text(op).to_string(),
                    left: left_ty,
                    right: right_ty,
                    span,
                    help,
                });
                Type::Error
            };
            binary(self, left_id, right_id, ty)
        }
    }

    /// The built-in `-` of an `Int` or `Double`, or `!` of a `Bool`, of `operand`, read through
    /// its layers, reporting another operand type.
    pub(super) fn builtin_unary(
        &mut self,
        op: UnaryOp,
        operand: ExpressionId,
        span: Span,
    ) -> ExpressionId {
        let ty = self.ty(operand);
        if op == UnaryOp::Not {
            let operand = if ty.is_assignable_in(&Type::Bool, &self.types) {
                self.coerce_to(operand, &Type::Bool)
            } else {
                if ty != Type::Error {
                    let span = self.builder.span_of(operand);
                    self.with_origin(Origin::Value, |c| c.report_mismatch(&Type::Bool, ty, span));
                }
                self.wrap_error(operand)
            };
            let kind = ExpressionKind::Unary {
                operator: UnaryOperator::Not,
                operand,
            };
            // The negation gives what its operand gives, swapped (D2 of `smart-casts`).
            let implications = self.builder.flow.take_condition(operand);
            let node = self.add(kind, Type::Bool, span);
            self.builder
                .flow
                .set_condition(node, implications.negated());
            return node;
        }
        // A number is negated at its rank, so `-b` of a `Byte` is an `Int` (D5 of
        // `numeric-tower`).
        let (operand, ty) = match ty.number_rank() {
            Some(rank) => {
                let ranked = Type::of_number_rank(rank);
                (self.convert_number(operand, &ranked), ranked)
            }
            None => (operand, ty),
        };
        let ty = if ty.is_number() || ty == Type::Error {
            ty
        } else {
            self.errors.push(TypeError::TypeMismatch {
                expected: Type::Int,
                found: ty,
                span,
                help: None,
            });
            Type::Error
        };
        let kind = ExpressionKind::Unary {
            operator: UnaryOperator::Negate,
            operand,
        };
        self.add(kind, ty, span)
    }

    /// The node of `left op right`, whose type `ty` [`arithmetic_result`] gave, with its operands
    /// converted to it (D5 of `numeric-tower`): a `Char` and an integer are added as codes, the
    /// sum then a `Char` again (D8), and a `Char` minus a `Char` is the difference of the codes.
    fn arithmetic(
        &mut self,
        op: BinaryOp,
        left_id: ExpressionId,
        right_id: ExpressionId,
        ty: Type,
        span: Span,
    ) -> ExpressionId {
        let at = if ty == Type::Char {
            Type::Int
        } else {
            ty.clone()
        };
        let (left_id, right_id) = if ty.is_number() || ty == Type::Char {
            (
                self.convert_number(left_id, &at),
                self.convert_number(right_id, &at),
            )
        } else {
            (left_id, right_id)
        };
        let kind = ExpressionKind::Binary {
            operator: binary_operator(op),
            left: left_id,
            right: right_id,
        };
        let node = self.add(kind, at.clone(), span);
        if ty == Type::Char {
            self.convert_number(node, &Type::Char)
        } else {
            node
        }
    }

    /// Whether `expr` is an optional place: a chain of `?.` (or `.`) field accesses which has at
    /// least one `?.` (`t?.lead` in `t?.lead?.greet()`), from any root, as a `.` field path is a
    /// place from any root: a root that is not a place is evaluated into a temporary first
    /// (`u()?.name`). As the receiver of a call it is borrowed where it lives when every link is
    /// present (D10 of `extension-methods`).
    pub(super) fn is_optional_place(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::MemberAccess {
                target,
                is_safe_nav,
                ..
            } => {
                self.type_name_symbol(target).is_none()
                    && (*is_safe_nav || self.is_optional_place(target))
            }
            _ => false,
        }
    }

    /// Infers `target[index]` (D7 of `collections`), returning its node and whether the element
    /// may be written. The target is read in place when it is a place and consumed into a
    /// temporary otherwise, then read through its `&`, `&mut` and `Heap<T>` layers; the index
    /// is an `Int`. An element of a list is the place `Index { base, index }`, writable when
    /// every layer above it is. A string's character is computed, not stored: `s[i]` is a call
    /// of the built-in `get` with a shared receiver borrow of the string (D5 of
    /// `runtime-strings-and-drops`), never writable. Any other target is `E4002`.
    fn infer_index(&mut self, target: &Expr, indices: &[Expr], span: Span) -> (ExpressionId, bool) {
        let (target_id, is_place, target_writable) = self.infer_index_target(target);
        let target_ty = self.ty(target_id);
        // Any other type is indexed through its `get` operator (D9 of `operator-conventions`).
        if !matches!(peel_indirection(&target_ty), Type::String | Type::Error) {
            self.builder.accessor_index_spans.insert(span);
            return self.infer_accessor_index(
                target,
                (target_id, is_place, target_writable),
                indices,
                span,
            );
        }
        let base = self.peel_indirection_nodes(target_id);
        let indexed = self.ty(base);
        // A string takes exactly one index (D9 of `operator-conventions`).
        if indexed == Type::String && indices.len() != 1 {
            let mut children = vec![base];
            for index in indices {
                children.push(self.with_origin(Origin::Value, |c| c.check_expr(index, &Type::Int)));
            }
            self.errors.push(TypeError::CallSignatureMismatch {
                message: format!(
                    "a 'String' takes exactly one index, found {}",
                    indices.len()
                ),
                span,
            });
            return (self.error_node(children, span), false);
        }
        let index = &indices[0];
        let index_id = self.with_origin(Origin::Value, |c| c.check_expr(index, &Type::Int));
        match self.ty(base) {
            Type::String => {
                let call = self.builtin_member_call(
                    BuiltinFunction::StringCharacter,
                    base,
                    vec![index_id],
                    span,
                );
                (call, false)
            }
            Type::Error => (self.error_node(vec![base, index_id], span), false),
            other => {
                self.errors.push(TypeError::TypeMismatch {
                    expected: Type::String,
                    found: other,
                    span,
                    help: Some(
                        "only a 'String' or a type with an operator 'get' can be indexed"
                            .to_string(),
                    ),
                });
                (self.error_node(vec![base, index_id], span), false)
            }
        }
    }

    /// Infers a place expression (a binding or a field path such as `o.user.name`), returning
    /// its node together with whether the place itself may be written.
    ///
    /// A binding is writable when it is `var`. A field is writable when it is `var`, whatever the
    /// path that reaches it, through a `val` binding, a `val` field or a shared `&` borrow
    /// included (D1 of `mutable-fields-through-references`): a reference cannot be re-pointed by
    /// its holder, but the fields its referent declares `var` can be written. Any other
    /// expression is a temporary, which is writable unless it is reached through a shared
    /// reference.
    pub(super) fn infer_place(&mut self, expr: &Expr) -> (ExpressionId, bool) {
        self.infer_place_as(expr, true)
    }

    /// Infers the place `expr` as [`Self::infer_place`] does, with its own place at its
    /// declared type, whatever is known of it: the operand of `&mut`, which may write `null`
    /// (D3 of `smart-casts`).
    pub(super) fn infer_declared_place(&mut self, expr: &Expr) -> (ExpressionId, bool) {
        self.infer_place_as(expr, false)
    }

    fn infer_place_as(&mut self, expr: &Expr, narrow: bool) -> (ExpressionId, bool) {
        if let Some(field) = self.implicit_this_field(expr) {
            return self.infer_place_as(&field, narrow);
        }
        let read = |checker: &mut Self, expr: &Expr| {
            if narrow {
                checker.infer_expr(expr)
            } else {
                checker.infer_declared_read(expr)
            }
        };
        match &expr.kind {
            // `this` is a `val`: a `mut fun` writes through it, never to it.
            ExprKind::This => (read(self, expr), false),
            ExprKind::Ident(name) => {
                let id = read(self, expr);
                let writable = matches!(
                    self.env.lookup(name).map(|sym| &sym.kind),
                    Some(SymbolKind::Variable {
                        mutability: Mutability::Var,
                        ..
                    })
                );
                (id, writable)
            }
            ExprKind::MemberAccess {
                target,
                member,
                is_safe_nav,
            } => {
                if let Some((node, _)) = self.type_name_member(target, member, expr.span) {
                    return (node, true);
                }
                // An object nested in a class is a value (D10 of `data-enum-sealed`).
                if !*is_safe_nav {
                    if let Some(node) = self.nested_object_named(target, member, expr.span) {
                        return (node, false);
                    }
                }
                // The target of `?.` is tested against `null`, at its declared type (D15 and

                // D29 of `smart-casts`).
                let (base, _) = if *is_safe_nav {
                    self.infer_declared_place(target)
                } else {
                    self.infer_place(target)
                };
                let (node, is_var) =
                    self.build_member_access(base, member, *is_safe_nav, expr.span);
                let node = if narrow {
                    self.narrowed_read(node)
                } else {
                    node
                };
                // An enum variant is a fresh temporary rather than a field.
                let writable = match is_var {
                    // A property read is a temporary, writable unless reached through a shared
                    // borrow (D6 of `core-library-in-prism`).
                    _ if self.builder.property_read_spans.contains(&expr.span) => true,
                    // A `var` field is a mutable place whatever its path (D1 of
                    // `mutable-fields-through-references`).
                    Some(is_var) => is_var,
                    None => true,
                };
                (node, writable)
            }
            ExprKind::Index { target, indices } => self.infer_index(target, indices, expr.span),
            // Any other root is a temporary, so what its branches and `?:` operands give is
            // consumed (the `ownership` spec, "Consuming Positions").
            _ => (self.infer_read(expr), true),
        }
    }
}

/// The type of `left op right` for the arithmetic operator `op`, when it applies (D5 and D8 of
/// `numeric-tower`): for two numbers the higher of their ranks (`Byte`, `Short` and `Int` rank
/// as `Int`, below `Long`, `Float` and `Double`), a `Char` plus or minus an integer of `Int`'s
/// rank a `Char`, a `Char` minus a `Char` an `Int`, and `String` with `String` for `+`. One
/// lookup, with no search.
pub(super) fn arithmetic_result(op: BinaryOp, left: &Type, right: &Type) -> Option<Type> {
    if let (Some(left_rank), Some(right_rank)) = (left.number_rank(), right.number_rank()) {
        return Some(Type::of_number_rank(left_rank.max(right_rank)));
    }
    let int_rank = |ty: &Type| ty.number_rank() == Some(0);
    match (left, right) {
        (Type::Char, other) if int_rank(other) && matches!(op, BinaryOp::Add | BinaryOp::Sub) => {
            Some(Type::Char)
        }
        (Type::Char, Type::Char) if op == BinaryOp::Sub => Some(Type::Int),
        (Type::String, Type::String) if op == BinaryOp::Add => Some(Type::String),
        _ => None,
    }
}

/// The type two operands of an ordering operator are compared at (D5 of `numeric-tower`): the
/// higher rank of two numbers, or `Char` for two `Char`s.
pub(super) fn ordering_type(left: &Type, right: &Type) -> Option<Type> {
    match (left.number_rank(), right.number_rank()) {
        (Some(left_rank), Some(right_rank)) => {
            Some(Type::of_number_rank(left_rank.max(right_rank)))
        }
        _ if *left == Type::Char && *right == Type::Char => Some(Type::Char),
        // Entries of one enum class are ordered by ordinal (D9 of `data-enum-sealed`).
        _ if matches!(left, Type::EnumClass(_)) && left == right => Some(left.clone()),
        _ => None,
    }
}

/// An ordering operator as written in the source.
fn operator_text(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Lt => "<",
        BinaryOp::LtEq => "<=",
        BinaryOp::Gt => ">",
        BinaryOp::GtEq => ">=",
        BinaryOp::Eq => "==",
        BinaryOp::NotEq => "!=",
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Mod => "%",
        BinaryOp::In => "in",
        BinaryOp::NotIn => "!in",
        BinaryOp::Identical => "===",
        BinaryOp::NotIdentical => "!==",
        _ => unreachable!(
            "only arithmetic, equality, identity and ordering operators are reported by their text"
        ),
    }
}

/// The typed-tree operator of an arithmetic or comparison operator.
pub(super) fn binary_operator(op: BinaryOp) -> BinaryOperator {
    match op {
        BinaryOp::Add => BinaryOperator::Add,
        BinaryOp::Sub => BinaryOperator::Subtract,
        BinaryOp::Mul => BinaryOperator::Multiply,
        BinaryOp::Div => BinaryOperator::Divide,
        BinaryOp::Mod => BinaryOperator::Remainder,
        BinaryOp::Eq => BinaryOperator::Equal,
        BinaryOp::NotEq => BinaryOperator::NotEqual,
        BinaryOp::Lt => BinaryOperator::Less,
        BinaryOp::LtEq => BinaryOperator::LessOrEqual,
        BinaryOp::Gt => BinaryOperator::Greater,
        BinaryOp::GtEq => BinaryOperator::GreaterOrEqual,
        BinaryOp::Identical => BinaryOperator::Identical,
        BinaryOp::NotIdentical => BinaryOperator::NotIdentical,
        BinaryOp::And
        | BinaryOp::Or
        | BinaryOp::Elvis
        | BinaryOp::Range
        | BinaryOp::HalfOpenRange
        | BinaryOp::In
        | BinaryOp::NotIn => {
            unreachable!(
                "'{}' is not an arithmetic or comparison operator",
                op.as_str()
            )
        }
    }
}

/// The help of the operator `op` applied to a value of a type parameter (D5 of `generics`):
/// no bound gives a type parameter equality, orderings or arithmetic until traits exist.
pub(super) fn type_parameter_operator_help(
    op: BinaryOp,
    left: &Type,
    right: &Type,
) -> Option<String> {
    if !(left.mentions_parameter_outside_functions()
        || right.mentions_parameter_outside_functions())
    {
        return None;
    }
    let what = match op {
        BinaryOp::Eq | BinaryOp::NotEq => "equality, neither '==' nor '!='",
        BinaryOp::Lt | BinaryOp::LtEq | BinaryOp::Gt | BinaryOp::GtEq => "orderings",
        _ => "arithmetic operators",
    };
    Some(format!(
        "type parameters have no {}, with or without a bound, until traits exist",
        what
    ))
}

/// Whether `expected` is a function type, through a `?` and a reference: the only expected
/// types that select one of the functions an overloaded name binds (D10 of `overloads`).
fn expects_function(expected: &Type) -> bool {
    match expected {
        Type::Fn { .. } => true,
        Type::Nullable(inner) | Type::Reference { inner, .. } => expects_function(inner),
        _ => false,
    }
}

impl TypeChecker {
    /// The type `==` compares `left` and `right` at when exactly one is a nullable and its
    /// payload and the other are related by assignability: the nullable of the supertype
    /// (`Tone?` and `Any` at `Any?`), as Kotlin's equality applies to them.
    fn nullable_common_type(&self, left: &Type, right: &Type) -> Option<Type> {
        let (payload, other) = match (left, right) {
            (Type::Nullable(inner), other) | (other, Type::Nullable(inner))
                if !matches!(other, Type::Nullable(_)) =>
            {
                (inner.as_ref(), other)
            }
            _ => return None,
        };
        if other.is_assignable_in(payload, &self.types) {
            Some(payload.clone().nullable())
        } else if payload.is_assignable_in(other, &self.types) {
            Some(other.clone().nullable())
        } else {
            None
        }
    }

    /// Whether `left` and `right` are class or interface values, or nullables of them, whose
    /// classes are related by subtyping when their arguments are ignored (D6 of
    /// `generic-classes`): `Box<Int>` and `Box<Long>`, `Cell<Int>` and `Source<String>`.
    fn related_objects(&self, left: &Type, right: &Type) -> bool {
        use prism_typed_tree::hierarchy::Hierarchy;
        let nominal = |ty: &Type| -> Option<crate::types::NominalId> {
            let payload = match ty {
                Type::Nullable(inner) => inner.as_ref(),
                other => other,
            };
            match payload {
                Type::Class { id, .. } | Type::Interface { id, .. } => Some(id.clone()),
                _ => None,
            }
        };
        match (nominal(left), nominal(right)) {
            (Some(left), Some(right)) => {
                self.types.is_nominal_subtype(&left, &right)
                    || self.types.is_nominal_subtype(&right, &left)
            }
            _ => false,
        }
    }

    /// Whether `ty` is a non-null subtype of `/prism/core/exceptions::Throwable` (either a class
    /// whose superclass chain reaches `Throwable`, or a type parameter bounded by such a class).
    pub(super) fn is_throwable_type(&self, ty: &Type) -> bool {
        self.types.is_throwable_type(ty)
    }

    /// Peels any leading reference wrappers (`&T`, `&mut T`) from `ty`.
    fn peel_references(mut ty: &Type) -> &Type {
        while let Type::Reference { inner, .. } = ty {
            ty = inner;
        }
        ty
    }

    /// Type-checks `throw operand`: operand must be a non-null subtype of
    /// `/prism/core/exceptions::Throwable` (`E4050`), and the expression has bottom type
    /// `Nothing` (`exceptions-surface`, D2).
    fn infer_throw(&mut self, operand: &Expr, span: Span) -> ExpressionId {
        let mut value_id = self.with_consuming(true, |c| c.infer_expr(operand));
        let mut found = self.ty(value_id);
        // If the operand is a reference to a `Throwable` (e.g. `e: &Throwable`), peel the
        // reference and share out the class value.
        if matches!(found, Type::Reference { .. })
            && self.is_throwable_type(Self::peel_references(&found))
        {
            let derefed = self.peel_reference_nodes(value_id);
            value_id = self.consume(derefed);
            found = self.ty(value_id);
        }
        match &found {
            Type::Error | Type::Nothing => self.add(
                ExpressionKind::Throw { value: value_id },
                Type::Nothing,
                span,
            ),
            Type::Class { id, .. } if self.types.is_throwable_class(id) => self.add(
                ExpressionKind::Throw { value: value_id },
                Type::Nothing,
                span,
            ),
            Type::Parameter(param) if self.is_throwable_type(&found) => {
                if param.is_word {
                    if let Some(unboxed) = self.bound_receiver(value_id) {
                        value_id = unboxed;
                    }
                }
                self.add(
                    ExpressionKind::Throw { value: value_id },
                    Type::Nothing,
                    span,
                )
            }
            Type::Nullable(inner) if self.is_throwable_type(Self::peel_references(inner)) => {
                self.errors.push(TypeError::NotAThrowable {
                    found,
                    nullable_throwable: true,
                    is_catch: false,
                    erased: false,
                    help: Some(
                        "check for 'null' or provide a non-null fallback with '?:' before throwing"
                            .to_string(),
                    ),
                    span: operand.span,
                });
                self.add(
                    ExpressionKind::Throw { value: value_id },
                    Type::Nothing,
                    span,
                )
            }
            _ => {
                self.errors.push(TypeError::NotAThrowable {
                    found,
                    nullable_throwable: false,
                    is_catch: false,
                    erased: false,
                    help: Some(
                        "only instances of 'Throwable' (from '/prism/core/exceptions') or its subclasses can be thrown"
                            .to_string(),
                    ),
                    span: operand.span,
                });
                self.add(
                    ExpressionKind::Throw { value: value_id },
                    Type::Nothing,
                    span,
                )
            }
        }
    }
}
