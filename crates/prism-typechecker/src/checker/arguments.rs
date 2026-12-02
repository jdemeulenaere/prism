//! Call arguments: binding the arguments of a call to the parameters of its callee.
//!
//! [`TypeChecker::check_call_arguments_with`] binds positional and named arguments, defaults,
//! a trailing lambda and the elements of a `vararg` ([`VarargPlan`]). For a generic callee the
//! type arguments are inferred while its arguments are checked ([`GenericArguments`], D8 of
//! `generics`): in one pass, with closures deferred until the other arguments are known.

use super::closures::ClosureReturn;
use super::diagnostics::describe_parameter;
use super::ownership::{
    is_move_leaf, is_reference_parameter, referent_of_reference_parameter, Site,
};
use super::{Origin, TypeChecker};
use crate::error::TypeError;
use crate::inference::Unknowns;
use crate::types::{Type, TypeParameter};
use prism_ast::expr::{CallArg, Expr, ExprKind};
use prism_ast::{Span, TypeMarker};
use prism_typed_tree::{Argument, BuiltinFunction, Call, Callee, ExpressionId, ExpressionKind};
use std::collections::HashSet;

/// The help of a type argument that cannot be inferred (`E4013`, D8 of `generics`).
const TYPE_ARGUMENTS_HELP: &str =
    "write the type arguments, as in 'name<...>(...)', or annotate the expected type";

/// The arguments of a call normalized to its parameters (D8 of `typed-tree`).
pub(super) struct NormalizedArguments {
    /// One argument per parameter, in parameter order, with a default slot for each omitted one.
    pub(super) arguments: Vec<Argument>,
    /// The parameter indices of the written arguments, in source order.
    pub(super) evaluation_order: Vec<usize>,
}

/// The nodes of the arguments checked before a call was found not to match its callee.
pub(super) struct CheckedArguments(pub(super) Vec<ExpressionId>);

/// The declared signature of a generic callee (a function, extension, struct constructor or
/// payload variant), whose types mention its `type_parameters`.
pub(super) struct GenericSignature {
    /// How diagnostics name the callee ("function 'id'").
    pub(super) owner: String,
    pub(super) type_parameters: Vec<TypeParameter>,
    /// The declared parameter types.
    pub(super) params: Vec<Type>,
    /// The declared return type.
    pub(super) ret: Type,
    /// For an extension: its declared receiver type and the type it is called on.
    pub(super) receiver: Option<(Type, Type)>,
}

/// The state of the arguments of a generic call while its type arguments are inferred (D8 of
/// `generics`).
pub(super) struct GenericArguments<'a> {
    owner: String,
    type_parameters: Vec<TypeParameter>,
    params: Vec<Type>,
    unknowns: Unknowns,
    /// Whether the type arguments were written, so nothing is inferred.
    explicit: bool,
    /// Arguments inferred before the unknowns their parameter types mention were solved, to fit
    /// once they are.
    synthesized: Vec<SynthesizedArgument<'a>>,
    /// Closure arguments whose parameter types mention unsolved unknowns, checked last.
    deferred: Vec<(usize, &'a Expr)>,
    /// Whether the call passes elements to a vararg whose element type mentions a type
    /// parameter, which the help for an unsolved one then names.
    vararg_elements: bool,
}

/// An argument inferred before its parameter type was known (D8 of `generics`, step 4).
struct SynthesizedArgument<'a> {
    index: usize,
    expr: &'a Expr,
    found: ExpressionId,
    site: Site,
    /// Whether the argument is a place whose move check waits for the fit.
    deferred_move: bool,
}

/// Checks the written argument `value` of parameter `index` of a call, returning its node, or
/// `None` when the argument is deferred (a closure whose parameter types are not inferred yet).
pub(super) type ArgumentChecker<'a, 'b> =
    dyn FnMut(&mut TypeChecker, usize, &'a Expr) -> Option<ExpressionId> + 'b;

impl TypeChecker {
    /// Whether `expr` is an argument of an overloaded call already checked against its
    /// parameter type (D4 of `overloads`).
    pub(super) fn is_finished(&self, expr: &Expr) -> bool {
        !self.finished_arguments.is_empty()
            && self
                .finished_arguments
                .contains_key(&(expr as *const Expr as usize))
    }

    /// The node of the argument `expr` of an overloaded call that was checked against the
    /// parameter type every candidate gave it.
    pub(super) fn take_finished(&mut self, expr: &Expr) -> Option<ExpressionId> {
        if self.finished_arguments.is_empty() {
            return None;
        }
        self.finished_arguments
            .remove(&(expr as *const Expr as usize))
    }

    /// The node of the argument `value` of a call that will not be built, an error node's
    /// child: the one an overloaded call or an operator left for it, else the expression
    /// inferred.
    pub(super) fn abandoned_argument(&mut self, value: &Expr) -> ExpressionId {
        if let Some(node) = self.take_finished(value) {
            return node;
        }
        match self.take_preinferred(value) {
            Some((node, _)) => node,
            None => self.infer_expr(value),
        }
    }

    // Also ownership: a reference parameter borrows its argument, another consumes it.
    /// Checks a call argument (or a default value, which becomes one) against its parameter type.
    /// A by-value parameter consumes the argument. A reference parameter borrows it implicitly
    /// when it is not a reference already (D1 and D2 of `reference-access`): a place is borrowed
    /// where it lives and is not consumed, and anything else is evaluated into a consumed
    /// temporary. The argument is inferred rather than checked, because it may already be a
    /// reference (`greet(longest(&a, &b))`) or be a value to borrow.
    pub(super) fn check_argument(
        &mut self,
        expr: &Expr,
        param_ty: &Type,
        origin: Origin,
    ) -> ExpressionId {
        // An argument of an overloaded call that every candidate gave this type is checked
        // already (D4 of `overloads`).
        if let Some(node) = self.take_finished(expr) {
            return node;
        }
        if let Some((found, is_place)) = self.take_preinferred(expr) {
            let reference = is_reference_parameter(param_ty);
            let site = if reference {
                Site::Argument { is_place }
            } else {
                Site::Value
            };
            return self.with_origin(origin, |c| {
                c.fit(expr, found, param_ty, site, !reference && is_place)
            });
        }
        if !is_reference_parameter(param_ty) {
            return self.check_expr_at(expr, param_ty, origin);
        }
        let is_place = self.is_place(expr);
        // A generic call passed to a borrow infers its type arguments from the referent.
        let referent = referent_of_reference_parameter(param_ty);
        let found = self.with_origin(Origin::Value, |c| {
            // A closure lent to a borrowed function type takes its parameter types from it.
            if matches!(expr.kind, ExprKind::Closure { .. }) && matches!(referent, Type::Fn { .. })
            {
                return c.with_consuming(true, |c| c.check_expr(expr, &referent));
            }
            if is_place && lends_a_nullable(param_ty) {
                return c.infer_declared_read(expr);
            }
            c.with_consuming(!is_place, |c| c.infer_expr_expecting(expr, Some(&referent)))
        });
        self.with_origin(origin, |c| {
            c.fit(expr, found, param_ty, Site::Argument { is_place }, false)
        })
    }

    /// Checks a call argument against its written parameter type `param_ty` while compiling
    /// directly into the ABI calling form `erased_ty` when possible (D13 of
    /// `shared-function-values`).
    pub(super) fn check_argument_in_form(
        &mut self,
        expr: &Expr,
        param_ty: &Type,
        erased_ty: &Type,
        origin: Origin,
    ) -> ExpressionId {
        if param_ty == erased_ty || *param_ty == Type::Error || *erased_ty == Type::Error {
            return self.check_argument(expr, param_ty, origin);
        }
        if let Some(node) = self.take_finished(expr) {
            return self.convert_to_form(node, erased_ty, expr.span);
        }
        if let Some((found, is_place)) = self.take_preinferred(expr) {
            let reference = is_reference_parameter(param_ty);
            let site = if reference {
                Site::Argument { is_place }
            } else {
                Site::Value
            };
            let fitted = self.with_origin(origin, |c| {
                c.fit(expr, found, param_ty, site, !reference && is_place)
            });
            return self.convert_to_form(fitted, erased_ty, expr.span);
        }
        if is_reference_parameter(param_ty) {
            let node = self.check_argument(expr, param_ty, origin);
            return self.convert_to_form(node, erased_ty, expr.span);
        }
        self.check_expr_in_form(expr, param_ty, erased_ty, origin)
    }

    /// Checks the arguments of a call of the generic `signature`, inferring its type arguments
    /// (D8 of `generics`). Returns the normalized arguments and the type arguments.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn check_generic_call_arguments(
        &mut self,
        signature: &GenericSignature,
        type_arguments: &[prism_ast::types::Type],
        expected: Option<&Type>,
        param_names: &[String],
        defaults: &[Option<prism_ast::DefaultInputs>],
        vararg: Option<usize>,
        args: &[CallArg],
        span: Span,
    ) -> Result<(NormalizedArguments, Vec<Type>), CheckedArguments> {
        let plan = self.plan_vararg(vararg, param_names, args, span)?;
        // A call with `n` elements is checked as a call with `n` parameters of the element type
        // in the vararg's place (D4 of `vararg`), so the existing inference gives `T`.
        let expanded = GenericSignature {
            owner: signature.owner.clone(),
            type_parameters: signature.type_parameters.clone(),
            params: spread_parameters(
                plan,
                vararg,
                plan.expand(&signature.params, |list| vararg_element(list).clone()),
            ),
            ret: signature.ret.clone(),
            receiver: signature.receiver.clone(),
        };
        let names = plan.expand(param_names, Clone::clone);
        let defaults = plan.expand(defaults, |_| None);
        let mut state = self.start_generic_arguments(&expanded, type_arguments, expected);
        if let VarargPlan::Elements { index, .. } = plan {
            state.vararg_elements =
                vararg_element(&signature.params[index]).mentions_parameter_outside_functions();
        }
        let mut normalized = self.check_call_arguments_with(
            expanded.params.len(),
            &names,
            &defaults,
            plan,
            args,
            span,
            &mut |checker, index, value| checker.generic_argument(&mut state, index, value),
        )?;
        let (solution, fitted) = self.finish_generic_arguments(state, span);
        for (index, node) in fitted {
            normalized.arguments[index] = Argument::Written(node);
        }
        if let VarargPlan::Elements { index, .. } = plan {
            let element = vararg_element(&signature.params[index]).substitute(&solution);
            normalized = self.collapse_vararg(plan, normalized, element, span);
        }
        if let (VarargPlan::Spread, Some(index)) = (plan, vararg) {
            let element = vararg_element(&signature.params[index]).substitute(&solution);
            normalized = self.copy_spread(index, normalized, element);
        }
        Ok((normalized, solution))
    }

    /// Reports `E4004` for each spread argument of `args`, a call whose callee has no vararg
    /// parameter (D5 of `vararg`).
    pub(super) fn reject_spreads(&mut self, args: &[CallArg]) {
        self.bound_spreads.insert(args.as_ptr() as usize);
        for arg in args.iter().filter(|arg| arg.is_spread) {
            self.errors.push(TypeError::CallSignatureMismatch {
                message: "a spread '*' passes a list to a vararg parameter, which this callee does not have; reads through references are implicit, so write this argument without '*'".to_string(),
                span: arg.span,
            });
        }
    }

    /// Reports `E4020` for type arguments written for `owner`, which is not generic.
    pub(super) fn reject_type_arguments(
        &mut self,
        owner: &str,
        type_arguments: &[prism_ast::types::Type],
    ) {
        if let (Some(first), Some(last)) = (type_arguments.first(), type_arguments.last()) {
            self.errors.push(TypeError::WrongTypeArgumentCount {
                owner: owner.to_string(),
                expected: 0,
                found: type_arguments.len(),
                span: first.span.merge(last.span),
            });
        }
    }

    /// Starts inferring the type arguments of a call of `signature` (D8 of `generics`, steps 1
    /// to 3): the written type arguments, when their number is right, fix every unknown;
    /// otherwise the receiver and the expected type give exact solutions.
    pub(super) fn start_generic_arguments<'a>(
        &mut self,
        signature: &GenericSignature,
        type_arguments: &[prism_ast::types::Type],
        expected: Option<&Type>,
    ) -> GenericArguments<'a> {
        let count = signature.type_parameters.len();
        let mut unknowns = Unknowns::new(count);
        let mut explicit = false;
        if let (Some(first), Some(last)) = (type_arguments.first(), type_arguments.last()) {
            for argument in type_arguments {
                self.check_annotation_names(argument);
            }
            if type_arguments.len() != count {
                self.errors.push(TypeError::WrongTypeArgumentCount {
                    owner: signature.owner.clone(),
                    expected: count,
                    found: type_arguments.len(),
                    span: first.span.merge(last.span),
                });
            } else {
                explicit = true;
                for (index, argument) in type_arguments.iter().enumerate() {
                    let ty = self.lower_type(argument);
                    if ty.reference_outside_functions().is_some() {
                        self.errors.push(TypeError::BorrowInTypeArgument {
                            argument: ty.clone(),
                            owner: signature.owner.clone(),
                            span: argument.span,
                        });
                    }
                    unknowns.fix(index, ty);
                }
            }
        }
        if !explicit {
            if let Some((declared, reached)) = &signature.receiver {
                unknowns.match_exact(declared, reached);
            }
            if let Some(expected) = expected {
                unknowns.match_exact(&signature.ret, expected);
            }
        }
        GenericArguments {
            owner: signature.owner.clone(),
            type_parameters: signature.type_parameters.clone(),
            params: signature.params.clone(),
            unknowns,
            explicit,
            synthesized: Vec::new(),
            deferred: Vec::new(),
            vararg_elements: false,
        }
    }

    // Also ownership: the site of the argument and its deferred move.
    /// Checks the written argument `expr` of parameter `index` of a generic call (D8 of
    /// `generics`, step 4). When the parameter's declared type mentions an unknown with no exact
    /// solution, the argument is inferred and its type gives lower bounds; its fit waits for the
    /// solution. A closure passed for a function type mentioning such an unknown is deferred.
    /// Any other argument is checked against its parameter type now.
    pub(super) fn generic_argument<'a>(
        &mut self,
        state: &mut GenericArguments<'a>,
        index: usize,
        expr: &'a Expr,
    ) -> Option<ExpressionId> {
        let declared = state.params[index].clone();
        if !state.unknowns.mentions_inexact(&declared) || self.is_finished(expr) {
            let partial = state.unknowns.partial_in(&self.types);
            let ty = declared.substitute(&partial);
            if super::generic_members::is_generic_function_position(&declared) {
                let erased = super::generic_members::erased_member_type(&declared, &partial);
                return Some(self.check_argument_in_form(expr, &ty, &erased, Origin::Argument));
            }
            return Some(self.check_argument(expr, &ty, Origin::Argument));
        }
        if matches!(expr.kind, ExprKind::Closure { .. })
            && closure_signature(&declared).is_some()
            && !self.is_preinferred(expr)
        {
            state.deferred.push((index, expr));
            return None;
        }
        let preinferred = self.take_preinferred(expr);
        let (found, site, deferred_move) = if let Some((found, is_place)) = preinferred {
            if is_reference_parameter(&declared) {
                (found, Site::Argument { is_place }, false)
            } else {
                (found, Site::Value, is_place)
            }
        } else if is_reference_parameter(&declared) {
            let is_place = self.is_place(expr);
            let found = self.with_origin(Origin::Value, |c| {
                if is_place && lends_a_nullable(&declared) {
                    return c.infer_declared_read(expr);
                }
                c.with_consuming(!is_place, |c| c.infer_expr(expr))
            });
            (found, Site::Argument { is_place }, false)
        } else {
            let deferred_move = is_move_leaf(expr);
            let found = self.with_origin(Origin::Value, |c| {
                c.with_consuming(!deferred_move, |c| c.infer_expr(expr))
            });
            (found, Site::Value, deferred_move)
        };
        let found_ty = self.ty(found);
        // An argument converting to its embedded field solves through the field's type (D7 of
        // `library-state`).
        let matched_ty = self.embedded_found_for_pattern(&declared, &found_ty);
        // A subclass given for a generic class solves through its supertype's arguments.
        let matched_ty = self.supertype_found_for_pattern(&declared, &matched_ty);
        state
            .unknowns
            .match_lower(&declared, &matched_ty, expr.span);
        state.synthesized.push(SynthesizedArgument {
            index,
            expr,
            found,
            site,
            deferred_move,
        });
        Some(found)
    }

    // Also ownership: the `Copy` and `Clone` bounds of type parameters.
    /// Finishes the arguments of a generic call (D8 of `generics`, steps 5 to 8): checks the
    /// deferred closures, solves the unknowns, reports those left unsolved (`E4013`), borrows
    /// in the solution (`E4022`) and unsatisfied bounds (`E4021`), and fits each synthesized
    /// argument to its parameter type. Returns the type arguments and the final node of every
    /// argument that was deferred or synthesized, by parameter index.
    pub(super) fn finish_generic_arguments(
        &mut self,
        mut state: GenericArguments,
        span: Span,
    ) -> (Vec<Type>, Vec<(usize, ExpressionId)>) {
        let mut fitted = Vec::new();
        let mut direct_erased_deferred: Vec<(usize, ExpressionId, &Expr, Type)> = Vec::new();
        let deferred = std::mem::take(&mut state.deferred);
        for (index, expr) in deferred {
            let declared = state.params[index].clone();
            let (node, written_erased) = self.check_deferred_closure(&mut state, &declared, expr);
            if let Some(written_ty) = written_erased {
                direct_erased_deferred.push((index, node, expr, written_ty));
            } else {
                state.synthesized.push(SynthesizedArgument {
                    index,
                    expr,
                    found: node,
                    site: Site::Value,
                    deferred_move: false,
                });
            }
        }
        let (solution, unsolved, _) = state.unknowns.solve_in(&self.types);
        if let Some(unsolved) = unsolved {
            let parameter = &state.type_parameters[unsolved.index];
            // A vararg's element type is most often written as the call's type argument, as in
            // `listOf<Int>()`.
            let help = if state.vararg_elements && state.owner.starts_with('\'') {
                format!(
                    "write the element type, as in {}<Int>()', or annotate the expected type",
                    state.owner.trim_end_matches('\'')
                )
            } else if state.vararg_elements {
                "write the element type as a type argument, or annotate the expected type"
                    .to_string()
            } else {
                TYPE_ARGUMENTS_HELP.to_string()
            };
            self.errors.push(TypeError::CannotInferType {
                help: Some(help),
                message: format!(
                    "cannot infer the type argument '{}' of {}",
                    parameter.name, state.owner
                ),
                span,
            });
        }
        if !state.explicit {
            for argument in &solution {
                if argument.reference_outside_functions().is_some() {
                    self.errors.push(TypeError::BorrowInTypeArgument {
                        argument: argument.clone(),
                        owner: state.owner.clone(),
                        span,
                    });
                }
            }
        }
        for (parameter, argument) in state.type_parameters.iter().zip(&solution) {
            let satisfied = match parameter.bound {
                None => true,
                Some(TypeMarker::Copy) => self.is_copy(argument),
                Some(TypeMarker::Clone) => self.is_clone(argument),
            };
            if let (false, Some(bound)) = (satisfied, parameter.bound) {
                self.errors.push(TypeError::UnsatisfiedBound {
                    argument: argument.clone(),
                    parameter: parameter.name.clone(),
                    bound,
                    owner: state.owner.clone(),
                    span,
                });
            }
            // A word parameter takes only values with a word form (D4 of `generic-classes`),
            // checked against the signature alone.
            if parameter.is_word
                && !parameter.is_class_parameter()
                && *argument != Type::Error
                && *argument != Type::Nothing
                && !self.types.has_word_form(argument)
                && !matches!(argument, Type::Nullable(inner) if **inner == Type::Nothing)
            {
                self.errors.push(TypeError::TypeArgumentNotAnObject {
                    argument: argument.clone(),
                    owner: state.owner.clone(),
                    help: Some(super::type_arguments::not_an_object_help(argument)),
                    span,
                });
                continue;
            }
            // A type bound, with the arguments substituted (D6 of `generic-classes`).
            if let Some(bound) = &parameter.upper_bound {
                let bound = bound.substitute(&solution);
                if *argument != Type::Error
                    && !crate::types::TypeRelations::is_assignable_in(argument, &bound, &self.types)
                {
                    let help = self.bound_help(argument, &bound);
                    self.errors.push(TypeError::UnsatisfiedTypeBound {
                        argument: argument.clone(),
                        parameter: parameter.name.clone(),
                        bound,
                        owner: state.owner.clone(),
                        help,
                        span,
                    });
                }
            }
        }
        for (index, node, expr, written_ty) in direct_erased_deferred {
            let expected = state.params[index].substitute(&solution);
            if written_ty != Type::Error
                && expected != Type::Error
                && matches!(
                    self.coerce(&written_ty, &expected, Site::Value),
                    super::ownership::Coercion::NoFit
                )
            {
                self.with_origin(Origin::Argument, |c| {
                    c.report_mismatch(&expected, written_ty, expr.span);
                });
            }
            fitted.push((index, node));
        }
        for argument in std::mem::take(&mut state.synthesized) {
            let expected = state.params[argument.index].substitute(&solution);
            let node = self.with_origin(Origin::Argument, |c| {
                c.fit(
                    argument.expr,
                    argument.found,
                    &expected,
                    argument.site,
                    argument.deferred_move,
                )
            });
            fitted.push((argument.index, node));
        }
        (solution, fitted)
    }

    /// Checks the closure `expr`, passed for a parameter of declared type `declared`, after the
    /// other arguments (D8 of `generics`, step 6): its parameters take their solved types, and a
    /// return type mentioning an unknown without an exact solution is inferred from the body,
    /// giving it a lower bound. When `declared` is a generic-class function position (D13 of
    /// `shared-function-values`), compiles the lambda directly in its erased calling form and
    /// returns `Some(written_fn_type)` alongside the erased node.
    fn check_deferred_closure(
        &mut self,
        state: &mut GenericArguments,
        declared: &Type,
        expr: &Expr,
    ) -> (ExpressionId, Option<Type>) {
        let (is_compose, receiver, params, ret) =
            closure_signature(declared).expect("deferred closures have a function type");
        let ExprKind::Closure {
            params: written,
            arrow,
            body,
        } = &expr.kind
        else {
            unreachable!("only closure literals are deferred")
        };
        if let Some(unsolved) = params.iter().find(|p| state.unknowns.mentions_unsolved(p)) {
            self.errors.push(TypeError::CannotInferType {
                help: Some(TYPE_ARGUMENTS_HELP.to_string()),
                message: format!(
                    "cannot infer the type '{}' of a parameter of this closure, passed to {}",
                    unsolved, state.owner
                ),
                span: expr.span,
            });
            return (self.error_node(Vec::new(), expr.span), None);
        }
        let partial = state.unknowns.partial_in(&self.types);
        let substituted_params: Vec<Type> = params.iter().map(|p| p.substitute(&partial)).collect();
        let infer_return = state.unknowns.mentions_inexact(&ret);
        let expected_return = (!infer_return).then(|| ret.substitute(&partial));
        let closure_return = match &expected_return {
            Some(ret) => ClosureReturn::Expected(ret),
            // A by-value type parameter takes the referent of a borrowed result, as `match_lower`
            // takes the referent of a borrowed argument.
            None if matches!(ret, Type::Parameter(_)) => ClosureReturn::InferredReferent,
            None => ClosureReturn::Inferred,
        };
        if super::generic_members::is_generic_function_position(declared) {
            let nullable = matches!(declared, Type::Nullable(_));
            let erased_params: Vec<Type> = params
                .iter()
                .map(|p| super::generic_members::erased_member_type(p, &partial))
                .collect();
            let erased_ret = super::generic_members::has_erased_position(&ret)
                .then(|| super::generic_members::erased_member_type(&ret, &partial));
            let (node, written_ret) = self.counted(expr, |c| {
                if expr.is_composable_lambda() && !is_compose {
                    let (closure, written_ret) = c.check_closure_with_form(
                        written,
                        arrow.is_some(),
                        body,
                        true,
                        receiver,
                        &substituted_params,
                        closure_return,
                        None,
                        None,
                        expr.span,
                    );
                    let found = c.ty(closure);
                    let expected_fn = Type::Fn {
                        is_compose,
                        receiver,
                        params: substituted_params.clone(),
                        ret: Box::new(
                            expected_return
                                .clone()
                                .unwrap_or_else(|| written_ret.clone()),
                        ),
                    };
                    c.with_origin(Origin::Argument, |c| {
                        c.report_mismatch(&expected_fn, found, expr.span);
                    });
                    return (c.wrap_error(closure), Type::Error);
                }
                let (closure, written_ret) = c.check_closure_with_form(
                    written,
                    arrow.is_some(),
                    body,
                    is_compose,
                    receiver,
                    &substituted_params,
                    closure_return,
                    Some(&erased_params),
                    erased_ret.as_ref(),
                    expr.span,
                );
                let node = if nullable && c.ty(closure) != Type::Error {
                    let target = c.ty(closure).nullable();
                    c.coerce_to(closure, &target)
                } else {
                    closure
                };
                (node, written_ret)
            });
            if infer_return && written_ret != Type::Error {
                let found = self.supertype_found_for_pattern(&ret, &written_ret);
                state.unknowns.match_lower(&ret, &found, expr.span);
            }
            let written_fn_ty = if written_ret == Type::Error {
                Type::Error
            } else {
                Type::Fn {
                    is_compose,
                    receiver,
                    params: substituted_params,
                    ret: Box::new(written_ret),
                }
            };
            return (node, Some(written_fn_ty));
        }
        let node = self.counted(expr, |c| {
            c.check_closure(
                written,
                arrow.is_some(),
                body,
                is_compose,
                receiver,
                &substituted_params,
                closure_return,
                expr.span,
            )
        });
        if infer_return {
            if let Type::Fn { ret: found, .. } = self.ty(node) {
                // A result of a subtype solves through its supertype's arguments, as an
                // argument does (`flatMap { listOf(...) }` for a `(T) -> Iterable<R>`).
                let found = self.supertype_found_for_pattern(&ret, &found);
                state.unknowns.match_lower(&ret, &found, expr.span);
            }
        }
        (node, None)
    }

    /// Checks the arguments of a call against the parameters of a function, positional, named
    /// or omitted for a parameter with a default. `param_names` and `defaults` are empty when
    /// the callee is not a declared function (a function-typed value), which allows neither.
    ///
    /// Returns the arguments in parameter order with a default slot for each omitted one, and
    /// the parameter indices of the written arguments in source order (D8 of `typed-tree`); or,
    /// when the arguments do not match the parameters (`E4004`), the nodes of those checked.
    pub(super) fn check_call_arguments(
        &mut self,
        params: &[Type],
        param_names: &[String],
        defaults: &[Option<prism_ast::DefaultInputs>],
        vararg: Option<usize>,
        args: &[CallArg],
        span: Span,
    ) -> Result<NormalizedArguments, CheckedArguments> {
        self.check_call_arguments_in_form(params, None, param_names, defaults, vararg, args, span)
    }

    /// [`Self::check_call_arguments`], optionally compiling arguments directly into their erased
    /// ABI calling forms `erased_params` (D13 of `shared-function-values`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn check_call_arguments_in_form(
        &mut self,
        params: &[Type],
        erased_params: Option<&[Type]>,
        param_names: &[String],
        defaults: &[Option<prism_ast::DefaultInputs>],
        vararg: Option<usize>,
        args: &[CallArg],
        span: Span,
    ) -> Result<NormalizedArguments, CheckedArguments> {
        let plan = self.plan_vararg(vararg, param_names, args, span)?;
        let expanded = spread_parameters(
            plan,
            vararg,
            plan.expand(params, |list| vararg_element(list).clone()),
        );
        let expanded_erased = erased_params.map(|erased| {
            spread_parameters(
                plan,
                vararg,
                plan.expand(erased, |list| vararg_element(list).clone()),
            )
        });
        let names = plan.expand(param_names, Clone::clone);
        let defaults = plan.expand(defaults, |_| None);
        let normalized = self.check_call_arguments_with(
            expanded.len(),
            &names,
            &defaults,
            plan,
            args,
            span,
            &mut |checker, index, value| {
                if let Some(erased) = expanded_erased.as_ref().and_then(|e| e.get(index)) {
                    Some(checker.check_argument_in_form(
                        value,
                        &expanded[index],
                        erased,
                        Origin::Argument,
                    ))
                } else {
                    Some(checker.check_argument(value, &expanded[index], Origin::Argument))
                }
            },
        )?;
        Ok(match plan {
            VarargPlan::Elements { index, .. } => {
                let element = vararg_element(&params[index]).clone();
                self.collapse_vararg(plan, normalized, element, span)
            }
            VarargPlan::Spread => match vararg {
                Some(index) => {
                    let element = vararg_element(&params[index]).clone();
                    self.copy_spread(index, normalized, element)
                }
                None => normalized,
            },
            _ => normalized,
        })
    }

    /// Decides how the arguments `args` of a call fill its vararg parameter `vararg`, if the
    /// callee has one (D3 to D6 of `vararg`): as a spread binding the whole list, or as the
    /// positional arguments from the vararg's position on. Reports `E4004` for a trailing
    /// lambda that would be an element, a named vararg argument that is not a spread, a
    /// spread mixed with elements or another spread, a spread for another parameter, and a
    /// named argument between two elements.
    fn plan_vararg(
        &mut self,
        vararg: Option<usize>,
        param_names: &[String],
        args: &[CallArg],
        span: Span,
    ) -> Result<VarargPlan, CheckedArguments> {
        let Some(index) = vararg else {
            return Ok(VarargPlan::None);
        };
        let name = param_names.get(index).map_or("", String::as_str);
        let mut problems = Vec::new();
        if let Some(lambda) = args
            .last()
            .filter(|arg| arg.is_trailing_lambda && index + 1 == param_names.len())
        {
            problems.push((
                format!(
                    "a trailing lambda cannot be an element of the vararg parameter '{}': a vararg's elements are passed inside the parentheses",
                    name
                ),
                lambda.span,
            ));
        }
        // Positional arguments from the vararg's position on are its elements (D3); a named
        // argument written after one of them splits them.
        let mut positional = 0;
        let mut spreads = 0;
        let mut elements = 0;
        let mut named_after_element = false;
        let mut split_element = None;
        for arg in args.iter().filter(|arg| !arg.is_trailing_lambda) {
            let in_vararg = match &arg.name {
                Some(arg_name) => arg_name == name,
                None => positional >= index,
            };
            match &arg.name {
                Some(_) => {
                    if in_vararg && !arg.is_spread {
                        problems.push((
                            format!(
                                "a named argument for the vararg parameter '{}' passes a whole list as a spread, as in '{} = *listOf(...)'",
                                name, name
                            ),
                            arg.span,
                        ));
                    }
                    named_after_element |= spreads + elements > 0;
                }
                None => {
                    if in_vararg && named_after_element && split_element.is_none() {
                        split_element = Some(arg.span);
                    }
                    positional += 1;
                }
            }
            if arg.is_spread && in_vararg {
                spreads += 1;
            } else if arg.is_spread {
                problems.push((
                    format!(
                        "a spread '*' passes a list to a vararg parameter, here only to '{}'; reads through references are implicit, so write this argument without '*'",
                        name
                    ),
                    arg.span,
                ));
            } else if in_vararg && arg.name.is_none() {
                elements += 1;
            }
        }
        if spreads > 1 || (spreads == 1 && elements > 0) {
            problems.push((
                format!(
                    "a spread is the only argument of the vararg parameter '{}': mixing elements and spreads is not supported, so build one list and spread it",
                    name
                ),
                span,
            ));
        }
        if let Some(element) = split_element {
            problems.push((
                format!(
                    "the elements of the vararg parameter '{}' must be written together, without a named argument between them",
                    name
                ),
                element,
            ));
        }
        if !problems.is_empty() {
            self.bound_spreads.insert(args.as_ptr() as usize);
            for (message, span) in problems {
                self.errors
                    .push(TypeError::CallSignatureMismatch { message, span });
            }
            return Err(CheckedArguments(Vec::new()));
        }
        Ok(if spreads == 1 {
            VarargPlan::Spread
        } else {
            VarargPlan::Elements {
                index,
                count: elements,
            }
        })
    }

    /// Replaces the vararg's list argument `index..index + count` of `normalized`, the
    /// elements bound to the expanded parameters, by one built-in list construction of them
    /// (D13 of `vararg`), evaluated at its first element's position, or, with no element, after
    /// the written arguments before it.
    fn collapse_vararg(
        &mut self,
        plan: VarargPlan,
        normalized: NormalizedArguments,
        element: Type,
        span: Span,
    ) -> NormalizedArguments {
        let VarargPlan::Elements { index, count } = plan else {
            return normalized;
        };
        let NormalizedArguments {
            mut arguments,
            evaluation_order,
        } = normalized;
        let elements: Vec<Argument> = arguments.drain(index..index + count).collect();
        let element_span = elements
            .iter()
            .filter_map(|argument| match argument {
                Argument::Written(node) => Some(self.builder.span_of(*node)),
                Argument::Default(_) => None,
            })
            .reduce(Span::merge)
            .unwrap_or(span);
        let node = self.vararg_list(elements, element, element_span);
        arguments.insert(index, Argument::Written(node));
        let mut order = Vec::with_capacity(evaluation_order.len() + 1);
        let mut placed = false;
        for expanded in evaluation_order {
            if expanded < index {
                order.push(expanded);
            } else if expanded < index + count {
                if !placed {
                    order.push(index);
                    placed = true;
                }
            } else {
                order.push(expanded + 1 - count);
            }
        }
        if !placed {
            let position = order
                .iter()
                .rposition(|&argument| argument < index)
                .map_or(0, |last| last + 1);
            order.insert(position, index);
        }
        NormalizedArguments {
            arguments,
            evaluation_order: order,
        }
    }

    /// The list a vararg's `elements` make (D12 of `kotlin-collections`): a call of the built-in
    /// `varargList`, whose arguments are the elements' words, in order, and whose value is a
    /// `List<element>` the library builds over them (an `ArrayList`, or the empty list).
    pub(super) fn vararg_list(
        &mut self,
        elements: Vec<Argument>,
        element: Type,
        span: Span,
    ) -> ExpressionId {
        let count = elements.len();
        let elements = elements
            .into_iter()
            .map(|argument| match argument {
                Argument::Written(node) => Argument::Written(self.word_of(node)),
                other => other,
            })
            .collect();
        let word = Type::Nullable(Box::new(Type::Any));
        let names: Vec<String> = (1..=count).map(|i| format!("e{}", i)).collect();
        let construction = Call {
            callee: Callee::Builtin(BuiltinFunction::VarargList),
            arguments: elements,
            parameters: parameter_list(&names, &vec![word; count]),
            inline_parameters: prism_typed_tree::InlineParameters::NONE,
            type_arguments: vec![element.clone()],
            evaluation_order: (0..count).collect(),
            has_receiver: false,
            has_context: false,
            is_compose: false,
            operator: None,
            keeps: Vec::new(),
        };
        self.add(
            ExpressionKind::Call(construction),
            Type::list_of(element),
            span,
        )
    }

    /// The copy of a spread argument `collection` a vararg of `element` passes (D12 of
    /// `kotlin-collections`): a call of the built-in `varargSpread`, a new `List<element>`.
    pub(super) fn vararg_spread(
        &mut self,
        collection: ExpressionId,
        element: Type,
        span: Span,
    ) -> ExpressionId {
        // Given as a `Collection<element>`, whichever form of the call checked it.
        let collection_type = Type::Interface {
            id: prism_typed_tree::NominalId::new("prism/collections/collection", "Collection"),
            arguments: vec![element.clone()],
        };
        let collection = self.coerce_to(collection, &collection_type);
        let construction = Call {
            callee: Callee::Builtin(BuiltinFunction::VarargSpread),
            arguments: vec![Argument::Written(collection)],
            parameters: parameter_list(&["elements".to_string()], &[collection_type]),
            inline_parameters: prism_typed_tree::InlineParameters::NONE,
            type_arguments: vec![element.clone()],
            evaluation_order: vec![0],
            has_receiver: false,
            has_context: false,
            is_compose: false,
            operator: None,
            keeps: Vec::new(),
        };
        self.add(
            ExpressionKind::Call(construction),
            Type::list_of(element),
            span,
        )
    }

    /// `normalized` with the spread argument of the vararg parameter `index` replaced by its
    /// copy, a new `List<element>` (D12 of `kotlin-collections`).
    fn copy_spread(
        &mut self,
        index: usize,
        mut normalized: NormalizedArguments,
        element: Type,
    ) -> NormalizedArguments {
        if let Some(Argument::Written(node)) = normalized.arguments.get(index).cloned() {
            let span = self.builder.span_of(node);
            let copy = self.vararg_spread(node, element, span);
            normalized.arguments[index] = Argument::Written(copy);
        }
        normalized
    }

    /// [`Self::check_call_arguments`] for a callee with `n_params` parameters, where `check`
    /// checks the argument for parameter `index`, in source order. `check` may defer an
    /// argument by returning `None`, leaving its slot `Argument::Default` for the caller to fill.
    /// A spread argument is accepted only under the `Spread` plan, which placed it (D5 of
    /// `vararg`).
    #[allow(clippy::too_many_arguments)]
    fn check_call_arguments_with<'a>(
        &mut self,
        n_params: usize,
        param_names: &[String],
        defaults: &[Option<prism_ast::DefaultInputs>],
        plan: VarargPlan,
        args: &'a [CallArg],
        span: Span,
        check: &mut ArgumentChecker<'a, '_>,
    ) -> Result<NormalizedArguments, CheckedArguments> {
        let vararg_elements = matches!(plan, VarargPlan::Elements { .. });
        if args.iter().any(|arg| arg.is_spread) {
            self.bound_spreads.insert(args.as_ptr() as usize);
            if !plan.accepts_spread() {
                self.reject_spreads(args);
                return Err(CheckedArguments(Vec::new()));
            }
        }
        let min_args = if defaults.len() == n_params {
            defaults.iter().filter(|d| d.is_none()).count()
        } else {
            n_params
        };

        let has_named_args = args.iter().any(|a| a.name.is_some());
        let mut arguments: Vec<Argument> = (0..n_params)
            .map(|index| {
                let inputs = defaults.get(index).copied().flatten();
                Argument::Default(inputs.unwrap_or(prism_ast::DefaultInputs::ALL))
            })
            .collect();
        let mut evaluation_order = Vec::new();
        let mut checked = Vec::new();
        // A trailing lambda binds to the last parameter, so positional binding gives the same
        // parameters only when it is the argument for that parameter (`f(1) { }` of `f(a, b)`).
        let trailing_lambda_in_order = args
            .last()
            .is_none_or(|last| !last.is_trailing_lambda || args.len() == n_params);
        // The elements of a vararg fill as many parameters as they are, so a call missing a
        // later parameter names it rather than counting arguments.
        let names_missing = vararg_elements && args.len() < min_args;

        if !has_named_args && trailing_lambda_in_order && !names_missing {
            if args.len() < min_args || args.len() > n_params {
                let msg = if min_args == n_params {
                    format!(
                        "function expected {} arguments, found {}",
                        n_params,
                        args.len()
                    )
                } else {
                    format!(
                        "function expected between {} and {} arguments, found {}",
                        min_args,
                        n_params,
                        args.len()
                    )
                };
                self.errors
                    .push(TypeError::CallSignatureMismatch { message: msg, span });
                return Err(CheckedArguments(Vec::new()));
            }
            // Positional arguments fill the first parameters, so a parameter without a default
            // after a defaulted one may still be missing (`f(1)` of `f(a: Int = 0, b: Int)`).
            if let Some(missing) = (args.len()..n_params)
                .find(|&index| defaults.get(index).is_some_and(|default| default.is_none()))
            {
                self.errors.push(TypeError::CallSignatureMismatch {
                    message: format!(
                        "missing required argument {}",
                        describe_parameter(param_names, missing)
                    ),
                    span,
                });
                return Err(CheckedArguments(Vec::new()));
            }

            for (index, arg) in args.iter().enumerate() {
                if let Some(value) = check(self, index, &arg.value) {
                    arguments[index] = Argument::Written(value);
                }
                evaluation_order.push(index);
            }
            return Ok(NormalizedArguments {
                arguments,
                evaluation_order,
            });
        }

        let mut failed = false;
        let mut param_assigned = vec![false; n_params];
        let mut seen_names = HashSet::new();
        let mut positional_idx = 0;

        for arg in args {
            if arg.is_trailing_lambda {
                let Some(last) = n_params.checked_sub(1) else {
                    self.errors.push(TypeError::CallSignatureMismatch {
                        message:
                            "function takes no parameters, so it cannot take a trailing lambda"
                                .to_string(),
                        span: arg.span,
                    });
                    failed = true;
                    continue;
                };
                if param_assigned[last] {
                    let given = match param_names.get(last) {
                        Some(name) if seen_names.contains(name) => "by name",
                        _ => "a positional argument",
                    };
                    self.errors.push(TypeError::CallSignatureMismatch {
                        message: format!(
                            "the trailing lambda is passed to {}, the last parameter, which is already given {}",
                            describe_parameter(param_names, last),
                            given
                        ),
                        span: arg.span,
                    });
                    failed = true;
                    continue;
                }
                param_assigned[last] = true;
                if let Some(value) = check(self, last, &arg.value) {
                    arguments[last] = Argument::Written(value);
                    checked.push(value);
                }
                evaluation_order.push(last);
            } else if let Some(arg_name) = &arg.name {
                if !seen_names.insert(arg_name.clone()) {
                    self.errors.push(TypeError::CallSignatureMismatch {
                        message: format!("duplicate argument '{}' provided", arg_name),
                        span: arg.span,
                    });
                    failed = true;
                    continue;
                }
                if let Some(pos) = param_names.iter().position(|pn| pn == arg_name) {
                    if param_assigned[pos] {
                        self.errors.push(TypeError::CallSignatureMismatch {
                            message: format!(
                                "parameter '{}' is already given a positional argument",
                                arg_name
                            ),
                            span: arg.span,
                        });
                        failed = true;
                    }
                    param_assigned[pos] = true;
                    if let Some(value) = check(self, pos, &arg.value) {
                        arguments[pos] = Argument::Written(value);
                        checked.push(value);
                    }
                    evaluation_order.push(pos);
                } else {
                    self.errors.push(TypeError::CallSignatureMismatch {
                        message: format!("unknown parameter '{}'", arg_name),
                        span: arg.span,
                    });
                    failed = true;
                }
            } else if positional_idx < n_params {
                if param_assigned[positional_idx] {
                    self.errors.push(TypeError::CallSignatureMismatch {
                        message: format!(
                            "positional argument assigns parameter '{}', which is already given by name",
                            param_names
                                .get(positional_idx)
                                .map(String::as_str)
                                .unwrap_or("parameter")
                        ),
                        span: arg.span,
                    });
                    failed = true;
                }
                param_assigned[positional_idx] = true;
                if let Some(value) = check(self, positional_idx, &arg.value) {
                    arguments[positional_idx] = Argument::Written(value);
                    checked.push(value);
                }
                evaluation_order.push(positional_idx);
                positional_idx += 1;
            } else {
                self.errors.push(TypeError::CallSignatureMismatch {
                    message: format!(
                        "too many positional arguments (expected at most {})",
                        n_params
                    ),
                    span: arg.span,
                });
                failed = true;
            }
        }

        for (i, &assigned) in param_assigned.iter().enumerate().take(n_params) {
            let has_def = defaults.get(i).is_some_and(Option::is_some);
            if !has_def && !assigned {
                let p_name = param_names
                    .get(i)
                    .map(|s| s.as_str())
                    .unwrap_or("parameter");
                self.errors.push(TypeError::CallSignatureMismatch {
                    message: format!("missing required argument '{}'", p_name),
                    span,
                });
                failed = true;
            }
        }
        if failed {
            return Err(CheckedArguments(checked));
        }
        Ok(NormalizedArguments {
            arguments,
            evaluation_order,
        })
    }
}

/// How a call's arguments fill its callee's vararg parameter (D3 to D5 of `vararg`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VarargPlan {
    /// The callee has no vararg parameter.
    None,
    /// A spread argument passes the whole list to the vararg, bound like any argument.
    Spread,
    /// `count` positional elements fill the vararg at `index`: the call is checked with
    /// `count` parameters of the element type in its place.
    Elements { index: usize, count: usize },
}

impl VarargPlan {
    /// The parameters of a callee as the call binds them: `list` with the vararg's entry
    /// replaced by `count` entries made by `element` from it, under the `Elements` plan.
    fn expand<T: Clone>(self, list: &[T], element: impl Fn(&T) -> T) -> Vec<T> {
        match self {
            VarargPlan::Elements { index, count } if index < list.len() => {
                let mut expanded = list[..index].to_vec();
                expanded.extend(std::iter::repeat_n(element(&list[index]), count));
                expanded.extend_from_slice(&list[index + 1..]);
                expanded
            }
            _ => list.to_vec(),
        }
    }

    /// Whether the binding accepts a spread argument, which only the `Spread` plan places.
    fn accepts_spread(self) -> bool {
        self == VarargPlan::Spread
    }
}

/// The element type `E` of a vararg parameter's type `List<E>`.
/// Whether a parameter of type `ty` is lent a nullable where it lives: `&T?` or `&mut T?`.
/// References are invariant, so a place fits it only at its declared nullable type, and is
/// read at that type whatever is known of it (D16 of `smart-casts`).
fn lends_a_nullable(ty: &Type) -> bool {
    matches!(ty, Type::Reference { inner, .. } if matches!(**inner, Type::Nullable(_)))
}

pub(super) fn vararg_element(list: &Type) -> &Type {
    list.list_element().unwrap_or(list)
}

/// The parameters a call's arguments are checked against: under the `Spread` plan, the vararg
/// parameter's `List<E>` read as `Collection<E>`, since a spread copies any collection (D12 of
/// `kotlin-collections`).
fn spread_parameters(plan: VarargPlan, vararg: Option<usize>, mut params: Vec<Type>) -> Vec<Type> {
    if let (VarargPlan::Spread, Some(index)) = (plan, vararg) {
        if let Some(parameter) = params.get_mut(index) {
            if let Some(element) = parameter.list_element() {
                *parameter = Type::Interface {
                    id: prism_typed_tree::NominalId::new(
                        "prism/collections/collection",
                        "Collection",
                    ),
                    arguments: vec![element.clone()],
                };
            }
        }
    }
    params
}

/// The parameters of a callee as a call records them: each with its name, when the callee is a
/// declared function, and its type.
pub(super) fn parameter_list(names: &[String], params: &[Type]) -> Vec<(Option<String>, Type)> {
    params
        .iter()
        .enumerate()
        .map(|(index, ty)| {
            let name = names.get(index).filter(|name| !name.is_empty()).cloned();
            (name, ty.clone())
        })
        .collect()
}

/// The signature a closure literal is checked against: its compose flag, whether it has a
/// receiver, its parameter types and its return type.
type ClosureSignature = (bool, bool, Vec<Type>, Type);

/// The function type a closure argument is checked against, for a parameter of declared type
/// `declared`: a function type, possibly nullable.
fn closure_signature(declared: &Type) -> Option<ClosureSignature> {
    match declared {
        Type::Fn {
            is_compose,
            receiver,
            params,
            ret,
            ..
        } => Some((*is_compose, *receiver, params.clone(), (**ret).clone())),
        Type::Nullable(inner) => closure_signature(inner),
        _ => None,
    }
}
