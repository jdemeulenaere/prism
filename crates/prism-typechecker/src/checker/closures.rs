//! Closure literals: a lambda checked against a function type, with its parameters, its
//! implicit `it`, its receiver and the scope its body is checked in.

use super::extensions::ContextSource;
use super::{Origin, TypeChecker, IMPLICIT_PARAMETER, THIS};
use crate::error::{MissingImplicitParameter, TypeError};
use crate::scope::Mutability;
use crate::types::{Type, TypeRelations};
use prism_ast::statement::Block;
use prism_ast::Span;
use prism_typed_tree::{ExpressionId, ExpressionKind, LocalKind, StatementId};

/// What the body of a closure is checked for, in [`TypeChecker::check_closure`].
#[derive(Debug, Clone, Copy)]
pub(super) enum ClosureReturn<'t> {
    /// The body is checked against the expected return type.
    Expected(&'t Type),
    /// The body's type is the closure's return type.
    Inferred,
    /// The body's type is the closure's return type, which solves a by-value type parameter of
    /// a generic call. Type arguments are borrow-free, so a borrowed result is copied out of
    /// its borrows, or rejected as a move out of a borrow (`E4017`), and the closure returns
    /// the referent (`generics`, "Type Arguments Are Borrow-Free").
    InferredReferent,
}

type InferredClosureReturn = (ExpressionId, Span, Option<Type>);

/// What [`TypeChecker::enter_closure`] saves and [`TypeChecker::exit_closure`] restores.
pub(super) struct EnclosingClosureContext {
    in_function: bool,
    loops: Vec<StatementId>,
    expected_return: Option<Type>,
    erased_return: Option<Type>,
    inferred_returns: Vec<InferredClosureReturn>,
    inferred_referent: bool,
    missing_implicit_parameter: Option<MissingImplicitParameter>,
}

impl TypeChecker {
    /// The type a lambda's parameter writes, if it writes one (D11 of `overloads`).
    pub(super) fn lambda_parameter_type(
        &self,
        parameter: &prism_ast::ClosureParameter,
    ) -> Option<Type> {
        parameter.ty.as_ref().map(|ty| self.lower_type(ty))
    }

    /// Checks the types the parameters `params` of a lambda write against `expected`, the
    /// types the function type it is checked against gives them (D11 of `overloads`): a
    /// written type must be the expected one, `E4002` at the type otherwise.
    fn check_written_parameter_types(
        &mut self,
        params: &[prism_ast::ClosureParameter],
        expected: &[Type],
    ) {
        for (parameter, expected) in params.iter().zip(expected) {
            let Some(written) = &parameter.ty else {
                continue;
            };
            self.check_annotation_names(written);
            let found = self.lower_type(written);
            if &found != expected && found != Type::Error && *expected != Type::Error {
                self.errors.push(TypeError::TypeMismatch {
                    expected: expected.clone(),
                    found,
                    span: written.span,
                    help: Some(format!(
                        "the function type this lambda is passed for gives '{}' the type '{}': write that type, or none",
                        parameter.name, expected
                    )),
                });
            }
        }
    }

    // Also ownership (a borrowed result is copied out) and compose (the closure's context).
    /// Checks the closure `{ params -> body }` against a function type with parameter types
    /// `exp_params` and, when known, return type `exp_ret`; without one the body's type is the
    /// closure's return type, or its referent for [`ClosureReturn::InferredReferent`]. A closure
    /// without a header (`has_header` false) expecting one parameter gets the implicit parameter
    /// `it` (D1 of `implicit-it`), decided here from the expected type alone.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn check_closure(
        &mut self,
        params: &[prism_ast::ClosureParameter],
        has_header: bool,
        body: &Block,
        is_compose: bool,
        receiver: bool,
        exp_params: &[Type],
        exp_ret: ClosureReturn,
        span: Span,
    ) -> ExpressionId {
        self.check_closure_with_form(
            params, has_header, body, is_compose, receiver, exp_params, exp_ret, None, None, span,
        )
        .0
    }

    /// Checks a closure against its written parameter and return types (`exp_params`, `exp_ret`),
    /// optionally compiling it directly in an erased generic calling form (`erased_params`,
    /// `erased_ret`) without allocating an adapter closure (D13 of `shared-function-values`).
    /// Returns `(closure_node, written_return_type)`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn check_closure_with_form(
        &mut self,
        params: &[prism_ast::ClosureParameter],
        has_header: bool,
        body: &Block,
        is_compose: bool,
        receiver: bool,
        exp_params: &[Type],
        exp_ret: ClosureReturn,
        erased_params: Option<&[Type]>,
        erased_ret: Option<&Type>,
        span: Span,
    ) -> (ExpressionId, Type) {
        // A lambda with a receiver binds `this` before its other parameters, which alone its
        // header declares and `it` stands for (D3 of `receiver-lambdas`).
        let others = if receiver && !exp_params.is_empty() {
            &exp_params[1..]
        } else {
            exp_params
        };
        let skipped = exp_params.len() - others.len();
        let implicit = !has_header && others.len() == 1;
        if !implicit && params.len() != others.len() {
            self.errors.push(TypeError::ClosureParameterCount {
                expected: others.to_vec(),
                declared: params.len(),
                has_header,
                span,
            });
            return (self.error_node(Vec::new(), span), Type::Error);
        }
        if !implicit {
            self.check_written_parameter_types(params, others);
        }

        // The implicit `it` and the receiver are declared at the closure's `{` (D5 of
        // `implicit-it`).
        let brace = Span::new(span.start, span.start + 1, span.line, span.column);
        let mut declared: Vec<(&str, Span, LocalKind)> = Vec::new();
        if skipped == 1 {
            declared.push((THIS, brace, LocalKind::ClosureReceiver));
        }
        declared.extend(if implicit {
            vec![(
                IMPLICIT_PARAMETER,
                brace,
                LocalKind::ImplicitClosureParameter,
            )]
        } else {
            params
                .iter()
                .map(|p| (p.name.as_str(), p.span, LocalKind::ClosureParameter))
                .collect()
        });
        let missing = if implicit {
            None
        } else if has_header {
            Some(MissingImplicitParameter::DeclaredParameters(
                params.iter().map(|p| p.name.clone()).collect(),
            ))
        } else {
            Some(MissingImplicitParameter::NoExpectedParameters {
                receiver: exp_params[..skipped].first().cloned(),
                function_type: None,
            })
        };
        let expected_return = match exp_ret {
            ClosureReturn::Expected(ret) => Some(ret),
            ClosureReturn::Inferred | ClosureReturn::InferredReferent => None,
        };
        let active_erased_return = match (expected_return, erased_ret) {
            (Some(exp), Some(erased)) if erased != exp && *erased != Type::Error => {
                Some(erased.clone())
            }
            _ => None,
        };
        let inferred_referent = matches!(exp_ret, ClosureReturn::InferredReferent);
        let prev = self.enter_closure(
            is_compose,
            expected_return.cloned(),
            active_erased_return.clone(),
            inferred_referent,
            missing,
            span,
        );
        let mut parameters = Vec::new();
        let mut compiled_params = Vec::with_capacity(exp_params.len());
        let mut prologue: Vec<(&str, Span, prism_typed_tree::LocalId, Type, Type, LocalKind)> =
            Vec::new();
        let mut receiver_context = None;
        for (index, ((name, parameter_span, kind), param_ty)) in
            declared.into_iter().zip(exp_params.iter()).enumerate()
        {
            let erased_param = erased_params
                .and_then(|eps| eps.get(index))
                .filter(|ep| *ep != param_ty && **ep != Type::Error);
            if let Some(erased_ty) = erased_param {
                let sym = self.bind_local(
                    &format!("{}#word", name),
                    erased_ty.clone(),
                    Mutability::Val,
                    kind,
                    parameter_span,
                );
                let local = Self::local_of(&sym).expect("a bound local");
                parameters.push(local);
                compiled_params.push(erased_ty.clone());
                prologue.push((
                    name,
                    parameter_span,
                    local,
                    erased_ty.clone(),
                    param_ty.clone(),
                    kind,
                ));
                continue;
            }
            let sym = self.bind_local(
                name,
                param_ty.clone(),
                Mutability::Val,
                kind,
                parameter_span,
            );
            let local = Self::local_of(&sym).expect("a bound local");
            parameters.push(local);
            compiled_params.push(param_ty.clone());
            // A lambda with a receiver is its body's context (D7 of `receiver-lambdas`).
            if kind == LocalKind::ClosureReceiver {
                receiver_context = Self::context_candidate(&sym, ContextSource::LambdaReceiver);
            }
            self.define_local(sym);
        }
        let mut prologue_statements = Vec::new();
        for (name, param_span, hidden_local, hidden_ty, written_ty, kind) in prologue {
            self.builder.use_local(hidden_local, param_span);
            let read = self.add(
                ExpressionKind::Local(hidden_local),
                hidden_ty.clone(),
                param_span,
            );
            let init = if super::generic_members::is_class_word(&written_ty)
                && hidden_ty == super::generic_members::nullable_any()
            {
                let moved = self.add(ExpressionKind::Move { place: read }, hidden_ty, param_span);
                self.add(
                    ExpressionKind::Coerce {
                        value: moved,
                        kind: prism_typed_tree::CoercionKind::Upcast,
                    },
                    written_ty.clone(),
                    param_span,
                )
            } else {
                self.read_from_form(read, &written_ty, true, param_span)
            };
            let sym = self.bind_local(
                name,
                written_ty,
                Mutability::Val,
                LocalKind::Let,
                param_span,
            );
            let local = Self::local_of(&sym).expect("a bound local");
            if kind == LocalKind::ClosureReceiver {
                receiver_context = Self::context_candidate(&sym, ContextSource::LambdaReceiver);
            }
            self.define_local(sym);
            prologue_statements.push(self.builder.add_statement(
                prism_typed_tree::StatementKind::Let {
                    local,
                    initializer: init,
                },
                param_span,
            ));
        }
        let outer_candidates = match receiver_context {
            Some(candidate) => Some(std::mem::replace(
                &mut self.context_candidates,
                vec![candidate],
            )),
            None => None,
        };

        // The body's value is what the closure returns.
        let body_id = self.with_origin(Origin::Return, |c| {
            c.with_consuming(true, |c| c.check_block(body, expected_return))
        });
        let body_id = match (exp_ret, &body.tail) {
            (ClosureReturn::InferredReferent, Some(tail))
                if matches!(self.ty(body_id), Type::Reference { .. }) =>
            {
                self.copy_result_out_of_borrow(body_id, tail)
            }
            _ => body_id,
        };
        let (mut body_id, written_ret, compiled_ret) = if expected_return.is_none() {
            let (body_id, written_ret, returns) =
                self.finish_inferred_closure_return_with_returns(body_id, body.span);
            if let Some(erased) = erased_ret.filter(|e| **e != written_ret && **e != Type::Error) {
                let convertible = written_ret != Type::Error
                    && (*erased != super::generic_members::nullable_any()
                        || written_ret == Type::Nothing
                        || self.types.has_word_form(&written_ret));
                if convertible {
                    for (ret_id, ret_span, _) in returns {
                        if let ExpressionKind::Return {
                            value: Some(val_id),
                        } = self.builder.body().expressions[ret_id].kind
                        {
                            if self.ty(val_id) != Type::Error && self.ty(val_id) != *erased {
                                let converted = self.convert_to_form(val_id, erased, ret_span);
                                self.builder.body_mut().expressions[ret_id].kind =
                                    ExpressionKind::Return {
                                        value: Some(converted),
                                    };
                            }
                        }
                    }
                    let converted = self.convert_to_form(body_id, erased, body.span);
                    (converted, written_ret, erased.clone())
                } else {
                    (body_id, written_ret.clone(), written_ret)
                }
            } else {
                (body_id, written_ret.clone(), written_ret)
            }
        } else {
            let written_ret = self.ty(body_id);
            if let Some(erased) = active_erased_return {
                if written_ret != Type::Error {
                    let converted = self.convert_to_form(body_id, &erased, body.span);
                    (converted, written_ret, erased)
                } else {
                    (body_id, written_ret, erased)
                }
            } else {
                (body_id, written_ret.clone(), written_ret)
            }
        };
        if !prologue_statements.is_empty() {
            let ty = self.ty(body_id);
            body_id = self.add(
                ExpressionKind::Block {
                    statements: prologue_statements,
                    tail: Some(body_id),
                    close_brace: body.close_brace,
                },
                ty,
                body.span,
            );
        }
        let captures = self.exit_closure(prev);
        if let Some(outer) = outer_candidates {
            self.context_candidates = outer;
        }
        let ty = Type::Fn {
            is_compose,
            receiver,
            params: compiled_params,
            ret: Box::new(compiled_ret),
        };
        let kind = ExpressionKind::Closure {
            parameters,
            body: body_id,
            is_compose,
            is_borrowing: false,
            is_part: false,
            captures,
            ownership_reason: None,
        };
        (self.add(kind, ty, span), written_ret)
    }

    /// Joins any `return@label` statements recorded inside an inferred-return closure with the
    /// closure body's tail type, coercing every returning expression (and a diverging body block)
    /// to the unified return type so typed-tree validation, MIR, and Cranelift always agree.
    pub(super) fn finish_inferred_closure_return(
        &mut self,
        body_id: ExpressionId,
        body_span: Span,
    ) -> (ExpressionId, Type) {
        let (body_id, ret_ty, _) =
            self.finish_inferred_closure_return_with_returns(body_id, body_span);
        (body_id, ret_ty)
    }

    fn finish_inferred_closure_return_with_returns(
        &mut self,
        mut body_id: ExpressionId,
        body_span: Span,
    ) -> (ExpressionId, Type, Vec<InferredClosureReturn>) {
        if self.inferred_closure_returns.is_empty() {
            let ret_ty = self.ty(body_id);
            return (body_id, ret_ty, Vec::new());
        }
        let returns = std::mem::take(&mut self.inferred_closure_returns);
        let mut joined: Option<Type> = None;
        for (ret_id, ret_span, override_ty) in &returns {
            let ret_id = *ret_id;
            let ret_span = *ret_span;
            let raw_ty = match self.builder.body().expressions[ret_id].kind {
                ExpressionKind::Return { value: Some(val) } => self.ty(val),
                ExpressionKind::Return { value: None } => Type::Unit,
                _ => continue,
            };
            let val_ty = if raw_ty == Type::Error {
                override_ty.clone().unwrap_or(Type::Error)
            } else {
                raw_ty
            };
            if val_ty == Type::Nothing {
                continue;
            }
            if val_ty == Type::Error {
                joined = Some(Type::Error);
                continue;
            }
            match &joined {
                None => joined = Some(val_ty),
                Some(current) if *current == Type::Error => {}
                Some(current) => match current.join_in(&val_ty, &self.types) {
                    Some(next) => joined = Some(next),
                    None => {
                        self.errors.push(TypeError::ReturnTypeMismatch {
                            expected: current.clone(),
                            found: val_ty,
                            span: ret_span,
                            help: None,
                        });
                        if let ExpressionKind::Return { value: Some(val) } =
                            self.builder.body().expressions[ret_id].kind
                        {
                            let wrapped = self.wrap_error(val);
                            self.builder.body_mut().expressions[ret_id].kind =
                                ExpressionKind::Return {
                                    value: Some(wrapped),
                                };
                        }
                    }
                },
            }
        }
        let body_ty = self.ty(body_id);
        if body_ty != Type::Nothing {
            if body_ty == Type::Error {
                joined = Some(Type::Error);
            } else {
                match &joined {
                    None => joined = Some(body_ty),
                    Some(current) if *current == Type::Error => {}
                    Some(current) => match current.join_in(&body_ty, &self.types) {
                        Some(next) => joined = Some(next),
                        None => {
                            self.errors.push(TypeError::ReturnTypeMismatch {
                                expected: current.clone(),
                                found: body_ty,
                                span: body_span,
                                help: None,
                            });
                            body_id = self.wrap_error(body_id);
                        }
                    },
                }
            }
        }
        let ret_ty = joined.unwrap_or(Type::Nothing);
        if ret_ty != Type::Error && ret_ty != Type::Nothing {
            for (ret_id, ret_span, _) in &returns {
                let ret_id = *ret_id;
                let ret_span = *ret_span;
                let value = match self.builder.body().expressions[ret_id].kind {
                    ExpressionKind::Return { value } => value,
                    _ => continue,
                };
                match value {
                    Some(val_id) => {
                        if self.ty(val_id) != Type::Error && self.ty(val_id) != ret_ty {
                            let coerced = self.coerce_to(val_id, &ret_ty);
                            self.builder.body_mut().expressions[ret_id].kind =
                                ExpressionKind::Return {
                                    value: Some(coerced),
                                };
                        }
                    }
                    None if ret_ty != Type::Unit
                        && Type::Unit.is_assignable_in(&ret_ty, &self.types) =>
                    {
                        let unit_id = self.add(
                            ExpressionKind::Block {
                                statements: Vec::new(),
                                tail: None,
                                close_brace: ret_span,
                            },
                            Type::Unit,
                            ret_span,
                        );
                        let coerced = self.coerce_to(unit_id, &ret_ty);
                        self.builder.body_mut().expressions[ret_id].kind = ExpressionKind::Return {
                            value: Some(coerced),
                        };
                    }
                    None => {}
                }
            }
            if self.ty(body_id) != Type::Error && self.ty(body_id) != ret_ty {
                body_id = self.coerce_to(body_id, &ret_ty);
            }
        }
        (body_id, ret_ty, returns)
    }

    /// Enters the body of a closure: a scope, a compose context, a fresh set of open loops (a
    /// jump cannot leave the closure for a loop around it), the expected return type, and why
    /// the closure has no implicit `it` (`None` when it has one). The builder records the
    /// closure's captures (D11 of `typed-tree`). Returns what [`Self::exit_closure`] restores.
    pub(super) fn enter_closure(
        &mut self,
        is_compose: bool,
        expected_return: Option<Type>,
        erased_return: Option<Type>,
        inferred_referent: bool,
        missing_implicit_parameter: Option<MissingImplicitParameter>,
        span: Span,
    ) -> EnclosingClosureContext {
        self.env.enter_scope();
        self.push_compose_context(is_compose);
        let saved = EnclosingClosureContext {
            in_function: std::mem::replace(&mut self.in_function, true),
            loops: std::mem::take(&mut self.builder.loops),
            expected_return: std::mem::replace(&mut self.current_expected_return, expected_return),
            erased_return: std::mem::replace(&mut self.closure_erased_return, erased_return),
            inferred_returns: std::mem::take(&mut self.inferred_closure_returns),
            inferred_referent: std::mem::replace(
                &mut self.inferred_closure_referent,
                inferred_referent,
            ),
            missing_implicit_parameter: std::mem::replace(
                &mut self.missing_implicit_parameter,
                missing_implicit_parameter,
            ),
        };
        // The label a `return@label` in the body names: the call this lambda is an argument of
        // recorded it (`label_lambda_arguments`).
        let label = self.lambda_labels.get(&span.start).cloned();
        self.builder.open_closure(label);
        // A lambda's body may run later, more than once or not at all (D7 of `smart-casts`).
        self.builder.flow.enter_lambda();
        saved
    }

    /// Leaves a closure body entered by [`Self::enter_closure`], returning its captures.
    pub(super) fn exit_closure(
        &mut self,
        saved: EnclosingClosureContext,
    ) -> Vec<prism_typed_tree::Capture> {
        self.builder.flow.exit_lambda();
        let captures = self.builder.close_closure();
        self.builder.loops = saved.loops;
        self.current_expected_return = saved.expected_return;
        self.closure_erased_return = saved.erased_return;
        self.inferred_closure_returns = saved.inferred_returns;
        self.inferred_closure_referent = saved.inferred_referent;
        self.missing_implicit_parameter = saved.missing_implicit_parameter;
        self.in_function = saved.in_function;
        self.pop_compose_context();
        self.env.exit_scope();
        captures
    }
}
