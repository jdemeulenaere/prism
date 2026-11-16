//! Type arguments of classes and interfaces (`generic-classes`).
//!
//! A class or an interface is compiled once over words (D2), so each of its type arguments,
//! written or inferred, must have a word form (D4, `E4048`) and satisfy its parameter's bound
//! with the arguments substituted (D6, `E4021`). Both are checked where an argument is
//! written ([`TypeChecker::check_object_type_arguments`]) and where one is inferred
//! ([`TypeChecker::check_inferred_object_arguments`]).
//!
//! Compile-time cost: one word-form test and at most one assignability test per argument.

use super::TypeChecker;
use crate::error::TypeError;
use crate::types::{NominalId, Type, TypeRelations};
use prism_ast::Span;

/// What a type argument without a word form is, for the help of `E4048` (D4): why its values
/// are not objects yet, and what to write instead.
pub(super) fn not_an_object_help(argument: &Type) -> String {
    match argument {
        Type::Nullable(inner) => not_an_object_help(inner),
        Type::Struct { .. } => format!(
            "a struct is not an object yet, so a '{}' cannot be a type argument of a class; declare it as a class",
            argument
        ),
        Type::Enum { .. } => format!(
            "an enum is not an object yet, so a '{}' cannot be a type argument of a class",
            argument
        ),
        Type::List(_) => format!(
            "a list is not an object until the collections land, so a '{}' cannot be a type argument of a class",
            argument
        ),
        Type::Fn { .. } => format!(
            "a function value is not an object until function values are shared, so a '{}' cannot be a type argument of a class; declare a 'fun interface'",
            argument
        ),
        Type::Parameter(parameter) => format!(
            "'{}' is a type parameter that may stand for a value that is not an object; bound it, as in '<{} : Any?>'",
            parameter.name, parameter.name
        ),
        Type::Unit => "'Unit' is not an object, so it cannot be a type argument of a class".to_string(),
        _ => format!(
            "a '{}' is not an object, so it cannot be a type argument of a class",
            argument
        ),
    }
}

impl TypeChecker {
    /// Checks the written type arguments `arguments` of the class or interface `id`, whose
    /// count is right: each has a word form (`E4048`) and satisfies its bound (`E4021`).
    pub(super) fn check_object_type_arguments(
        &mut self,
        id: &NominalId,
        arguments: &[prism_ast::types::Type],
    ) {
        let mut lowered = Vec::with_capacity(arguments.len());
        let mut spans = Vec::with_capacity(arguments.len());
        for argument in arguments {
            lowered.push(match argument.kind {
                prism_ast::types::TypeKind::Star => Type::Error,
                _ => self.lower_type(argument),
            });
            spans.push(argument.span);
        }
        self.check_inferred_object_arguments(id, &lowered, &spans);
    }

    /// Checks the type arguments `arguments` of the class or interface `id`, written or
    /// inferred, each reported at its span in `spans` (or the last one): a word form
    /// (`E4048`), then the bound with the arguments substituted (`E4021`). Gives whether all
    /// of them pass.
    pub(super) fn check_inferred_object_arguments(
        &mut self,
        id: &NominalId,
        arguments: &[Type],
        spans: &[Span],
    ) -> bool {
        let owner = format!("type '{}'", id.name);
        let span_of = |index: usize| {
            spans
                .get(index)
                .or_else(|| spans.last())
                .copied()
                .unwrap_or_else(Span::dummy)
        };
        let mut valid = true;
        for (index, argument) in arguments.iter().enumerate() {
            if *argument == Type::Error || self.types.has_word_form(argument) {
                continue;
            }
            // A `Nothing` (the type of `null` alone) is every type's.
            if matches!(argument, Type::Nothing)
                || matches!(argument, Type::Nullable(inner) if **inner == Type::Nothing)
            {
                continue;
            }
            valid = false;
            self.errors.push(TypeError::TypeArgumentNotAnObject {
                argument: argument.clone(),
                owner: owner.clone(),
                help: Some(not_an_object_help(argument)),
                span: span_of(index),
            });
        }
        if !valid {
            return false;
        }
        let parameters = self.types.nominal_parameters(id).to_vec();
        for (index, (parameter, argument)) in parameters.iter().zip(arguments).enumerate() {
            let Some(bound) = &parameter.upper_bound else {
                continue;
            };
            let bound = bound.substitute(arguments);
            if *argument == Type::Error || argument.is_assignable_in(&bound, &self.types) {
                continue;
            }
            valid = false;
            let help = self.bound_help(argument, &bound);
            self.errors.push(TypeError::UnsatisfiedTypeBound {
                argument: argument.clone(),
                parameter: parameter.name.clone(),
                bound,
                owner: owner.clone(),
                help,
                span: span_of(index),
            });
        }
        valid
    }

    /// The help of `E4021` for `argument` against the type bound `bound` (D13 of
    /// `generic-classes`): numbers and strings implement no interface yet.
    pub(super) fn bound_help(&self, argument: &Type, bound: &Type) -> Option<String> {
        let scalar =
            argument.is_number() || matches!(argument, Type::Char | Type::Bool | Type::String);
        if scalar && bound.is_interface() {
            return Some(
                "numbers and strings implement 'Comparable' and other interfaces once the collections land; compare them with '<' directly"
                    .to_string(),
            );
        }
        None
    }
}

/// Where a class's type parameter sits in a member's declared type that a word cannot fill
/// (D5): inside a list, a struct, an enum, a box, a share, a reference or a function type.
fn word_cannot_fill(ty: &Type, inside: bool) -> bool {
    match ty {
        Type::Parameter(parameter) => inside && parameter.is_class_parameter(),
        Type::Nullable(inner) => word_cannot_fill(inner, inside),
        // A class's or an interface's arguments are words.
        Type::Class { arguments, .. } | Type::Interface { arguments, .. } => arguments
            .iter()
            .any(|argument| word_cannot_fill(argument, inside)),
        Type::List(inner) | Type::Heap(inner) | Type::Rc(inner) | Type::Reference { inner, .. } => {
            word_cannot_fill(inner, true)
        }
        Type::Struct { arguments, .. } | Type::Enum { arguments, .. } => arguments
            .iter()
            .any(|argument| word_cannot_fill(argument, true)),
        Type::Fn { params, ret, .. } => {
            params.iter().any(|param| word_cannot_fill(param, true)) || word_cannot_fill(ret, true)
        }
        _ => false,
    }
}

impl TypeChecker {
    /// Reports `E4044` for each declared type of a member of the generic class or interface
    /// `class` (its constructor's parameters, its properties, its member functions' parameters
    /// and results, private ones included) where one of its type parameters sits inside a
    /// list, a struct, an enum, a box, a share or a function type (D5): such a type is laid
    /// out or called per argument, which a class compiled once over words cannot do. One walk
    /// of each declared type.
    pub(super) fn check_member_declared_types(&mut self, class: &prism_ast::ClassDecl) {
        if class.type_parameters.is_empty() {
            return;
        }
        let mut written: Vec<&prism_ast::types::Type> = Vec::new();
        if let Some(constructor) = &class.constructor {
            written.extend(
                constructor
                    .params
                    .iter()
                    .map(|parameter| &parameter.param.ty),
            );
        }
        for member in &class.members {
            match member {
                prism_ast::ClassMember::Property(property) => written.extend(property.ty.iter()),
                prism_ast::ClassMember::Function(member) => {
                    written.extend(member.function.params.iter().map(|param| &param.ty));
                    written.extend(member.function.return_type.iter());
                }
                _ => {}
            }
        }
        for ty in written {
            let lowered = self.lower_type(ty);
            if word_cannot_fill(&lowered, false) {
                self.errors.push(TypeError::InvalidClassDeclaration {
                    message: format!(
                        "'{}': a type parameter of a class inside a list, a struct, a box or a function type in a member's declared type is not supported yet",
                        lowered
                    ),
                    help: Some(
                        "declare an extension function, which is instantiated per type argument, or take a 'fun interface' over the parameter instead of a function type"
                            .to_string(),
                    ),
                    span: ty.span,
                });
            }
        }
    }
}
