//! The members a data class has without writing them (D3 and D6 of `data-enum-sealed`):
//! `copy`, one `componentK` per constructor property, and `equals`, `hashCode` and `toString`
//! unless its body declares them.
//!
//! They are derived from the class's header alone, its primary constructor's properties, by
//! [`ClassDecl::data_members`], which the parser calls once the class is read: so the class's
//! ABI entry lists them as it lists written members, its own file checks them as written ones,
//! and another file calls `copy(isRefreshing = true)` through the entry without reading the
//! class's body. `copy` and `componentK` are ordinary members with bodies (a construction, a
//! property read); `equals`, `hashCode` and `toString` are declared without a body, and their
//! code is glue of the class's layout (D2), which no source spells.

use crate::class::{ClassDecl, ClassMember, GeneratedMember, MemberFunction, Modifiers};
use crate::decl::{
    Annotation, FunctionBody, FunctionDecl, Param, Visibility, UNSAFE_VARIANCE_ANNOTATION,
};
use crate::expr::{CallArg, Expr, ExprKind};
use crate::span::Span;
use crate::types::{ParameterKind, Type};

impl ClassDecl {
    /// Whether the class is declared `data class`.
    pub fn is_data(&self) -> bool {
        self.modifiers.is_data
    }

    /// The members the data class derives from its primary constructor's properties: `copy`,
    /// `component1` to `componentN`, then each of `equals`, `hashCode` and `toString` that its
    /// body does not declare. Empty for a class that is not a data class, or whose constructor
    /// has no property; parameters that are not properties take no part (the type checker
    /// reports them).
    pub fn data_members(&self) -> Vec<MemberFunction> {
        if !self.is_data() {
            return Vec::new();
        }
        let Some(constructor) = &self.constructor else {
            return Vec::new();
        };
        let properties: Vec<_> = constructor
            .params
            .iter()
            .filter(|parameter| parameter.property.is_some() && !parameter.param.is_vararg)
            .collect();
        if properties.is_empty() {
            return Vec::new();
        }
        let span = self.name_span;
        let this_property = |name: &str, span: Span| {
            Expr::new(
                ExprKind::MemberAccess {
                    target: Box::new(Expr::new(ExprKind::This, span)),
                    member: name.to_string(),
                    is_safe_nav: false,
                },
                span,
            )
        };
        let function = |name: &str,
                        visibility: Visibility,
                        is_operator: bool,
                        params: Vec<Param>,
                        return_type: Type,
                        body: Option<FunctionBody>,
                        span: Span| FunctionDecl {
            annotations: Vec::new(),
            context: None,
            visibility,
            is_compose: false,
            is_operator,
            receiver: None,
            name: name.to_string(),
            type_parameters: Vec::new(),
            params,
            return_type: Some(return_type),
            body,
            library: None,
            span,
        };
        let member = |function: FunctionDecl, generated: GeneratedMember, is_override: bool| {
            let mut modifiers = Modifiers::default();
            if is_override {
                modifiers.add("override");
            }
            MemberFunction {
                visibility_written: false,
                modifiers,
                function,
                generated: Some(generated),
            }
        };
        let mut members = Vec::new();

        // `copy(p1: T1 = this.p1, ...)`, constructing the class from its arguments, with the
        // primary constructor's visibility (Kotlin 2.2's rule).
        let params = properties
            .iter()
            .map(|parameter| Param {
                annotations: Vec::new(),
                name: parameter.param.name.clone(),
                // Kotlin's `copy` takes an `out` parameter's type in its parameters: the value
                // it passes back is the receiver's own, so the position is safe.
                ty: {
                    let mut ty = parameter.param.ty.clone();
                    ty.annotations.push(Annotation {
                        target: None,
                        name: UNSAFE_VARIANCE_ANNOTATION.to_string(),
                        arguments: None,
                        span: parameter.param.span,
                    });
                    ty
                },
                kind: ParameterKind::Plain,
                default_value: Some(this_property(&parameter.param.name, parameter.param.span)),
                is_vararg: false,
                span: parameter.param.span,
            })
            .collect();
        let arguments = properties
            .iter()
            .map(|parameter| CallArg {
                name: None,
                value: Expr::new(
                    ExprKind::Ident(parameter.param.name.clone()),
                    parameter.param.span,
                ),
                span: parameter.param.span,
                is_trailing_lambda: false,
                is_spread: false,
            })
            .collect();
        let construction = Expr::new(
            ExprKind::Call {
                callee: Box::new(Expr::new(ExprKind::Ident(self.name.clone()), span)),
                type_arguments: Vec::new(),
                args: arguments,
            },
            span,
        );
        members.push(member(
            function(
                "copy",
                constructor.visibility.unwrap_or(Visibility::Public),
                false,
                params,
                self.receiver_type(span),
                Some(FunctionBody::Expr(construction)),
                constructor.span,
            ),
            GeneratedMember::Copy,
            false,
        ));

        // `operator fun componentK(): Tk = this.pk`, with the property's visibility.
        for (index, parameter) in properties.iter().enumerate() {
            let visibility = parameter
                .property
                .and_then(|property| property.visibility)
                .unwrap_or(Visibility::Public);
            members.push(member(
                function(
                    &format!("component{}", index + 1),
                    visibility,
                    true,
                    Vec::new(),
                    parameter.param.ty.clone(),
                    Some(FunctionBody::Expr(this_property(
                        &parameter.param.name,
                        parameter.param.span,
                    ))),
                    parameter.param.span,
                ),
                GeneratedMember::Component(index + 1),
                false,
            ));
        }

        // `equals`, `hashCode` and `toString`, unless the body declares one.
        let declared = |name: &str| {
            self.members.iter().any(|member| {
                matches!(member, ClassMember::Function(function)
                    if function.generated.is_none() && function.function.name == name)
            })
        };
        let any = || Type::nullable(Type::named("Any", span), span);
        let glue = [
            (
                GeneratedMember::Equals,
                "equals",
                vec![Param {
                    annotations: Vec::new(),
                    name: "other".to_string(),
                    ty: any(),
                    kind: ParameterKind::Plain,
                    default_value: None,
                    is_vararg: false,
                    span,
                }],
                Type::named("Boolean", span),
            ),
            (
                GeneratedMember::HashCode,
                "hashCode",
                Vec::new(),
                Type::named("Int", span),
            ),
            (
                GeneratedMember::ToString,
                "toString",
                Vec::new(),
                Type::named("String", span),
            ),
        ];
        for (generated, name, params, result) in glue {
            if declared(name) {
                continue;
            }
            members.push(member(
                function(name, Visibility::Public, false, params, result, None, span),
                generated,
                true,
            ));
        }
        members
    }

    /// Puts [`Self::data_members`] before the class's written members, so that a written member
    /// of the same signature is the one reported as conflicting (`E4010`): what the parser does
    /// once the class is read.
    pub fn add_data_members(&mut self) {
        let generated = self.data_members();
        if generated.is_empty() {
            return;
        }
        let written = std::mem::take(&mut self.members);
        self.members = generated
            .into_iter()
            .map(ClassMember::Function)
            .chain(written)
            .collect();
    }

    /// Whether every primary constructor property of the class is a `val`: a data class of
    /// values, on which `===` is rejected (D5 of `data-enum-sealed`).
    pub fn has_only_val_properties(&self) -> bool {
        self.constructor.as_ref().is_none_or(|constructor| {
            constructor
                .params
                .iter()
                .filter_map(|parameter| parameter.property)
                .all(|property| !property.is_var)
        })
    }
}
