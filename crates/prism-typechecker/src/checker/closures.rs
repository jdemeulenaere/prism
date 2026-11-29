//! Closure literals: a lambda checked against a function type, with its parameters, its
//! implicit `it`, its receiver and the scope its body is checked in.

use super::extensions::ContextSource;
use super::{Origin, TypeChecker, IMPLICIT_PARAMETER, THIS};
use crate::error::{MissingImplicitParameter, TypeError};
use crate::scope::Mutability;
use crate::types::Type;
use prism_ast::statement::Block;
use prism_ast::Span;
use prism_typed_tree::{ExpressionId, ExpressionKind, LocalKind, ParameterKind, StatementId};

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

/// What [`TypeChecker::enter_closure`] saves and [`TypeChecker::exit_closure`] restores.
pub(super) struct EnclosingClosureContext {
    in_function: bool,
    loops: Vec<StatementId>,
    expected_return: Option<Type>,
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
    /// `exp_params`, whose kinds `exp_kinds` its parameters take, and, when known,
    /// return type `exp_ret`; without one the body's type is the closure's return type, or its
    /// referent for [`ClosureReturn::InferredReferent`]. A closure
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
        exp_kinds: &[ParameterKind],
        exp_ret: ClosureReturn,
        span: Span,
    ) -> ExpressionId {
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
            return self.error_node(Vec::new(), span);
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
        let prev = self.enter_closure(is_compose, expected_return.cloned(), missing, span);
        let mut parameters = Vec::new();
        let mut receiver_context = None;
        for (index, ((name, parameter_span, kind), param_ty)) in
            declared.into_iter().zip(exp_params.iter()).enumerate()
        {
            let sym = self.bind_local(
                name,
                param_ty.clone(),
                Mutability::Val,
                kind,
                parameter_span,
            );
            let local = Self::local_of(&sym).expect("a bound local");
            self.builder.body_mut().locals[local].parameter_kind =
                exp_kinds.get(index).copied().unwrap_or_default();
            parameters.push(local);
            // A lambda with a receiver is its body's context (D7 of `receiver-lambdas`).
            if kind == LocalKind::ClosureReceiver {
                receiver_context = Self::context_candidate(&sym, ContextSource::LambdaReceiver);
            }
            self.define_local(sym);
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
        let captures = self.exit_closure(prev);
        if let Some(outer) = outer_candidates {
            self.context_candidates = outer;
        }
        let ty = Type::Fn {
            is_compose,
            receiver,
            params: exp_params.to_vec(),
            kinds: (0..exp_params.len())
                .map(|index| exp_kinds.get(index).copied().unwrap_or_default())
                .collect(),
            ret: Box::new(self.ty(body_id)),
        };
        let kind = ExpressionKind::Closure {
            parameters,
            body: body_id,
            is_compose,
            is_borrowing: false,
            captures,
            ownership_reason: None,
        };
        self.add(kind, ty, span)
    }

    /// Enters the body of a closure: a scope, a compose context, a fresh set of open loops (a
    /// jump cannot leave the closure for a loop around it), the expected return type, and why
    /// the closure has no implicit `it` (`None` when it has one). The builder records the
    /// closure's captures (D11 of `typed-tree`). Returns what [`Self::exit_closure`] restores.
    pub(super) fn enter_closure(
        &mut self,
        is_compose: bool,
        expected_return: Option<Type>,
        missing_implicit_parameter: Option<MissingImplicitParameter>,
        span: Span,
    ) -> EnclosingClosureContext {
        self.env.enter_scope();
        self.push_compose_context(is_compose);
        let saved = EnclosingClosureContext {
            in_function: std::mem::replace(&mut self.in_function, true),
            loops: std::mem::take(&mut self.builder.loops),
            expected_return: std::mem::replace(&mut self.current_expected_return, expected_return),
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
        self.missing_implicit_parameter = saved.missing_implicit_parameter;
        self.in_function = saved.in_function;
        self.pop_compose_context();
        self.env.exit_scope();
        captures
    }
}
