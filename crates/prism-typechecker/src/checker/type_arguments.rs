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
use prism_typed_tree::{ExpressionId, ExpressionKind};

/// What a type argument without a word form is, for the help of `E4048` (D4): why its values
/// are not objects yet, and what to write instead.
pub(super) fn not_an_object_help(argument: &Type) -> String {
    match argument {
        Type::Nullable(inner) => not_an_object_help(inner),
        Type::Struct { .. } => format!(
            "a struct is not an object yet, so a '{}' cannot be a type argument of a class; declare it as a data class",
            argument
        ),
        Type::Enum { .. } => format!(
            "an enum is not an object yet, so a '{}' cannot be a type argument of a class",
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

    /// The help of `E4021` for `argument` against the type bound `bound`.
    pub(super) fn bound_help(&self, _argument: &Type, _bound: &Type) -> Option<String> {
        None
    }
}

/// Where a class's type parameter sits in a member's declared type that a word cannot fill
/// (D5 of `generic-classes`, relaxed for top-level function types by D13 of
/// `shared-function-values`): inside a struct, an enum, a box, a share, a reference, or inside a
/// function type that is itself a type argument of a class or interface (such as
/// `List<(T) -> Unit>`, whose erased element reads cannot know the adapter form).
fn word_cannot_fill(ty: &Type, inside_non_word: bool, inside_object_arg: bool) -> bool {
    match ty {
        Type::Parameter(parameter) => inside_non_word && parameter.is_class_parameter(),
        Type::Nullable(inner) => word_cannot_fill(inner, inside_non_word, inside_object_arg),
        // A class's or an interface's arguments are words, but a function type over `T` inside
        // an erased container's type argument (`List<(T) -> Unit>`, `Box<(T) -> Unit>`) cannot be
        // adapted at container boundaries.
        Type::Class { arguments, .. } | Type::Interface { arguments, .. } => arguments
            .iter()
            .any(|argument| word_cannot_fill(argument, inside_non_word, true)),
        Type::Heap(inner) | Type::Rc(inner) | Type::Reference { inner, .. } => {
            word_cannot_fill(inner, true, inside_object_arg)
        }
        Type::Struct { arguments, .. } | Type::Enum { arguments, .. } => arguments
            .iter()
            .any(|argument| word_cannot_fill(argument, true, inside_object_arg)),
        Type::Fn { params, ret, .. } => {
            let nested = inside_non_word || inside_object_arg;
            params
                .iter()
                .any(|param| word_cannot_fill(param, nested, inside_object_arg))
                || word_cannot_fill(ret, nested, inside_object_arg)
        }
        _ => false,
    }
}

/// Where a type occurs, for variance (D8): a parameter type is an in-position, a result, a
/// `val`'s type and the supertype list are out-positions, a `var`'s type is both.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Position {
    Out,
    In,
    Both,
}

impl Position {
    fn flip(self) -> Position {
        match self {
            Position::Out => Position::In,
            Position::In => Position::Out,
            Position::Both => Position::Both,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Position::Out => "out",
            Position::In => "in",
            Position::Both => "invariant",
        }
    }
}

/// A declared type the walk visits: whether a word must fill it (D5, members only), and its
/// position for variance, `None` where variance is not checked (a private member, a plain
/// constructor parameter).
struct Declared<'a> {
    written: &'a prism_ast::types::Type,
    member: bool,
    position: Option<Position>,
    /// A `vararg` parameter, whose value is a list of the written type.
    vararg: bool,
    /// For a private member's type, its key and position: not checked, but a violation makes
    /// the member private to `this`.
    private: Option<(String, Position)>,
}

fn is_private(visibility: Option<prism_ast::Visibility>) -> bool {
    visibility == Some(prism_ast::Visibility::Private)
}

impl TypeChecker {
    /// Checks the declared types of the generic class or interface `class` in one walk of
    /// each (D5 and D8): its constructor's parameters, its properties, its member functions'
    /// parameters and results (private ones included) and its supertype list.
    ///
    /// D5: `E4044` where one of its type parameters sits inside a list, a struct, an enum, a
    /// box, a share or a function type in a member's declared type: such a type is laid out or
    /// called per argument, which a class compiled once over words cannot do.
    ///
    /// D8: `E4049` where a parameter declared `out` occurs in an in-position, or one declared
    /// `in` in an out-position; an argument of an `in` parameter flips the position and of an
    /// invariant one makes it both. Private members and types annotated `@UnsafeVariance` are
    /// not checked, as in Kotlin.
    pub(super) fn check_member_declared_types(&mut self, class: &prism_ast::ClassDecl) {
        if class.type_parameters.is_empty() {
            return;
        }
        let variance = class
            .type_parameters
            .iter()
            .any(|parameter| parameter.variance != prism_ast::Variance::Invariant);
        let property = |is_var: bool, private: bool| {
            (variance && !private).then_some(if is_var {
                Position::Both
            } else {
                Position::Out
            })
        };
        let private_property = |name: &str, is_var: bool, private: bool| {
            (variance && private).then(|| {
                (
                    name.to_string(),
                    if is_var {
                        Position::Both
                    } else {
                        Position::Out
                    },
                )
            })
        };
        let mut declared: Vec<Declared> = Vec::new();
        if let Some(constructor) = &class.constructor {
            for parameter in &constructor.params {
                let position = parameter.property.and_then(|modifier| {
                    property(modifier.is_var, is_private(modifier.visibility))
                });
                let private = parameter.property.and_then(|modifier| {
                    private_property(
                        &parameter.param.name,
                        modifier.is_var,
                        is_private(modifier.visibility),
                    )
                });
                declared.push(Declared {
                    written: &parameter.param.ty,
                    member: true,
                    position,
                    vararg: parameter.param.is_vararg,
                    private,
                });
            }
        }
        for member in &class.members {
            match member {
                prism_ast::ClassMember::Property(decl) => {
                    if let Some(written) = &decl.ty {
                        declared.push(Declared {
                            written,
                            member: true,
                            position: property(decl.is_var, is_private(decl.visibility)),
                            vararg: false,
                            private: private_property(
                                &decl.name,
                                decl.is_var,
                                is_private(decl.visibility),
                            ),
                        });
                    }
                }
                prism_ast::ClassMember::Function(member) => {
                    let private = member.visibility_written
                        && member.function.visibility == prism_ast::Visibility::Private;
                    let checked = variance && !private;
                    let key = format!("{}()", member.function.name);
                    let unchecked =
                        |position: Position| (variance && private).then(|| (key.clone(), position));
                    declared.extend(member.function.params.iter().map(|param| Declared {
                        written: &param.ty,
                        member: true,
                        position: checked.then_some(Position::In),
                        vararg: param.is_vararg,
                        private: unchecked(Position::In),
                    }));
                    declared.extend(member.function.return_type.iter().map(|written| Declared {
                        written,
                        member: true,
                        position: checked.then_some(Position::Out),
                        vararg: false,
                        private: unchecked(Position::Out),
                    }));
                }
                _ => {}
            }
        }
        if variance {
            declared.extend(class.supertypes.iter().map(|supertype| Declared {
                written: &supertype.ty,
                member: false,
                position: Some(Position::Out),
                vararg: false,
                private: None,
            }));
        }
        for Declared {
            written,
            member,
            position,
            vararg,
            private,
        } in declared
        {
            let unsafe_variance = written
                .annotations
                .iter()
                .any(|annotation| annotation.name == prism_ast::UNSAFE_VARIANCE_ANNOTATION);
            let position = position.filter(|_| !unsafe_variance);
            if !member && position.is_none() {
                continue;
            }
            let lowered = self.lower_type(written);
            // The occurrences inside a type argument written `@UnsafeVariance` are not checked
            // (D16 of `kotlin-collections`).
            let checked = without_unsafe_variance(&lowered, written);
            if let Some((key, at)) = private {
                if !unsafe_variance && self.violates_variance(&checked, at) {
                    let id = self.class_id(class);
                    self.private_to_this.insert((id, key));
                }
            }
            // A `vararg` parameter's value is a list of its written type.
            let filled = if vararg {
                Type::list_of(lowered.clone())
            } else {
                lowered.clone()
            };
            if member && word_cannot_fill(&filled, false, false) {
                self.errors.push(TypeError::InvalidClassDeclaration {
                    message: format!(
                        "'{}': a type parameter of a class inside a struct, an enum, a box, a reference, or a function type in a class or interface type argument is not supported yet",
                        filled
                    ),
                    help: Some(
                        "declare an extension function, which is instantiated per type argument, or use a class or interface over the parameter"
                            .to_string(),
                    ),
                    span: written.span,
                });
            }
            if let Some(position) = position {
                self.check_variance_in(&checked, &lowered, position, written.span);
            }
        }
    }

    /// Whether an occurrence in `ty`, at `position`, of a class's type parameter contradicts
    /// its declared variance: what [`Self::check_variance_in`] reports, without reporting it.
    fn violates_variance(&self, ty: &Type, position: Position) -> bool {
        match ty {
            Type::Parameter(parameter) if parameter.is_class_parameter() => matches!(
                (parameter.variance, position),
                (prism_ast::Variance::Out, Position::In | Position::Both)
                    | (prism_ast::Variance::In, Position::Out | Position::Both)
            ),
            Type::Nullable(inner) => self.violates_variance(inner, position),
            Type::Class { id, arguments } | Type::Interface { id, arguments } => {
                let variances: Vec<prism_ast::Variance> = self
                    .types
                    .nominal_parameters(id)
                    .iter()
                    .map(|parameter| parameter.variance)
                    .collect();
                arguments.iter().enumerate().any(|(index, argument)| {
                    let inner = match variances.get(index) {
                        Some(prism_ast::Variance::Out) => position,
                        Some(prism_ast::Variance::In) => position.flip(),
                        _ => Position::Both,
                    };
                    self.violates_variance(argument, inner)
                })
            }
            Type::Fn { params, ret, .. } => {
                params
                    .iter()
                    .any(|param| self.violates_variance(param, position.flip()))
                    || self.violates_variance(ret, position)
            }
            Type::Heap(inner) | Type::Rc(inner) | Type::Reference { inner, .. } => {
                self.violates_variance(inner, Position::Both)
            }
            Type::Struct { arguments, .. } | Type::Enum { arguments, .. } => arguments
                .iter()
                .any(|argument| self.violates_variance(argument, Position::Both)),
            _ => false,
        }
    }

    /// Reports `E4007` when `receiver`, the receiver of a use at `span` of the member keyed
    /// `key` of the class `id`, is not `this` and the member is private to `this` (D8): read
    /// or written through another reference, a value of another argument could reach it.
    pub(super) fn check_private_to_this(
        &mut self,
        id: &NominalId,
        key: &str,
        receiver: ExpressionId,
        span: Span,
    ) {
        if self.private_to_this.is_empty()
            || !self
                .private_to_this
                .contains(&(id.clone(), key.to_string()))
        {
            return;
        }
        let this_local = match self.env.lookup(super::THIS).map(|symbol| &symbol.kind) {
            Some(crate::scope::SymbolKind::Variable { local, .. }) => *local,
            _ => None,
        };
        let mut node = receiver;
        loop {
            match self.builder.kind(node) {
                ExpressionKind::Local(local) if Some(*local) == this_local => return,
                ExpressionKind::Share { place } => node = *place,
                ExpressionKind::Coerce {
                    value,
                    kind: prism_typed_tree::CoercionKind::Upcast,
                } => node = *value,
                _ => break,
            }
        }
        self.errors.push(TypeError::PrivateToThis {
            member: key.trim_end_matches("()").to_string(),
            class: id.name.clone(),
            span,
        });
    }

    /// Reports `E4049` for each occurrence in `ty`, part of the declared type `whole`, of a
    /// class's type parameter whose declared variance its position contradicts.
    fn check_variance_in(&mut self, ty: &Type, whole: &Type, position: Position, span: Span) {
        match ty {
            Type::Parameter(parameter) if parameter.is_class_parameter() => {
                let declared = match parameter.variance {
                    prism_ast::Variance::Out if position != Position::Out => "out",
                    prism_ast::Variance::In if position != Position::In => "in",
                    _ => return,
                };
                self.errors.push(TypeError::VarianceConflict {
                    parameter: parameter.name.clone(),
                    declared,
                    position: position.name(),
                    ty: whole.clone(),
                    help: Some(
                        "make the member private, or annotate the type '@UnsafeVariance' when no value of another argument can reach it"
                            .to_string(),
                    ),
                    span,
                });
            }
            Type::Nullable(inner) => self.check_variance_in(inner, whole, position, span),
            Type::Class { id, arguments } | Type::Interface { id, arguments } => {
                let variances: Vec<prism_ast::Variance> = self
                    .types
                    .nominal_parameters(id)
                    .iter()
                    .map(|parameter| parameter.variance)
                    .collect();
                for (index, argument) in arguments.iter().enumerate() {
                    let inner = match variances.get(index) {
                        Some(prism_ast::Variance::Out) => position,
                        Some(prism_ast::Variance::In) => position.flip(),
                        _ => Position::Both,
                    };
                    self.check_variance_in(argument, whole, inner, span);
                }
            }
            Type::Fn { params, ret, .. } => {
                for param in params {
                    self.check_variance_in(param, whole, position.flip(), span);
                }
                self.check_variance_in(ret, whole, position, span);
            }
            Type::Heap(inner) | Type::Rc(inner) | Type::Reference { inner, .. } => {
                self.check_variance_in(inner, whole, Position::Both, span)
            }
            Type::Struct { arguments, .. } | Type::Enum { arguments, .. } => {
                for argument in arguments {
                    self.check_variance_in(argument, whole, Position::Both, span);
                }
            }
            _ => {}
        }
    }
}

/// `lowered`, the lowering of `written`, with each part that `written` annotates
/// `@UnsafeVariance` replaced by the error type, which the variance walks pass over (D16 of
/// `kotlin-collections`). The two are walked together while their shapes agree.
fn without_unsafe_variance(lowered: &Type, written: &prism_ast::types::Type) -> Type {
    use prism_ast::types::TypeKind;
    if written
        .annotations
        .iter()
        .any(|annotation| annotation.name == prism_ast::UNSAFE_VARIANCE_ANNOTATION)
    {
        return Type::Error;
    }
    match (lowered, &written.kind) {
        (Type::Nullable(inner), TypeKind::Nullable(written)) => {
            Type::Nullable(Box::new(without_unsafe_variance(inner, written)))
        }
        (Type::Class { id, arguments }, TypeKind::Named { type_args, .. })
            if arguments.len() == type_args.len() =>
        {
            Type::Class {
                id: id.clone(),
                arguments: arguments
                    .iter()
                    .zip(type_args)
                    .map(|(argument, written)| without_unsafe_variance(argument, written))
                    .collect(),
            }
        }
        (Type::Interface { id, arguments }, TypeKind::Named { type_args, .. })
            if arguments.len() == type_args.len() =>
        {
            Type::Interface {
                id: id.clone(),
                arguments: arguments
                    .iter()
                    .zip(type_args)
                    .map(|(argument, written)| without_unsafe_variance(argument, written))
                    .collect(),
            }
        }
        (
            Type::Fn {
                is_compose,
                receiver,
                params,
                ret,
            },
            TypeKind::Function {
                receiver: written_receiver,
                params: written_params,
                return_type: written_ret,
                ..
            },
        ) => {
            let offset = usize::from(*receiver && written_receiver.is_some());
            if params.len() == offset + written_params.len() {
                let mut stripped = Vec::with_capacity(params.len());
                if let (true, Some(w_recv)) = (*receiver, written_receiver) {
                    stripped.push(match &params[0] {
                        Type::Reference { mutable, inner } => Type::Reference {
                            mutable: *mutable,
                            inner: Box::new(without_unsafe_variance(inner, &w_recv.ty)),
                        },
                        other => without_unsafe_variance(other, &w_recv.ty),
                    });
                }
                for (param, w_param) in params[offset..].iter().zip(written_params) {
                    stripped.push(without_unsafe_variance(param, w_param));
                }
                Type::Fn {
                    is_compose: *is_compose,
                    receiver: *receiver,
                    params: stripped,
                    ret: Box::new(without_unsafe_variance(ret, written_ret)),
                }
            } else {
                lowered.clone()
            }
        }
        _ => lowered.clone(),
    }
}
