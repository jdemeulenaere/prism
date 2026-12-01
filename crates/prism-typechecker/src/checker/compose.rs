//! Composable contexts: where a composable may be called (`E4008`), the `remember` built-in,
//! the bodies of composables with explicit groups (`E4029`) and the calls that drive a
//! composition (`E4030`).

use super::arguments::{parameter_list, CheckedArguments, GenericSignature, NormalizedArguments};
use super::{Origin, TypeChecker};
use crate::error::{TryComposeContext, TypeError};
use crate::types::{Type, TypeParameter};
use prism_ast::expr::CallArg;
use prism_ast::Span;
use prism_typed_tree::{
    BuiltinFunction, Call, Callee, DeclarationPath, ExpressionId, ExpressionKind, ParameterKind,
};

impl TypeChecker {
    /// Returns `true` if the current evaluation context is composable (`compose fun` or composable closure).
    pub fn is_in_compose(&self) -> bool {
        *self.in_compose_stack.last().unwrap_or(&false)
    }

    /// Returns which outlined `try` region of a composable context the checker is inside, if any.
    pub fn try_compose_context(&self) -> TryComposeContext {
        *self.in_try_stack.last().unwrap_or(&TryComposeContext::None)
    }

    /// Pushes a composable context flag when entering a function or closure.
    pub fn push_compose_context(&mut self, is_compose: bool) {
        self.in_compose_stack.push(is_compose);
        self.in_try_stack.push(TryComposeContext::None);
    }

    /// Pops the composable context flag when exiting a function or closure.
    pub fn pop_compose_context(&mut self) {
        if self.in_compose_stack.len() > 1 {
            self.in_compose_stack.pop();
            self.in_try_stack.pop();
        }
    }

    /// Enters an outlined `try` or `catch`-under-`finally` region: not composable, remembering
    /// if it sits inside a composable context so `E4008` gives region-specific help (D8 of
    /// `exceptions-surface`).
    pub(super) fn push_try_context(&mut self, place: TryComposeContext) {
        let active =
            if self.is_in_compose() || self.try_compose_context() != TryComposeContext::None {
                place
            } else {
                TryComposeContext::None
            };
        self.in_compose_stack.push(false);
        self.in_try_stack.push(active);
    }

    /// Leaves an outlined `try` region.
    pub(super) fn pop_try_context(&mut self) {
        if self.in_compose_stack.len() > 1 {
            self.in_compose_stack.pop();
            self.in_try_stack.pop();
        }
    }

    /// Reports `E4008` for a call of the composable `callee` outside a composable context,
    /// noting when the call is in a default value (D17 of `compose-transform`) or inside an
    /// outlined `try` / `catch`-under-`finally` region (D8 of `exceptions-surface`).
    pub(super) fn report_compose_context(&mut self, callee: String, span: Span) {
        self.errors.push(TypeError::InvalidComposeContext {
            callee,
            span,
            in_default: self.in_default,
            try_context: self.try_compose_context(),
        });
    }

    /// Reports `E4029` for each composable call of the body being built that runs in a group
    /// of its own, and for each `remember` and `key`, in a composable annotated
    /// `@ExplicitGroupsComposable` (D5 of `compose-library-in-prism`): with no group of its
    /// own, a varying group structure in it would shift its caller's later groups. One walk of
    /// the body, outside closures.
    pub(super) fn check_explicit_groups_body(&mut self) {
        let body = self.builder.body();
        let Some(value) = body.value else {
            return;
        };
        let mut found = Vec::new();
        explicit_groups_violations(body, value, false, &mut false, &mut found);
        for (span, what) in found {
            self.errors.push(TypeError::InvalidLibraryDeclaration {
                message: format!(
                    "a composable with explicit groups composes only outside branches and loops, and remembers nothing: {}",
                    what
                ),
                help: Some(
                    "'@ExplicitGroupsComposable' runs the body in its caller's group, so the groups it starts must be the same on every pass; start further groups through the composer protocol".to_string(),
                ),
                span,
            });
        }
    }

    /// Reports `E4030` for a direct call of `path`, a function annotated `@DrivesComposition`,
    /// in a composable context (D6 of `compose-library-in-prism`).
    pub(super) fn reject_driving_call(&mut self, path: &DeclarationPath, span: Span) {
        if self.is_in_compose() {
            self.errors.push(TypeError::CompositionInComposable {
                operation: path.name.clone(),
                span,
            });
        }
    }

    // Also calls (a generic call's arguments) and ownership (a remembered `&T`).
    /// Checks `remember(k1, ..., kn, calculation)`, typed as a call of `fun <T, K1 : Copy, ...,
    /// Kn : Copy> remember(k1: K1, ..., kn: Kn, calculation: () -> T): T` with up to three keys
    /// before the calculation (D12 of `compose-transform`), so a key that is not `Copy` is
    /// `E4021` and a borrowed value or key `E4022`, through the type parameters. Its result is
    /// typed by the catalog's rule (D6 of `owned-state`): a copy of a `Copy` value, else a shared
    /// borrow of the slot's value. Named arguments and a fourth key are `E4004`; outside a
    /// composable context the call is `E4008`. Its type arguments are the value's type, then
    /// each key's.
    pub(super) fn infer_remember(
        &mut self,
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
        expected: Option<&Type>,
        span: Span,
    ) -> ExpressionId {
        const MAXIMUM_KEYS: usize = 3;
        let name = BuiltinFunction::Remember.name();
        let problem = if args.iter().any(|arg| arg.name.is_some()) {
            Some(format!("'{}' takes no named arguments", name))
        } else if args.is_empty() {
            Some(format!(
                "'{}' takes a calculation, as in 'remember {{ 0 }}'",
                name
            ))
        } else if args.len() > MAXIMUM_KEYS + 1 {
            Some(format!(
                "'{}' takes at most {} keys before its calculation, found {}",
                name,
                MAXIMUM_KEYS,
                args.len() - 1
            ))
        } else {
            None
        };
        if let Some(message) = problem {
            self.errors
                .push(TypeError::CallSignatureMismatch { message, span });
            let children = args
                .iter()
                .map(|arg| self.with_origin(Origin::Value, |c| c.infer_expr(&arg.value)))
                .collect();
            return self.error_node(children, span);
        }
        if !self.is_in_compose() {
            self.report_compose_context(name.to_string(), span);
        }
        let keys = args.len() - 1;
        let value_parameter = TypeParameter {
            index: 0,
            name: "T".to_string(),
            bound: None,
            ..Default::default()
        };
        let mut type_parameters = vec![value_parameter.clone()];
        let mut params = Vec::new();
        let mut names = Vec::new();
        for key in 0..keys {
            let parameter = TypeParameter {
                index: (key + 1) as u32,
                name: format!("K{}", key + 1),
                bound: Some(prism_ast::TypeMarker::Copy),
                ..Default::default()
            };
            params.push(parameter.as_type());
            names.push(format!("key{}", key + 1));
            type_parameters.push(parameter);
        }
        params.push(Type::Fn {
            is_compose: false,
            receiver: false,
            params: Vec::new(),
            kinds: Vec::new(),
            ret: Box::new(value_parameter.as_type()),
        });
        names.push("calculation".to_string());
        let signature = GenericSignature {
            owner: format!("'{}'", name),
            type_parameters,
            params,
            ret: value_parameter.as_type(),
            receiver: None,
        };
        let defaults = vec![None; args.len()];
        // An expected borrow is a borrow of the kept value.
        let expected = match expected {
            Some(Type::Reference {
                mutable: false,
                inner,
            }) => Some(inner.as_ref()),
            other => other,
        };
        let checked = self.check_generic_call_arguments(
            &signature,
            type_arguments,
            expected,
            &names,
            &defaults,
            None,
            args,
            span,
        );
        match checked {
            Err(CheckedArguments(children)) => self.error_node(children, span),
            Ok((
                NormalizedArguments {
                    arguments,
                    evaluation_order,
                },
                solution,
            )) => {
                let value = signature.ret.substitute(&solution);
                // Function values (nullable or not) are shared objects that `remember` always
                // stores promoted in its slot, so returning an owned share `T` directly avoids
                // exposing a legacy `&F` reference (`shared-function-values` Group 5).
                let ty =
                    if value == Type::Error || self.is_copy(&value) || value.is_function_value() {
                        value
                    } else {
                        Type::Reference {
                            mutable: false,
                            inner: Box::new(value),
                        }
                    };
                let mut inline_parameters = prism_typed_tree::InlineParameters::NONE;
                if let Some(calculation) = signature.params.len().checked_sub(1) {
                    inline_parameters.set(calculation);
                }
                let call = Call {
                    callee: Callee::Builtin(BuiltinFunction::Remember),
                    arguments,
                    parameters: parameter_list(&names, &signature.params),
                    parameter_kinds: vec![ParameterKind::Plain; signature.params.len()],
                    inline_parameters,
                    type_arguments: solution,
                    evaluation_order,
                    has_receiver: false,
                    has_context: false,
                    is_compose: true,
                    operator: None,
                    keeps: Vec::new(),
                };
                self.add(ExpressionKind::Call(call), ty, span)
            }
        }
    }
}

/// The calls of `id` of `body`, outside closures, that a composable with explicit groups may
/// not make (D5 of `compose-library-in-prism`): a `remember` or `key` anywhere, and a
/// composable call where `grouped`, inside a branch, a loop, the right operand of `&&` or `||`,
/// the fallback of `?:`, a safe call or a `when`'s tests and branches, or after a `return` in
/// one of those, which some passes take and others not. The body is walked in evaluation
/// order, a block's statements before its value, and `returned` records such a `return`. Each
/// call is recorded with its span and what it is.
fn explicit_groups_violations(
    body: &prism_typed_tree::Body,
    id: ExpressionId,
    grouped: bool,
    returned: &mut bool,
    found: &mut Vec<(Span, String)>,
) {
    let expression = &body.expressions[id];
    let visit = |child: ExpressionId,
                 grouped: bool,
                 returned: &mut bool,
                 found: &mut Vec<(Span, String)>| {
        explicit_groups_violations(body, child, grouped, returned, found)
    };
    match &expression.kind {
        // A closure's calls run in its own body.
        ExpressionKind::Closure { .. } => {}
        ExpressionKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            visit(*condition, grouped, returned, found);
            visit(*then_branch, true, returned, found);
            if let Some(branch) = else_branch {
                visit(*branch, true, returned, found);
            }
        }
        ExpressionKind::When {
            subject, branches, ..
        } => {
            if let Some(subject) = subject {
                visit(*subject, grouped, returned, found);
            }
            for branch in branches {
                let mut tests = Vec::new();
                for pattern in &branch.patterns {
                    pattern.expressions(&mut tests);
                }
                tests.extend(branch.guard);
                tests.push(branch.body);
                for test in tests {
                    visit(test, true, returned, found);
                }
            }
        }
        ExpressionKind::Logical { left, right, .. } => {
            visit(*left, grouped, returned, found);
            visit(*right, true, returned, found);
        }
        ExpressionKind::Elvis { nullable, fallback } => {
            visit(*nullable, grouped, returned, found);
            visit(*fallback, true, returned, found);
        }
        ExpressionKind::SafeNavigation { chain, .. } => visit(*chain, true, returned, found),
        ExpressionKind::Try {
            body: try_body,
            catches,
            finally,
        } => {
            visit(*try_body, true, returned, found);
            for clause in catches {
                visit(clause.body, true, returned, found);
            }
            if let Some(finally) = finally {
                visit(*finally, grouped, returned, found);
            }
        }
        kind => {
            let mut statements = Vec::new();
            let children = kind.children(&mut statements);
            for statement in statements {
                let statement = &body.statements[statement];
                let in_loop = grouped
                    || matches!(
                        statement.kind,
                        prism_typed_tree::StatementKind::While { .. }
                            | prism_typed_tree::StatementKind::DoWhile { .. }
                            | prism_typed_tree::StatementKind::For { .. }
                    );
                for child in statement.kind.children() {
                    visit(child, in_loop, returned, found);
                }
            }
            for child in children {
                visit(child, grouped, returned, found);
            }
            // The call runs after its receiver and arguments.
            if let ExpressionKind::Call(call) = kind {
                match &call.callee {
                    Callee::Builtin(BuiltinFunction::Remember) => {
                        found.push((expression.span, "'remember'".to_string()))
                    }
                    Callee::Builtin(BuiltinFunction::Key) => {
                        found.push((expression.span, "'key'".to_string()))
                    }
                    Callee::Builtin(BuiltinFunction::CurrentComposer) => {}
                    _ if call.is_compose && grouped => found.push((
                        expression.span,
                        "a composable call in a branch or loop".to_string(),
                    )),
                    _ if call.is_compose && *returned => found.push((
                        expression.span,
                        "a composable call after a return in a branch or loop".to_string(),
                    )),
                    _ => {}
                }
            }
            // A `return` or `throw` that only some passes take ends the body before the calls after it.
            if grouped
                && matches!(
                    kind,
                    ExpressionKind::Return { .. } | ExpressionKind::Throw { .. }
                )
            {
                *returned = true;
            }
        }
    }
}
