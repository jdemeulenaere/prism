//! Calls: `callee(args)` resolved to a declared function, a function value, a constructor or
//! a built-in of the library, and the call node built for it.
//!
//! Arguments are bound in `arguments`; a call on a receiver is in `method_calls`.

use super::arguments::{parameter_list, CheckedArguments, GenericSignature, NormalizedArguments};
use super::method_calls::MethodCall;
use super::overloads::{Chosen, Resolution, Source};
use super::ownership::{peel_indirection, Site, HEAP, RC};
use super::templates::TextFormUse;
use super::{operators, Origin, TypeChecker};
use crate::error::TypeError;
use crate::scope::{Mutability, Symbol, SymbolKind};
use crate::types::{Type, TypeParameter};
use prism_ast::expr::{CallArg, Expr, ExprKind};
use prism_ast::Span;
use prism_typed_tree::{
    Argument, BorrowOrigin, BuiltinFunction, Call, Callee, ConstructField, ConstructKind,
    ExpressionId, ExpressionKind, InlineParameters,
};

/// The name a call records for a context parameter (D9 of `receiver-lambdas`).
const CONTEXT: &str = "context";

impl TypeChecker {
    /// Infers the call `callee<type_arguments>(args)`, checked against `expected` when the call
    /// is checked against a type, which generic callees use to infer their type arguments.
    pub(super) fn infer_call_expr(
        &mut self,
        callee: &Expr,
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
        span: Span,
        expected: Option<Type>,
    ) -> ExpressionId {
        self.label_lambda_arguments(callee, args);
        if !args.iter().any(|arg| arg.is_spread) {
            return self.infer_call(callee, type_arguments, args, span, expected);
        }
        // Spreads are placed by the binding of a callee's arguments (D5 of `vararg`); a call
        // checked another way (a built-in rule, a constructor) rejects them here.
        // A call checked again (through `this`, or as a re-check) binds its spreads again; one
        // checked inside this one with the same arguments marks them for both.
        let key = args.as_ptr() as usize;
        self.bound_spreads.remove(&key);
        let id = self.infer_call(callee, type_arguments, args, span, expected);
        if !self.bound_spreads.contains(&key) {
            self.reject_spreads(args);
        }
        id
    }

    /// Records, for each lambda written as an argument of a call of a named function, that
    /// name as the lambda's label (`forEach` for `xs.forEach { ... }`), which a `return@label`
    /// in its body names. One entry per lambda argument, by where the lambda starts.
    fn label_lambda_arguments(&mut self, callee: &Expr, args: &[CallArg]) {
        let name = match &callee.kind {
            ExprKind::Ident(name) => name,
            ExprKind::MemberAccess { member, .. } => member,
            _ => return,
        };
        for arg in args {
            if matches!(arg.value.kind, ExprKind::Closure { .. }) {
                self.lambda_labels
                    .insert(arg.value.span.start, name.clone());
            }
        }
    }

    // Also ownership (`Heap(value)`, `Rc(value)`) and compose (`remember`).
    /// [`Self::infer_call_expr`] once its spreads are tracked.
    fn infer_call(
        &mut self,
        callee: &Expr,
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
        span: Span,
        expected: Option<Type>,
    ) -> ExpressionId {
        // `Heap(...)` always constructs a box: the name is built in, like a type name, which
        // no local value hides (D2 of `heap-boxes`).
        if matches!(&callee.kind, ExprKind::Ident(name) if name == HEAP) {
            return self.infer_heap_construction(
                BuiltinFunction::HeapAllocate,
                type_arguments,
                args,
                expected.as_ref(),
                span,
            );
        }
        // The list an enum class's hidden values are built with (D9 of `data-enum-sealed`).
        if matches!(&callee.kind, ExprKind::Ident(name) if name == prism_ast::LIST_BUILDER) {
            return self.infer_list_builder(args, expected.as_ref(), span);
        }
        // So does `Rc(...)` a share (D1 of `shared-references`).
        if matches!(&callee.kind, ExprKind::Ident(name) if name == RC) {
            return self.infer_heap_construction(
                BuiltinFunction::RcAllocate,
                type_arguments,
                args,
                expected.as_ref(),
                span,
            );
        }
        // A class's name is its constructor (D12 of `classes`).
        if let Some(id) = self.class_named(callee) {
            return self.infer_construction(
                &id,
                callee,
                type_arguments,
                args,
                expected.as_ref(),
                span,
            );
        }
        // In an extension body, `name(...)` may call a field or another extension of `this`.
        if let Some(member) = self.implicit_this_callee(callee) {
            return self.infer_call_expr(&member, type_arguments, args, span, expected);
        }
        // A call of a rule-typed intrinsic of the library, found as any name is, so a local or
        // parameter of the name shadows it (D6 of `standard-library`): `print` and `println`
        // take any argument with a text form, and `remember` its keys.
        match self.intrinsic_callee(callee) {
            Some(builtin @ (BuiltinFunction::Print | BuiltinFunction::PrintLine)) => {
                return self.infer_output_call(builtin, type_arguments, args, span);
            }
            Some(BuiltinFunction::Remember) => {
                return self.infer_remember(type_arguments, args, expected.as_ref(), span);
            }
            _ => {}
        }
        // A name that binds several functions, or functions and a struct's constructor, is
        // the one the call's arguments choose (D2 of `overloads`).
        if let ExprKind::Ident(name) = &callee.kind {
            if self.env.is_overloaded(name) {
                if let Some(call) = self.infer_overloaded_call(
                    name,
                    callee,
                    type_arguments,
                    args,
                    expected.as_ref(),
                    span,
                ) {
                    return call;
                }
            }
        }
        // `recv.name(...)`: a field, the built-in `clone()` or an extension function.
        if let ExprKind::MemberAccess {
            target,
            member,
            is_safe_nav,
        } = &callee.kind
        {
            // A receiver that is a field through implicit `this` is checked, and reported, as
            // the explicit `this.name` it stands for.
            if let Some(field) = self.implicit_this_field(target) {
                let callee = Expr::new(
                    ExprKind::MemberAccess {
                        target: Box::new(field),
                        member: member.clone(),
                        is_safe_nav: *is_safe_nav,
                    },
                    callee.span,
                );
                return self.infer_call_expr(&callee, type_arguments, args, span, expected);
            }
            // `E.valueOf(name)` of an enum class (D9 of `data-enum-sealed`).
            if let Some(Type::EnumClass(id)) = self.type_name_symbol(target).map(|sym| sym.ty()) {
                if let Some(call) = self.enum_class_static_call(&id, member, args, span) {
                    return call;
                }
            }
            if self.type_name_symbol(target).is_none() {
                let call = MethodCall {
                    callee,
                    target,
                    member,
                    is_safe_nav: *is_safe_nav,
                    type_arguments,
                    args,
                    expected: expected.as_ref(),
                };
                return self.infer_method_call(call, span);
            }
        }
        // A struct name is its constructor; an enum name is only a namespace for its variants.
        let type_name = self.constructor_name_symbol(callee);
        let (callee_node, callee_ty) = match &type_name {
            Some(sym) if !self.check_visibility(sym, callee.span) => (None, Type::Error),
            Some(sym) => match sym.kind {
                SymbolKind::Struct { .. } => (None, sym.ty()),
                // Kotlin: "enum types cannot be instantiated" (D9 of `data-enum-sealed`).
                SymbolKind::Enum { is_class: true, .. } => {
                    self.errors.push(TypeError::AbstractMemberNotImplemented {
                        message: format!("enum class '{}' cannot be instantiated", sym.name),
                        help: Some(format!(
                            "name one of its entries, as in '{}.<entry>'",
                            sym.name
                        )),
                        span,
                    });
                    (None, Type::Error)
                }
                _ => {
                    self.errors.push(TypeError::CallSignatureMismatch {
                        message: format!(
                            "enum '{}' cannot be instantiated directly without a variant",
                            sym.name
                        ),
                        span,
                    });
                    (None, Type::Error)
                }
            },
            None => {
                // The callee may name a generic function or variant (D8 of `generics`).
                if let ExprKind::Ident(name) = &callee.kind {
                    self.ensure_inferred(name, callee.span);
                }
                self.generic_callee = matches!(
                    callee.kind,
                    ExprKind::Ident(_) | ExprKind::MemberAccess { .. }
                );
                // A function value is called in place. A callee that is not a name or a path
                // is a temporary, so what its branches and `?:` operands give is consumed (the
                // `ownership` spec, "Consuming Positions").
                // A signature-typed intrinsic function is named in its call, whose callee
                // becomes its built-in (D6 of `standard-library`).
                self.intrinsic_call = self.intrinsic_callee(callee).is_some();
                let id = match callee.kind {
                    ExprKind::Ident(_) | ExprKind::MemberAccess { .. } => self.infer_expr(callee),
                    _ => self.infer_read(callee),
                };
                self.intrinsic_call = false;
                self.generic_callee = false;
                // A value of a type that is not a function type calls its `invoke` (D12 of
                // `operator-conventions`).
                let callee_ty = self.ty(id);
                if operators::calls_invoke(&callee_ty) {
                    let (is_place, writable) = match &callee.kind {
                        ExprKind::Ident(name) => (
                            self.is_place(callee),
                            matches!(
                                self.env.lookup(name).map(|sym| &sym.kind),
                                Some(SymbolKind::Variable {
                                    mutability: Mutability::Var,
                                    ..
                                })
                            ),
                        ),
                        ExprKind::This => (true, false),
                        _ => (self.is_place(callee), true),
                    };
                    return self.invoke_value(
                        callee,
                        id,
                        is_place,
                        writable,
                        args,
                        expected.as_ref(),
                        span,
                    );
                }
                (Some(id), callee_ty)
            }
        };
        self.call_with_type(
            callee,
            callee_node,
            callee_ty,
            type_name.is_some(),
            type_arguments,
            args,
            expected.as_ref(),
            span,
            None,
        )
    }

    /// Checks the call `name<type_arguments>(args)` of a name that binds an overload set:
    /// the candidate its arguments choose is called by the path of a name declared once,
    /// which finds the arguments already checked (D4 of `overloads`). `None` when the name
    /// has one candidate after all, which that path then calls.
    fn infer_overloaded_call(
        &mut self,
        name: &str,
        callee: &Expr,
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
        expected: Option<&Type>,
        span: Span,
    ) -> Option<ExpressionId> {
        let source = Source::Name(name);
        let call = match self.choose_callable(name, type_arguments, args, span) {
            Resolution::NotOverloaded => return None,
            Resolution::Failed(children) => return Some(self.error_node(children, span)),
            Resolution::Chosen(call) => call,
        };
        let id = match self.chosen_candidate(&source, call.index) {
            Chosen::Constructor(symbol) => match &symbol.kind {
                SymbolKind::Struct { id, .. } if self.check_visibility(&symbol, callee.span) => {
                    self.construct_struct(id.clone(), type_arguments, args, expected, span)
                }
                _ => self.give_up_arguments(args, span),
            },
            Chosen::Function { symbol, own } => {
                // The chosen function's return type, if it is inferred from its body: its
                // parameter types, which chose it, are always written (D15 of `overloads`).
                let symbol = if own {
                    let key = super::bodies::InferenceKey::Declaration(
                        name.to_string(),
                        symbol.span.start,
                    );
                    self.ensure_key_inferred(&key, callee.span);
                    match self
                        .env
                        .own_functions(name)
                        .find(|function| function.span == symbol.span)
                    {
                        Some(inferred) => inferred.clone(),
                        None => symbol,
                    }
                } else {
                    symbol
                };
                if !self.check_visibility(&symbol, callee.span) {
                    self.give_up_arguments(args, span)
                } else {
                    self.generic_callee = true;
                    self.intrinsic_call = match &symbol.kind {
                        SymbolKind::Function { module, .. } => {
                            self.intrinsic_function(module, &symbol.name).is_some()
                        }
                        _ => false,
                    };
                    let declared = symbol.name.clone();
                    let node = self.symbol_node(&symbol, &declared, callee.span);
                    self.intrinsic_call = false;
                    self.generic_callee = false;
                    let ty = self.ty(node);
                    self.call_with_type(
                        callee,
                        Some(node),
                        ty,
                        false,
                        type_arguments,
                        args,
                        expected,
                        span,
                        Some(&symbol),
                    )
                }
            }
            Chosen::Extension { .. } => self.give_up_arguments(args, span),
        };
        self.finish_overloaded_call(&source, &call, type_arguments, args, false, span);
        Some(id)
    }

    /// An error node for a call that is not built, keeping the nodes of its arguments.
    fn give_up_arguments(&mut self, args: &[CallArg], span: Span) -> ExpressionId {
        self.bound_spreads.insert(args.as_ptr() as usize);
        let children = args
            .iter()
            .map(|arg| self.abandoned_argument(&arg.value))
            .collect();
        self.error_node(children, span)
    }

    /// Checks a call of the output built-in `builtin`: `print` takes one positional argument and
    /// `println` zero or one, of a printable type (the `type-system` spec, "Output Built-In
    /// Arguments"). The call has type `Unit`.
    fn infer_output_call(
        &mut self,
        builtin: BuiltinFunction,
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
        span: Span,
    ) -> ExpressionId {
        let name = builtin.name();
        self.reject_type_arguments(&format!("'{}'", name), type_arguments);
        let maximum = 1;
        let minimum = usize::from(builtin == BuiltinFunction::Print);
        let problem = if args.iter().any(|arg| arg.name.is_some()) {
            Some(format!("'{}' takes no named arguments", name))
        } else if args.len() < minimum || args.len() > maximum {
            let expected = if minimum == maximum {
                "exactly one argument"
            } else {
                "at most one argument"
            };
            Some(format!(
                "'{}' takes {}, found {}",
                name,
                expected,
                args.len()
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
        let mut arguments = Vec::new();
        let mut parameters = Vec::new();
        if let Some(arg) = args.first() {
            match self.check_printed_argument(&arg.value) {
                Ok(value) => {
                    parameters.push((None, self.ty(value)));
                    arguments.push(Argument::Written(value));
                }
                Err(value) => return self.error_node(vec![value], span),
            }
        }
        let call = Call {
            callee: Callee::Builtin(builtin),
            evaluation_order: (0..arguments.len()).collect(),
            inline_parameters: InlineParameters::NONE,
            arguments,
            parameters,
            type_arguments: Vec::new(),
            has_receiver: false,
            has_context: false,
            is_compose: false,
            operator: None,
            keeps: Vec::new(),
        };
        self.add(ExpressionKind::Call(call), Type::Unit, span)
    }

    // Also ownership: a `String` argument is borrowed, a `Copy` one copied out.
    /// Checks the argument of an output built-in, adjusted as for a parameter of its type: a
    /// `Copy` scalar is passed by value, copied out of references, and a `String` is borrowed
    /// implicitly, as for a `&String` parameter, without being moved. Any other type is printed
    /// through its text form, the rule of template parts (D9 of `standard-library`): the
    /// `toString()` that `expr.toString()` resolves, called on a shared borrow, its result a
    /// temporary of the statement that is borrowed. A type without one is `E4026`; the error
    /// result is the node checked so far.
    fn check_printed_argument(&mut self, expr: &Expr) -> Result<ExpressionId, ExpressionId> {
        let is_place = self.is_place(expr);
        let found = self.with_origin(Origin::Value, |c| {
            c.with_consuming(!is_place, |c| c.infer_expr(expr))
        });
        let found_ty = self.ty(found);
        // Printed values are read through references and boxes (D4 of `heap-boxes`).
        let referent = peel_indirection(&found_ty);
        let parameter = match referent {
            ty if ty.is_scalar() => referent.clone(),
            Type::String => Type::Reference {
                mutable: false,
                inner: Box::new(Type::String),
            },
            Type::Error => return Err(found),
            _ => {
                let is_place = is_place || self.is_optional_place(expr);
                let text = self.check_text_form(expr, found, is_place, TextFormUse::Printed);
                if self.ty(text) == Type::Error {
                    return Err(text);
                }
                return Ok(self.borrow(false, BorrowOrigin::Argument, text));
            }
        };
        Ok(self.with_origin(Origin::Argument, |c| {
            c.fit(expr, found, &parameter, Site::Argument { is_place }, false)
        }))
    }

    /// The parameter names, defaults, type parameters and vararg index of the callee of a call:
    /// a declared function or payload variant named by `callee` (whose node is `callee_node`),
    /// the function `chosen` among the overloads of the name when the name binds several, or
    /// nothing for a function-typed value, whose calls never pack (D7 of `vararg`).
    #[allow(clippy::type_complexity)]
    fn callee_declaration(
        &self,
        callee: &Expr,
        callee_node: Option<ExpressionId>,
        chosen: Option<&Symbol>,
    ) -> (
        Vec<String>,
        Vec<Option<prism_ast::DefaultInputs>>,
        Vec<TypeParameter>,
        Option<usize>,
        InlineParameters,
    ) {
        if let ExprKind::Ident(name) = &callee.kind {
            let declared = match chosen {
                Some(symbol) => Some(&symbol.kind),
                None => self.env.lookup(name).map(|sym| &sym.kind),
            };
            if let Some(SymbolKind::Function {
                param_names,
                defaults,
                type_parameters,
                vararg,
                inline_parameters,
                ..
            }) = declared
            {
                return (
                    param_names.clone(),
                    defaults.clone(),
                    type_parameters.clone(),
                    *vararg,
                    inline_parameters.clone(),
                );
            }
        }
        if let Some(ExpressionKind::VariantConstructor { enum_id, .. }) =
            callee_node.map(|node| self.builder.kind(node))
        {
            return (
                Vec::new(),
                Vec::new(),
                self.types.parameters(enum_id).to_vec(),
                None,
                InlineParameters::NONE,
            );
        }
        (
            Vec::new(),
            Vec::new(),
            Vec::new(),
            None,
            InlineParameters::NONE,
        )
    }

    /// The context parameter type of the declared function `callee` names, or of `chosen`
    /// among the overloads of that name, if it has one.
    fn callee_context(&self, callee: &Expr, chosen: Option<&Symbol>) -> Option<Type> {
        if let Some(symbol) = chosen {
            return symbol.context().cloned();
        }
        let ExprKind::Ident(name) = &callee.kind else {
            return None;
        };
        self.env.lookup(name)?.context().cloned()
    }

    /// Puts the context argument `context` and its parameter of type `&context_ty` before the
    /// other arguments of a call (D9 of `receiver-lambdas`), evaluated first.
    pub(super) fn prepend_context(
        context: (ExpressionId, Type),
        arguments: &mut Vec<Argument>,
        parameters: &mut Vec<(Option<String>, Type)>,
        evaluation_order: &mut Vec<usize>,
    ) {
        let (argument, context_ty) = context;
        arguments.insert(0, Argument::Written(argument));
        parameters.insert(
            0,
            (
                Some(CONTEXT.to_string()),
                Type::Reference {
                    mutable: false,
                    inner: Box::new(context_ty),
                },
            ),
        );
        for index in evaluation_order.iter_mut() {
            *index += 1;
        }
        evaluation_order.insert(0, 0);
    }

    // Also compose: the composable context of the call (`E4008`).
    /// Checks a call of `callee`, of type `callee_ty`, with `args`: a function or function-typed
    /// value whose node is `callee_node`, or a struct constructor when `is_constructor`.
    /// `chosen` is the function the call chose among the overloads of its name, when the name
    /// binds several (D4 of `overloads`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn call_with_type(
        &mut self,
        callee: &Expr,
        callee_node: Option<ExpressionId>,
        callee_ty: Type,
        is_constructor: bool,
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
        expected: Option<&Type>,
        span: Span,
        chosen: Option<&Symbol>,
    ) -> ExpressionId {
        match callee_ty {
            Type::Fn {
                is_compose,
                receiver,
                params,
                ret,
                ..
            } => {
                // Composable context enforcement (first-class compose invariant, E4008)
                if is_compose && !self.is_in_compose() {
                    let callee_name = if let ExprKind::Ident(n) = &callee.kind {
                        n.clone()
                    } else {
                        "<closure>".to_string()
                    };
                    self.report_compose_context(callee_name, span);
                }

                let (param_names, defaults, type_parameters, vararg, inline_parameters) =
                    self.callee_declaration(callee, callee_node, chosen);
                let callee_node = callee_node.expect("a function type comes from a node");
                // A value with a receiver called without it takes the innermost `this` (D5 of
                // `receiver-lambdas`); a declared function never has a receiver type.
                if receiver
                    && param_names.is_empty()
                    && args.len() + 1 == params.len()
                    && args.iter().all(|arg| arg.name.is_none())
                {
                    return self.call_receiver_value_with_this(
                        callee,
                        callee_node,
                        type_arguments,
                        args,
                        span,
                    );
                }
                // A function with a context parameter takes its context argument first (D7 of
                // `receiver-lambdas`).
                let context = match self.callee_context(callee, chosen) {
                    Some(context_ty) => {
                        match self.context_argument(&callee.to_string(), &context_ty, callee.span) {
                            Some(argument) => Some((argument, context_ty)),
                            None => {
                                let mut children = vec![callee_node];
                                for arg in args {
                                    children.push(self.abandoned_argument(&arg.value));
                                }
                                return self.error_node(children, span);
                            }
                        }
                    }
                    None => None,
                };
                let has_context = context.is_some();
                if type_parameters.is_empty() {
                    // Direct call of an adapted generic function value (e.g. `button.onClick(42)`):
                    // unwrap `AdaptFunction` and invoke the underlying erased closure directly so
                    // no adapter closure is allocated (D13 of `shared-function-values`).
                    if param_names.is_empty() && context.is_none() {
                        let is_fn_adapter = matches!(
                            self.builder.kind(callee_node),
                            ExpressionKind::Coerce {
                                value: inner,
                                kind: prism_typed_tree::CoercionKind::AdaptFunction { .. },
                            } if matches!(self.ty(*inner), Type::Fn { .. })
                        );
                        if is_fn_adapter {
                            if let Some((unwrapped, erased_ty)) =
                                self.unwrap_adapt_function(callee_node)
                            {
                                return self.call_fn_value_in_form(
                                    callee,
                                    unwrapped,
                                    Type::Fn {
                                        is_compose,
                                        receiver,
                                        params,
                                        ret,
                                    },
                                    erased_ty,
                                    type_arguments,
                                    args,
                                    span,
                                );
                            }
                        }
                    }
                    self.reject_type_arguments(&format!("'{}'", callee), type_arguments);
                    let checked = self.check_call_arguments(
                        &params,
                        &param_names,
                        &defaults,
                        vararg,
                        args,
                        span,
                    );
                    return match checked {
                        Err(CheckedArguments(children)) => {
                            let mut all = vec![callee_node];
                            all.extend(children);
                            self.error_node(all, span)
                        }
                        Ok(NormalizedArguments {
                            mut arguments,
                            mut evaluation_order,
                        }) => {
                            let mut parameters = parameter_list(&param_names, &params);
                            if let Some(context) = context {
                                Self::prepend_context(
                                    context,
                                    &mut arguments,
                                    &mut parameters,
                                    &mut evaluation_order,
                                );
                            }
                            let inline_parameters =
                                inline_parameters.shifted(usize::from(has_context));
                            self.build_call_with_context(
                                callee_node,
                                arguments,
                                parameters,
                                inline_parameters,
                                Vec::new(),
                                evaluation_order,
                                is_compose,
                                has_context,
                                *ret,
                                span,
                            )
                        }
                    };
                }
                let signature = GenericSignature {
                    owner: format!("'{}'", callee),
                    type_parameters,
                    params,
                    ret: *ret,
                    receiver: None,
                };
                let checked = self.check_generic_call_arguments(
                    &signature,
                    type_arguments,
                    expected,
                    &param_names,
                    &defaults,
                    vararg,
                    args,
                    span,
                );
                match checked {
                    // The callee's generic type mentions the callee's own type parameters, so
                    // the failed call becomes the error node in its place, as a successful one
                    // becomes the call.
                    Err(CheckedArguments(children)) => {
                        self.builder.replace(
                            callee_node,
                            ExpressionKind::Error { children },
                            Type::Error,
                            span,
                        );
                        callee_node
                    }
                    Ok((
                        NormalizedArguments {
                            mut arguments,
                            mut evaluation_order,
                        },
                        solution,
                    )) => {
                        // The call records the declared parameter types and the type
                        // arguments (D9 of `generics`).
                        let mut parameters = parameter_list(&param_names, &signature.params);
                        let ret = signature.ret.substitute(&solution);
                        if let Some(context) = context {
                            Self::prepend_context(
                                context,
                                &mut arguments,
                                &mut parameters,
                                &mut evaluation_order,
                            );
                        }
                        let inline_parameters = inline_parameters.shifted(usize::from(has_context));
                        self.build_call_with_context(
                            callee_node,
                            arguments,
                            parameters,
                            inline_parameters,
                            solution,
                            evaluation_order,
                            is_compose,
                            has_context,
                            ret,
                            span,
                        )
                    }
                }
            }
            Type::Struct { id, .. } if is_constructor => {
                self.construct_struct(id, type_arguments, args, expected, span)
            }
            // A function value is called in place, so it is reached through its references and
            // boxes, as a field is.
            Type::Reference { .. } | Type::Heap(_) | Type::Rc(_)
                if callee_node.is_some()
                    && matches!(peel_indirection(&callee_ty), Type::Fn { .. }) =>
            {
                let reached = self.peel_indirection_nodes(callee_node.expect("checked above"));
                let reached_ty = self.ty(reached);
                self.call_with_type(
                    callee,
                    Some(reached),
                    reached_ty,
                    false,
                    type_arguments,
                    args,
                    expected,
                    span,
                    chosen,
                )
            }
            Type::Error => self.error_node(callee_node.into_iter().collect(), span),
            other => {
                self.errors.push(TypeError::CallSignatureMismatch {
                    message: format!("type '{}' cannot be called as a function", other),
                    span,
                });
                self.error_node(callee_node.into_iter().collect(), span)
            }
        }
    }

    /// Calls a function-typed value `callee_node` whose compiled calling form is `erased_ty`
    /// while checking arguments and returning a result at `written_ty` (D13 of
    /// `shared-function-values`), avoiding an intermediate adapter allocation.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn call_fn_value_in_form(
        &mut self,
        callee: &Expr,
        callee_node: ExpressionId,
        written_ty: Type,
        erased_ty: Type,
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
        span: Span,
    ) -> ExpressionId {
        let (
            Type::Fn {
                is_compose,
                params: written_params,
                ret: written_ret,
                ..
            },
            Type::Fn {
                params: erased_params,
                ret: erased_ret,
                ..
            },
        ) = (written_ty, erased_ty)
        else {
            return self.error_node(vec![callee_node], span);
        };
        if is_compose && !self.is_in_compose() {
            let callee_name = if let ExprKind::Ident(n) = &callee.kind {
                n.clone()
            } else {
                "<closure>".to_string()
            };
            self.report_compose_context(callee_name, span);
        }
        self.reject_type_arguments(&format!("'{}'", callee), type_arguments);
        let checked = self.check_call_arguments_in_form(
            &written_params,
            Some(&erased_params),
            &[],
            &[],
            None,
            args,
            span,
        );
        match checked {
            Err(CheckedArguments(children)) => {
                let mut all = vec![callee_node];
                all.extend(children);
                self.error_node(all, span)
            }
            Ok(NormalizedArguments {
                arguments,
                evaluation_order,
            }) => {
                let parameters = parameter_list(&[], &erased_params);
                let call = self.build_call_with_context(
                    callee_node,
                    arguments,
                    parameters,
                    InlineParameters::NONE,
                    Vec::new(),
                    evaluation_order,
                    is_compose,
                    false,
                    *erased_ret,
                    span,
                );
                self.read_from_form(call, &written_ret, false, span)
            }
        }
    }

    /// The node of a call whose normalized arguments are `arguments` (D8 of `typed-tree`). A
    /// call of a declared function names it by its path, and a payload variant called as a
    /// constructor is a construction; both take over the callee's node. Any other callee is a
    /// function-typed value read in place.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_call(
        &mut self,
        callee_node: ExpressionId,
        arguments: Vec<Argument>,
        parameters: Vec<(Option<String>, Type)>,
        type_arguments: Vec<Type>,
        evaluation_order: Vec<usize>,
        is_compose: bool,
        ret: Type,
        span: Span,
    ) -> ExpressionId {
        self.build_call_with_context(
            callee_node,
            arguments,
            parameters,
            InlineParameters::NONE,
            type_arguments,
            evaluation_order,
            is_compose,
            false,
            ret,
            span,
        )
    }

    /// [`Self::build_call`], whose first argument is a context argument when `has_context`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_call_with_context(
        &mut self,
        callee_node: ExpressionId,
        arguments: Vec<Argument>,
        parameters: Vec<(Option<String>, Type)>,
        inline_parameters: InlineParameters,
        type_arguments: Vec<Type>,
        evaluation_order: Vec<usize>,
        is_compose: bool,
        has_context: bool,
        ret: Type,
        span: Span,
    ) -> ExpressionId {
        match self.builder.kind(callee_node).clone() {
            ExpressionKind::FunctionReference(path) => {
                // An external is called by its symbol (D5 of `standard-library`), and an
                // intrinsic is its built-in.
                let intrinsic = if path.receiver.is_none() {
                    self.intrinsic_function(&path.module, &path.name)
                } else {
                    None
                };
                let fact_path = (!self.fact_functions.is_empty()).then(|| path.clone());
                let callee = if let Some(builtin) = intrinsic {
                    Callee::Builtin(builtin)
                } else if self.is_external(&path) {
                    Callee::External(path)
                } else if self.drives_composition.contains(&path) {
                    self.reject_driving_call(&path, span);
                    Callee::Function(path)
                } else {
                    Callee::Function(path)
                };
                let call = Call {
                    callee,
                    arguments,
                    parameters,
                    inline_parameters,
                    type_arguments,
                    evaluation_order,
                    has_receiver: false,
                    has_context,
                    is_compose,
                    operator: None,
                    keeps: Vec::new(),
                };
                self.builder
                    .replace(callee_node, ExpressionKind::Call(call), ret, span);
                // A call of an `@Asserts` or `@TrueForNull` function gives facts about its
                // first argument (D11 of `smart-casts`).
                if let Some(path) = fact_path {
                    self.learn_from_fact_call(&path, callee_node);
                }
                callee_node
            }
            ExpressionKind::VariantConstructor {
                enum_id,
                index,
                name,
            } => {
                let fields = arguments
                    .iter()
                    .zip(&parameters)
                    .filter_map(|(argument, (_, ty))| match argument {
                        Argument::Written(value) => Some(ConstructField {
                            name: None,
                            ty: ty.clone(),
                            value: Argument::Written(*value),
                        }),
                        Argument::Default(_) => None,
                    })
                    .collect();
                let kind = ExpressionKind::Construct {
                    kind: ConstructKind::Variant {
                        enum_id,
                        index,
                        name,
                    },
                    fields,
                    evaluation_order,
                };
                self.builder.replace(callee_node, kind, ret, span);
                callee_node
            }
            _ => {
                let call = Call {
                    callee: Callee::Value(callee_node),
                    arguments,
                    parameters,
                    inline_parameters: InlineParameters::NONE,
                    type_arguments,
                    evaluation_order,
                    has_receiver: false,
                    has_context: false,
                    is_compose,
                    operator: None,
                    keeps: Vec::new(),
                };
                self.add(ExpressionKind::Call(call), ret, span)
            }
        }
    }
}
