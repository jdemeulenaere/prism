//! Uses of the members of generic classes and interfaces (D3 of `generic-classes`).
//!
//! A generic class is compiled once: a parameter, property or result its declaration writes
//! with one of its own type parameters (a *word position*) holds a word whatever the type
//! argument. The checker decides every crossing by the declared position alone, never by the
//! call site:
//!
//! - **into a word position** (an argument, a property write), the value, checked against the
//!   type the use substitutes, is converted to the word: a box for a scalar, the reference
//!   for an object, nothing for a word (D3);
//! - **out of a word position** (a call's result, a property read) into a position of another
//!   type, the word is unboxed, checked, to the substituted type;
//! - **word to word** (the class's own `T` in its body) needs no node.
//!
//! Compile-time cost: one substitution per use of a member (linear in its signature) and at
//! most one node per argument and result.

use super::ownership::peel_indirection;
use super::TypeChecker;
use crate::types::{NominalId, Type};
use prism_ast::Span;
use prism_typed_tree::{CoercionKind, ExpressionId, ExpressionKind};

/// Whether `declared`, a type a member of a generic class or interface declares, is a word
/// position: one of the declaration's type parameters, or its nullable (D3).
pub(super) fn is_word_position(declared: &Type) -> bool {
    match declared {
        Type::Parameter(parameter) => parameter.is_class_parameter(),
        Type::Nullable(inner) => is_word_position(inner),
        _ => false,
    }
}

/// Whether `declared` is a function type (or nullable of one) whose parameter or return types
/// contain a class/interface type parameter position (D13 of `shared-function-values`).
pub(super) fn is_generic_function_position(declared: &Type) -> bool {
    match declared {
        Type::Nullable(inner) => is_generic_function_position(inner),
        Type::Fn { params, ret, .. } => {
            params.iter().any(has_erased_position) || has_erased_position(ret)
        }
        _ => false,
    }
}

/// Whether `ty` is a word position or a function type containing one.
pub(super) fn has_erased_position(ty: &Type) -> bool {
    is_word_position(ty) || is_generic_function_position(ty)
}

/// The compiled calling form of a member's declared type `declared` under the class's type
/// arguments `arguments` (D3 of `generic-classes`, D13 of `shared-function-values`):
/// - a word position (`T`, `T?`) is `Any?`;
/// - a function type (or nullable function type) erases its parameter and return word positions
///   recursively;
/// - everything else is `declared.substitute(arguments)`.
pub(super) fn erased_member_type(declared: &Type, arguments: &[Type]) -> Type {
    match declared {
        _ if is_word_position(declared) => nullable_any(),
        Type::Nullable(inner) => erased_member_type(inner, arguments).nullable(),
        Type::Fn {
            is_compose,
            receiver,
            params,
            ret,
        } => Type::Fn {
            is_compose: *is_compose,
            receiver: *receiver,
            params: params
                .iter()
                .map(|param| erased_member_type(param, arguments))
                .collect(),
            ret: Box::new(erased_member_type(ret, arguments)),
        },
        _ => declared.substitute(arguments),
    }
}

/// The type a use of a member records for the declared type `declared`, under the class's
/// arguments `arguments` (D3 of `generic-classes`, D13 of `shared-function-values`).
pub(super) fn recorded_type(declared: &Type, arguments: &[Type]) -> Type {
    erased_member_type(declared, arguments)
}

/// Whether `a` and `b` have the exact same compiled calling form without needing an adapter or
/// boxing/unboxing check: identical types, two class-word forms (`T`, `T?`, `Any?`), or two
/// function types whose parameters and return types have the same calling form recursively.
pub(super) fn same_calling_form(a: &Type, b: &Type) -> bool {
    if a == b || *a == Type::Error || *b == Type::Error {
        return true;
    }
    let a_class_word = *a == nullable_any() || is_class_word(a);
    let b_class_word = *b == nullable_any() || is_class_word(b);
    if a_class_word && b_class_word {
        return true;
    }
    match (a, b) {
        (Type::Nullable(ai), Type::Nullable(bi)) => same_calling_form(ai, bi),
        (
            Type::Fn {
                is_compose: ac,
                params: ap,
                ret: ar,
                ..
            },
            Type::Fn {
                is_compose: bc,
                params: bp,
                ret: br,
                ..
            },
        ) => {
            ac == bc
                && ap.len() == bp.len()
                && ap.iter().zip(bp).all(|(x, y)| same_calling_form(x, y))
                && same_calling_form(ar, br)
        }
        _ => false,
    }
}

/// `Any?`, the word a type-parameter position holds (D2).
pub(super) fn nullable_any() -> Type {
    Type::Nullable(Box::new(Type::Any))
}

/// Whether `ty` is a word as a class's or an interface's type parameter is: the parameter or
/// its nullable, which is `Any?` in the bodies compiled once (D11).
pub(super) fn is_class_word(ty: &Type) -> bool {
    match ty {
        Type::Parameter(parameter) => parameter.is_class_parameter(),
        Type::Nullable(inner) => is_class_word(inner),
        _ => false,
    }
}

/// Whether `ty` is a value of a function's type parameter, or its nullable: a type each
/// instance of the function resolves.
fn is_function_parameter(ty: &Type) -> bool {
    match ty {
        Type::Parameter(parameter) => !parameter.is_class_parameter(),
        Type::Nullable(inner) => is_function_parameter(inner),
        _ => false,
    }
}

impl TypeChecker {
    /// The type arguments a member that the class or interface `owner` declares sees on a
    /// value of type `reached` (D6): `reached`'s own arguments when it is `owner`, else the
    /// arguments it gives `owner` through the supertype map, substituted. `None` when `owner`
    /// has no type parameters, when `reached` is written without arguments, and when the
    /// arguments are `owner`'s own parameters (a use in its body, where a word meets a word).
    pub(super) fn member_arguments(&self, reached: &Type, owner: &NominalId) -> Option<Vec<Type>> {
        let given = self.arguments_toward(reached, owner)?;
        let parameters = self.types.nominal_parameters(owner);
        // Two classes' parameters of one name and index compare equal, so the arguments are
        // the owner's own parameters only when they also bound and vary alike: a subclass's
        // `T : Named` given to its superclass's `T` is substituted, its bound with it.
        let own = given.len() == parameters.len()
            && given.iter().zip(parameters).all(|(argument, parameter)| {
                matches!(argument, Type::Parameter(p) if p == parameter
                    && p.upper_bound == parameter.upper_bound
                    && p.variance == parameter.variance
                    && p.is_word == parameter.is_word)
            });
        (!own).then_some(given)
    }

    /// The type an argument of type `found` is matched as against the declared `pattern`, for
    /// inference: when `pattern` names a generic class or interface and `found` is a subtype of
    /// it, under the same references and nullables, the supertype with the arguments `found`
    /// gives it (D6 and D7 of `generic-classes`), so that a `Labeled<Int>` given for a `Box<T>`
    /// makes `T` an `Int`, as in Kotlin. One memoized lookup of the supertype map.
    pub(super) fn supertype_found_for_pattern(&self, pattern: &Type, found: &Type) -> Type {
        match (pattern, found) {
            (Type::Reference { inner: pattern, .. }, Type::Reference { mutable, inner }) => {
                Type::Reference {
                    mutable: *mutable,
                    inner: Box::new(self.supertype_found_for_pattern(pattern, inner)),
                }
            }
            (Type::Nullable(pattern), Type::Nullable(inner)) => {
                self.supertype_found_for_pattern(pattern, inner).nullable()
            }
            (Type::Reference { inner: pattern, .. } | Type::Nullable(pattern), _) => {
                self.supertype_found_for_pattern(pattern, found)
            }
            (
                Type::Class { id: wanted, .. } | Type::Interface { id: wanted, .. },
                Type::Class { id, .. } | Type::Interface { id, .. },
            ) if wanted != id && !self.types.nominal_parameters(wanted).is_empty() => {
                match (
                    self.object_type(wanted),
                    self.arguments_toward(found, wanted),
                ) {
                    (Type::Class { id, .. }, Some(arguments)) => Type::Class { id, arguments },
                    (Type::Interface { id, .. }, Some(arguments)) => {
                        Type::Interface { id, arguments }
                    }
                    _ => found.clone(),
                }
            }
            (Type::Interface { id: wanted, .. }, found)
                if wanted.is_comparable() && found.is_comparable_builtin() =>
            {
                Type::Interface {
                    id: wanted.clone(),
                    arguments: vec![found.clone()],
                }
            }
            _ => found.clone(),
        }
    }

    /// The type arguments a value of type `reached` gives the class or interface `owner`, its
    /// supertype or itself: `None` when `owner` has no type parameters or `reached` is written
    /// without arguments.
    pub(super) fn arguments_toward(&self, reached: &Type, owner: &NominalId) -> Option<Vec<Type>> {
        let reached = match peel_indirection(reached) {
            Type::Nullable(inner) => peel_indirection(inner),
            other => other,
        };
        if reached.is_comparable_builtin() && owner.is_comparable() {
            return Some(vec![reached.clone()]);
        }
        let (id, arguments) = match reached {
            Type::Class { id, arguments } | Type::Interface { id, arguments } => (id, arguments),
            _ => return None,
        };
        let parameters = self.types.nominal_parameters(owner);
        // A type written without its arguments, which only the compiler writes, gives none.
        if parameters.is_empty()
            || (arguments.is_empty() && !self.types.nominal_parameters(id).is_empty())
        {
            return None;
        }
        Some(if id == owner {
            arguments.clone()
        } else {
            let map = self.types.supertype_arguments(id, owner)?;
            map.iter()
                .map(|argument| match argument {
                    // A star given for a bounded parameter of the receiver's class stands for a
                    // value of that bound (Kotlin's `Pen<*>` is a `Holder<out Animal>`).
                    Type::Parameter(parameter)
                        if parameter.upper_bound.as_deref().is_some_and(|bound| {
                            !bound.mentions_parameter()
                        }) && arguments
                            .get(parameter.index as usize)
                            .is_some_and(|given| {
                                matches!(given, Type::Parameter(star) if star.is_star() && star.upper_bound.is_none())
                            }) =>
                    {
                        let mut star = prism_typed_tree::TypeParameter::star();
                        star.upper_bound = parameter.upper_bound.clone();
                        Type::Parameter(star)
                    }
                    _ => argument.substitute(arguments),
                })
                .collect()
        })
    }

    /// Reads the word `word` (a node of type `Any?`, a place when `is_place`) out of a word
    /// position into a value of `target`, the type the use substitutes (D3): nothing for a
    /// word, the checked unbox otherwise. A place is read as a value, never lent: a `Copy`
    /// value is read out of the word in place, anything else from a share of it.
    pub(super) fn read_word(
        &mut self,
        word: ExpressionId,
        target: &Type,
        is_place: bool,
        span: Span,
    ) -> ExpressionId {
        if *target == Type::Error {
            return word;
        }
        let copied = self.is_copy(target);
        // A function's type parameter is resolved by each instance, which reads the word in
        // place and takes a reference only when the type argument is shared.
        let value = if is_place && !copied && !is_function_parameter(target) {
            let ty = self.ty(word);
            self.add(ExpressionKind::Share { place: word }, ty, span)
        } else {
            word
        };
        if target.is_word() && !matches!(target, Type::Any) {
            return value;
        }
        // Another class's parameter is the same word (D11): an upcast that changes no bit.
        if is_class_word(target) {
            // The word is read as a value: a place is shared.
            let value = if self.builder.kind(value).is_place() {
                let ty = self.ty(value);
                self.add(ExpressionKind::Share { place: value }, ty, span)
            } else {
                value
            };
            let kind = ExpressionKind::Coerce {
                value,
                kind: CoercionKind::Upcast,
            };
            return self.add(kind, target.clone(), span);
        }
        let kind = ExpressionKind::Coerce {
            value,
            kind: CoercionKind::Unbox,
        };
        self.add(kind, target.clone(), span)
    }

    /// Converts `value`, a node already checked against the type a use substitutes for a word
    /// position, into the word the position holds (D3): `Any?`.
    pub(super) fn word_of(&mut self, value: ExpressionId) -> ExpressionId {
        let found = self.ty(value);
        let word = nullable_any();
        if found == word || found == Type::Error {
            return value;
        }
        let span = self.builder.span_of(value);
        // A class's own parameter is the word already (D11); a function's is resolved by
        // each instance, which boxes a scalar and passes a reference or a word as it is.
        let kind = if is_class_word(&found) {
            CoercionKind::Upcast
        } else if is_function_parameter(&found)
            || (!found.is_word()
                && self.types.has_word_form(&found)
                && !matches!(found, Type::Nothing))
        {
            // A scalar, a string, an object or the nullable of one: one box to the word.
            CoercionKind::Box
        } else {
            return self.coerce_to(value, &word);
        };
        self.add(ExpressionKind::Coerce { value, kind }, word, span)
    }

    /// Adapts a function value (or nullable of one) `value` to calling form `target` (D13 of
    /// `shared-function-values`): unchanged when equal, `CoercionKind::Subtype` when their
    /// calling forms already match (such as `(T) -> Unit` and `(Any?) -> Unit`), and
    /// `CoercionKind::AdaptFunction` otherwise.
    pub(super) fn adapt_function(
        &mut self,
        value: ExpressionId,
        target: &Type,
        span: Span,
    ) -> ExpressionId {
        let found = self.ty(value);
        if found == *target || found == Type::Error || *target == Type::Error {
            return value;
        }
        if matches!(target, Type::Nullable(_))
            && matches!(
                self.builder.kind(value),
                ExpressionKind::Literal(prism_ast::Literal::Null)
            )
        {
            return self.add(
                ExpressionKind::Literal(prism_ast::Literal::Null),
                target.clone(),
                span,
            );
        }
        let kind = if same_calling_form(&found, target) {
            CoercionKind::Subtype
        } else {
            self.builder.note_adapter();
            CoercionKind::AdaptFunction { borrowing: false }
        };
        self.add(ExpressionKind::Coerce { value, kind }, target.clone(), span)
    }

    /// Unwraps an `AdaptFunction` coercion `id` in place by replacing it with a zero-cost
    /// pass-through `ExpressionKind::Block` of `inner`'s type, so neither `id` nor `inner` is
    /// orphaned in the typed tree and `id` remains a value (not a place).
    pub(super) fn unwrap_adapt_function(
        &mut self,
        id: ExpressionId,
    ) -> Option<(ExpressionId, Type)> {
        if let ExpressionKind::Coerce {
            value: inner,
            kind: CoercionKind::AdaptFunction { .. },
        } = self.builder.kind(id).clone()
        {
            let inner_ty = self.ty(inner);
            let span = self.builder.span_of(id);
            self.builder.replace(
                id,
                ExpressionKind::Block {
                    statements: Vec::new(),
                    tail: Some(inner),
                    close_brace: span,
                },
                inner_ty.clone(),
                span,
            );
            return Some((id, inner_ty));
        }
        None
    }

    /// Converts `value` (checked against its substituted written type) into the ABI form `target`
    /// expected by a generic class/interface member or override (`Any?` word or erased function
    /// type).
    pub(super) fn convert_to_form(
        &mut self,
        value: ExpressionId,
        target: &Type,
        span: Span,
    ) -> ExpressionId {
        let found = self.ty(value);
        if found == *target || found == Type::Error || *target == Type::Error {
            return value;
        }
        if *target == nullable_any() {
            return self.word_of(value);
        }
        if found.is_function_value() && target.is_function_value() {
            return self.adapt_function(value, target, span);
        }
        self.coerce_to(value, target)
    }

    /// Reads `value` (in its member's ABI form — a word or erased function type; a place when
    /// `is_place`) into the substituted written type `written`.
    pub(super) fn read_from_form(
        &mut self,
        value: ExpressionId,
        written: &Type,
        is_place: bool,
        span: Span,
    ) -> ExpressionId {
        let found = self.ty(value);
        if found == *written || found == Type::Error || *written == Type::Error {
            return value;
        }
        if found == nullable_any() {
            return self.read_word(value, written, is_place, span);
        }
        if found.is_function_value() && written.is_function_value() {
            let owned = if is_place && self.builder.kind(value).is_place() {
                self.add(ExpressionKind::Share { place: value }, found, span)
            } else {
                value
            };
            return self.adapt_function(owned, written, span);
        }
        value
    }
}

impl TypeChecker {
    /// Whether the node `id` is a value read out of a word position (D3): a coercion of a word
    /// or of a share of one, a temporary that no place is moved out of.
    pub(super) fn is_word_read(&self, id: ExpressionId) -> bool {
        matches!(
            self.builder.kind(id),
            ExpressionKind::Coerce {
                kind: CoercionKind::Unbox
                    | CoercionKind::Upcast
                    | CoercionKind::AdaptFunction { .. },
                ..
            } | ExpressionKind::Share { .. }
        )
    }
}

/// Whether `ty` is a value of a word type parameter (D6): a class's or an interface's, or a
/// function's that is a word, or the nullable of one.
pub(super) fn is_word_parameter(ty: &Type) -> bool {
    match ty {
        Type::Parameter(parameter) => parameter.is_word,
        Type::Nullable(inner) => is_word_parameter(inner),
        _ => false,
    }
}

/// Whether a value of `ty`, a word type parameter or its nullable, may be `null`: its bound is
/// nullable (`Any?` when none is written).
pub(super) fn may_be_null(ty: &Type) -> bool {
    match ty {
        Type::Parameter(parameter) => matches!(parameter.bound_type(), Type::Nullable(_)),
        Type::Nullable(_) => true,
        _ => false,
    }
}

impl TypeChecker {
    /// The node `id`, a value or place of a word type parameter, as the word `Any?` it holds
    /// (D6): read, a place sharing its word, and converted.
    pub(super) fn word_value(&mut self, id: ExpressionId) -> ExpressionId {
        let id = self.peel_indirection_nodes(id);
        let id = self.consume(id);
        self.word_of(id)
    }

    /// The node `id`, a value or place of a word type parameter, as an `Any` whose members of
    /// `Any` (`toString()`, `hashCode()`, `equals`) are called: the word itself, which the
    /// runtime reads as `null` when it is 0 (D6).
    pub(super) fn any_value(&mut self, id: ExpressionId) -> ExpressionId {
        let word = self.word_value(id);
        let span = self.builder.span_of(word);
        let kind = ExpressionKind::Coerce {
            value: word,
            kind: CoercionKind::Upcast,
        };
        self.add(kind, Type::Any, span)
    }
}

impl TypeChecker {
    /// The node `id`, a value of a type parameter bounded by a class or an interface, as a
    /// value of its bound, whose members are then called on it (D6): read as its word and
    /// unboxed, checked, to the bound. `None` for any other node.
    pub(super) fn bound_receiver(&mut self, id: ExpressionId) -> Option<ExpressionId> {
        let ty = self.ty(id);
        let Type::Parameter(parameter) = peel_indirection(&ty) else {
            return None;
        };
        let bound = parameter.upper_bound.as_deref()?.clone();
        if !matches!(bound, Type::Class { .. } | Type::Interface { .. }) {
            return None;
        }
        let word = self.word_value(id);
        let span = self.builder.span_of(word);
        let kind = ExpressionKind::Coerce {
            value: word,
            kind: CoercionKind::Unbox,
        };
        Some(self.add(kind, bound, span))
    }
}

/// The form a parameter or result of an override takes (D9 of `generic-classes`, D13 of
/// `shared-function-values`): the word where the member it overrides takes one, recursively
/// through function and nullable types, and its written type elsewhere.
fn conventional(base: &Type, written: &Type) -> Type {
    if is_word_position(base) || (base.is_word() && !written.is_word()) {
        return nullable_any();
    }
    match (base, written) {
        (Type::Nullable(b), Type::Nullable(w)) => conventional(b, w).nullable(),
        (
            Type::Fn {
                params: bp,
                ret: br,
                ..
            },
            Type::Fn {
                is_compose,
                receiver,
                params: wp,
                ret: wr,
            },
        ) if bp.len() == wp.len() => Type::Fn {
            is_compose: *is_compose,
            receiver: *receiver,
            params: bp.iter().zip(wp).map(|(b, w)| conventional(b, w)).collect(),
            ret: Box::new(conventional(br, wr)),
        },
        _ => written.clone(),
    }
}

/// Whether a position whose function takes `conventional` and whose callers and body see
/// `written` holds a word that the written type is converted to and from.
pub(super) fn crosses_word(conventional: &Type, written: &Type) -> bool {
    *conventional == nullable_any() && !written.is_word()
}

/// Whether a position whose function takes `conventional` and whose callers and body see
/// `written` crosses between a word or erased function form and a typed form (D9 of
/// `generic-classes`, D13 of `shared-function-values`).
pub(super) fn crosses_form(conventional: &Type, written: &Type) -> bool {
    crosses_word(conventional, written)
        || (conventional.is_function_value()
            && written.is_function_value()
            && !same_calling_form(conventional, written))
}

/// The accessor function type of a class/interface property for table key `key` (`name` for the
/// getter, `name#set` for the setter).
fn property_accessor_type(property: &super::classes::Property, key: &str) -> Option<Type> {
    if key.ends_with(prism_ast::decl::SETTER_SUFFIX) {
        if !property.is_var {
            return None;
        }
        property
            .setter
            .as_ref()
            .map(|setter| setter.symbol.ty())
            .or_else(|| {
                property
                    .ty
                    .clone()
                    .map(|ty| Type::function(false, vec![ty], Type::Unit))
            })
    } else {
        property
            .getter
            .as_ref()
            .map(|getter| getter.symbol.ty())
            .or_else(|| {
                property
                    .ty
                    .clone()
                    .map(|ty| Type::function(false, Vec::new(), ty))
            })
    }
}

impl TypeChecker {
    /// The type of the member keyed `key` that the class or interface `owner`
    /// declares, as its overrides see it: its form once [`TypeChecker::give_override_forms`]
    /// has run for `owner`. Read from the members this file registered, or from the entry of
    /// a class it knows for its contents alone. `Some(None)` for a member without a known
    /// accessor type; `None` when `owner` declares nothing under `key`.
    fn declared_member_type(&self, owner: &NominalId, key: &str) -> Option<Option<Type>> {
        if let Some(member) = self
            .classes
            .get(owner)
            .and_then(|info| super::inheritance::member_with_key(info, key))
        {
            return Some(match member {
                super::classes::Member::Function(function) => Some(function.extension.symbol.ty()),
                super::classes::Member::Property(property) => property_accessor_type(property, key),
            });
        }
        let (ty, _) = self.hidden_member_signatures.get(owner)?.get(key)?;
        Some(Some(ty.clone()))
    }

    /// Whether the member function keyed `key` of the class or interface `id`, an override,
    /// overrides an operator, directly or through other overrides: an override of an
    /// operator member is an operator whether or not it writes `operator` (D13).
    pub(super) fn overrides_operator(&self, id: &NominalId, key: &str) -> bool {
        let mut owner = id.clone();
        // A chain of overrides ends at its introducer; the bound only guards a cycle, which
        // the supertype checks reject.
        for _ in 0..256 {
            let found = self
                .override_candidates(&owner)
                .into_iter()
                .find_map(|candidate| {
                    if let Some(member) = self
                        .classes
                        .get(&candidate)
                        .and_then(|info| super::inheritance::member_with_key(info, key))
                    {
                        return Some(match member {
                            super::classes::Member::Function(function) => (
                                candidate,
                                function.extension.is_operator,
                                function.modifiers.is_override,
                            ),
                            _ => (candidate, false, false),
                        });
                    }
                    let (_, is_override) =
                        self.hidden_member_signatures.get(&candidate)?.get(key)?;
                    let is_operator = self
                        .hidden_operator_members
                        .contains(&(candidate.clone(), key.to_string()));
                    Some((candidate, is_operator, *is_override))
                });
            match found {
                Some((_, true, _)) => return true,
                Some((next, false, true)) => owner = next,
                _ => return false,
            }
        }
        false
    }

    /// The type of the member keyed `key` that an override in `id` overrides: the nearest
    /// declaration in its supertypes (in the order of [`TypeChecker::override_candidates`]),
    /// whether this file registered its members or knows it for its contents alone. `None`
    /// when no supertype declares it or the nearest declaration is not a function.
    fn overridden_type(&self, id: &NominalId, key: &str) -> Option<Type> {
        self.override_candidates(id)
            .into_iter()
            .find_map(|owner| self.declared_member_type(&owner, key))
            .flatten()
    }

    /// Gives the overrides of the class or interface `id` their forms (D9), after those of
    /// its supertypes, each class once: an override takes the form of the member it
    /// overrides, which a chain of overrides carries down. Every file gives every class it
    /// knows the same forms, from the same declarations (the entries of its imports and of
    /// the types they reach), so a caller and the class's own file agree on each function's
    /// form whatever order they meet the classes in (task 10.1).
    pub(super) fn give_override_forms(&mut self, id: &NominalId) {
        if !self.override_forms_given.insert(id.clone()) {
            return;
        }
        let Some(info) = self.classes.get(id) else {
            return;
        };
        let supertypes: Vec<NominalId> = info
            .superclass
            .iter()
            .chain(info.interfaces.iter())
            .cloned()
            .collect();
        for supertype in &supertypes {
            self.give_override_forms(supertype);
        }
        self.apply_override_conventions(id);
    }

    /// Gives each override of the class or interface `id` whose overridden member declares a
    /// type parameter at a parameter or its result the form of that member (D9): its function
    /// takes and gives words there, whatever its declaration writes, so that a call through any
    /// supertype and through its own class pass the same values. Its written signature is kept
    /// in [`TypeChecker::written_views`] for its callers and its body. An override of a class
    /// this file knows for its contents alone has its form recorded among
    /// [`TypeChecker::hidden_member_signatures`], for the overrides below it.
    fn apply_override_conventions(&mut self, id: &NominalId) {
        let Some(info) = self.classes.get(id) else {
            return;
        };
        let overrides: Vec<String> = info
            .members
            .iter()
            .filter(|(name, member)| {
                !name.contains('#')
                    && member.modifiers().is_override
                    && matches!(member, super::classes::Member::Function(_))
            })
            .map(|(name, _)| name.clone())
            .collect();
        let hidden_overrides: Vec<String> = self
            .hidden_member_signatures
            .get(id)
            .map(|members| {
                members
                    .iter()
                    .filter(|(_, (_, is_override))| *is_override)
                    .map(|(name, _)| name.clone())
                    .collect()
            })
            .unwrap_or_default();
        for name in hidden_overrides {
            let Some(base_ty) = self.overridden_type(id, &name) else {
                continue;
            };
            let Some((written, _)) = self
                .hidden_member_signatures
                .get(id)
                .and_then(|members| members.get(&name))
            else {
                continue;
            };
            if let Some(convention) = convention_of(&base_ty, written) {
                if let Some((form, _)) = self
                    .hidden_member_signatures
                    .get_mut(id)
                    .and_then(|members| members.get_mut(&name))
                {
                    *form = convention;
                }
            }
        }
        for name in overrides {
            let Some(base_ty) = self.overridden_type(id, &name) else {
                continue;
            };
            let Some(super::classes::Member::Function(function)) = self
                .classes
                .get(id)
                .and_then(|info| info.members.get(&name))
            else {
                continue;
            };
            let written = function.extension.symbol.ty();
            let Some(convention) = convention_of(&base_ty, &written) else {
                continue;
            };
            let member = prism_typed_tree::hierarchy::member_symbol(&name).to_string();
            let path = function.extension.path(&member);
            self.written_views.insert(path, written);
            if let Some(super::classes::Member::Function(function)) = self
                .classes
                .get_mut(id)
                .and_then(|info| info.members.get_mut(&name))
            {
                if let crate::scope::SymbolKind::Function { fn_type, .. } =
                    &mut function.extension.symbol.kind
                {
                    *fn_type = convention;
                }
            }
        }
        // Overriding properties of function types over a supertype's type parameters (e.g.
        // `override val onEvent: (Int) -> Unit` for `interface Callback<T> { val onEvent: (T) -> Unit }`)
        // take the introducer's erased function form on their getter and setter accessors (D13 of
        // `shared-function-values`).
        let property_overrides: Vec<String> = self
            .classes
            .get(id)
            .map(|info| {
                info.members
                    .iter()
                    .filter(|(name, member)| {
                        !name.contains('#')
                            && member.modifiers().is_override
                            && matches!(member, super::classes::Member::Property(_))
                    })
                    .map(|(name, _)| name.clone())
                    .collect()
            })
            .unwrap_or_default();
        for name in property_overrides {
            let setter_key = super::properties::setter_name(&name);
            let base_accessors = self.override_candidates(id).into_iter().find_map(|owner| {
                if let Some(super::classes::Member::Property(base)) = self
                    .classes
                    .get(&owner)
                    .and_then(|info| info.members.get(&name))
                {
                    return Some((
                        base.getter.as_ref().map(|g| g.symbol.ty()),
                        base.setter.as_ref().map(|s| s.symbol.ty()),
                    ));
                }
                let hidden = self.hidden_member_signatures.get(&owner)?;
                let getter = hidden.get(&name).map(|(ty, _)| ty.clone());
                let setter = hidden.get(&setter_key).map(|(ty, _)| ty.clone());
                (getter.is_some() || setter.is_some()).then_some((getter, setter))
            });
            let Some((base_getter_ty, base_setter_ty)) = base_accessors else {
                continue;
            };
            let current = match self
                .classes
                .get(id)
                .and_then(|info| info.members.get(&name))
            {
                Some(super::classes::Member::Property(prop)) => (
                    prop.getter.as_ref().map(|g| (g.path(&name), g.symbol.ty())),
                    prop.setter.as_ref().map(|s| {
                        let setter_member = super::properties::setter_name(&name);
                        (s.path(&setter_member), s.symbol.ty())
                    }),
                ),
                _ => continue,
            };
            if let (Some(base_ty), Some((path, written))) = (&base_getter_ty, current.0) {
                let is_fn_ret = matches!(&written, Type::Fn { ret, .. } if ret.is_function_value());
                if is_fn_ret {
                    if let Some(convention) = convention_of(base_ty, &written) {
                        self.written_views.insert(path, written);
                        if let Some(super::classes::Member::Property(prop)) = self
                            .classes
                            .get_mut(id)
                            .and_then(|info| info.members.get_mut(&name))
                        {
                            if let Some(getter) = &mut prop.getter {
                                if let crate::scope::SymbolKind::Function { fn_type, .. } =
                                    &mut getter.symbol.kind
                                {
                                    *fn_type = convention;
                                }
                            }
                        }
                    }
                }
            }
            if let (Some(base_ty), Some((path, written))) = (&base_setter_ty, current.1) {
                let is_fn_param = matches!(&written, Type::Fn { params, .. } if params.first().is_some_and(Type::is_function_value));
                if is_fn_param {
                    if let Some(convention) = convention_of(base_ty, &written) {
                        self.written_views.insert(path, written);
                        if let Some(super::classes::Member::Property(prop)) = self
                            .classes
                            .get_mut(id)
                            .and_then(|info| info.members.get_mut(&name))
                        {
                            if let Some(setter) = &mut prop.setter {
                                if let crate::scope::SymbolKind::Function { fn_type, .. } =
                                    &mut setter.symbol.kind
                                {
                                    *fn_type = convention;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The form of an override written `written` whose overridden member's form is `base` (D9),
/// when it differs from what is written: the word at each position where the base takes one.
fn convention_of(base: &Type, written: &Type) -> Option<Type> {
    let (
        Type::Fn {
            params: base_params,
            ret: base_ret,
            ..
        },
        Type::Fn {
            is_compose,
            receiver,
            params,
            ret,
        },
    ) = (base, written)
    else {
        return None;
    };
    if base_params.len() != params.len() {
        return None;
    }
    let convention = Type::Fn {
        is_compose: *is_compose,
        receiver: *receiver,
        params: base_params
            .iter()
            .zip(params)
            .map(|(base, written)| conventional(base, written))
            .collect(),
        ret: Box::new(conventional(base_ret, ret)),
    };
    (convention != *written).then_some(convention)
}

/// Where the positions of the thunks the checker writes start: past any source text.
pub(super) const THUNK_POSITIONS: usize = 1 << 40;

/// A thunk the checker synthesizes for a class's interface table (D9 of `generic-classes`),
/// together with the implementing supertype its body forwards to when the class inherits the
/// implementation rather than declaring it itself.
#[derive(Debug, Clone)]
pub(crate) struct PendingThunk {
    pub(crate) declaration: prism_ast::FunctionDecl,
    pub(crate) target_owner: Option<(NominalId, NominalId, String)>,
}

/// The machine form of a member's signature `ty`: its types as the stages after the type
/// checker see them, a class's parameters the word (D9).
fn machine_form(ty: &Type) -> Type {
    ty.lowered_classes()
}

/// A written type for `ty`, for a declaration the checker writes.
fn written_type(ty: &Type, span: Span) -> prism_ast::types::Type {
    use prism_ast::types::{FunctionTypeReceiver, Type as Written, TypeKind};
    match ty {
        Type::Nullable(inner) => Written::nullable(written_type(inner, span), span),
        Type::Reference { mutable, inner } => Written::new(
            TypeKind::Reference {
                mutable: *mutable,
                inner: Box::new(written_type(inner, span)),
            },
            span,
        ),
        Type::Class { id, arguments }
        | Type::Interface { id, arguments }
        | Type::Struct { id, arguments }
        | Type::Enum { id, arguments } => {
            if arguments.is_empty() {
                Written::named(id.name.clone(), span)
            } else {
                Written::generic(
                    id.name.clone(),
                    arguments
                        .iter()
                        .map(|argument| written_type(argument, span))
                        .collect(),
                    span,
                )
            }
        }
        Type::Fn {
            is_compose,
            receiver,
            params,
            ret,
        } => {
            let (recv, rest) = if *receiver && !params.is_empty() {
                let r = match &params[0] {
                    Type::Reference { mutable, inner } => FunctionTypeReceiver {
                        mutable: *mutable,
                        ty: written_type(inner, span),
                    },
                    other => FunctionTypeReceiver {
                        mutable: false,
                        ty: written_type(other, span),
                    },
                };
                (Some(Box::new(r)), &params[1..])
            } else {
                (None, params.as_slice())
            };
            Written::new(
                TypeKind::Function {
                    is_compose: *is_compose,
                    receiver: recv,
                    params: rest.iter().map(|p| written_type(p, span)).collect(),
                    return_type: Box::new(written_type(ret, span)),
                },
                span,
            )
        }
        Type::Unit => Written::new(TypeKind::Unit, span),
        Type::Bool => Written::named("Boolean", span),
        Type::Parameter(p) if p.is_star() => Written::new(TypeKind::Star, span),
        other => Written::named(other.to_string(), span),
    }
}

/// Synthesizes an AST expression converting `expr` from `from` to `to` inside a joining-class
/// thunk (word unboxes, nullable function checks, and function wrappers).
fn thunk_convert_expr(
    expr: prism_ast::expr::Expr,
    from: &Type,
    to: &Type,
    depth: usize,
    span: Span,
) -> prism_ast::expr::Expr {
    use prism_ast::expr::{BinaryOp, CallArg, ClosureParameter, Expr, ExprKind, Literal};
    use prism_ast::statement::{Block, Statement, StatementKind};
    if same_calling_form(from, to) || from == to {
        return expr;
    }
    if from.is_word() && !to.is_word() && !is_word_position(to) {
        return Expr::new(
            ExprKind::Cast {
                expr: Box::new(expr),
                ty: written_type(to, span),
                safe: false,
            },
            span,
        );
    }
    if to.is_word() && !from.is_word() {
        return expr;
    }
    if let (Type::Nullable(fi), Type::Nullable(ti)) = (from, to) {
        let var_name = format!("t#n{}", depth);
        let let_stmt = Statement::new(
            StatementKind::Local {
                is_var: false,
                name: var_name.clone(),
                ty: None,
                initializer: expr,
                delegate: None,
            },
            span,
        );
        let cond = Expr::new(
            ExprKind::Binary {
                op: BinaryOp::NotEq,
                left: Box::new(Expr::new(ExprKind::Ident(var_name.clone()), span)),
                right: Box::new(Expr::new(ExprKind::Literal(Literal::Null), span)),
            },
            span,
        );
        let converted = thunk_convert_expr(
            Expr::new(ExprKind::Ident(var_name), span),
            fi,
            ti,
            depth + 1,
            span,
        );
        let if_expr = Expr::new(
            ExprKind::If {
                cond: Box::new(cond),
                then_branch: Box::new(converted),
                else_branch: Some(Box::new(Expr::new(ExprKind::Literal(Literal::Null), span))),
            },
            span,
        );
        return Expr::new(
            ExprKind::Block(Block {
                statements: vec![let_stmt],
                tail: Some(Box::new(if_expr)),
                span,
                close_brace: span,
            }),
            span,
        );
    }
    if let (
        Type::Fn {
            receiver: from_receiver,
            params: fp,
            ret: fr,
            ..
        },
        Type::Fn {
            receiver: to_receiver,
            params: tp,
            ret: tr,
            ..
        },
    ) = (from, to)
    {
        if *from_receiver == *to_receiver && fp.len() == tp.len() {
            let fn_name = format!("t#f{}", depth);
            let needs_bind = !matches!(expr.kind, ExprKind::Ident(_));
            let callee_name = match &expr.kind {
                ExprKind::Ident(name) => name.clone(),
                _ => fn_name.clone(),
            };
            let is_receiver = *to_receiver && !tp.is_empty();
            let param_start = usize::from(is_receiver);
            let explicit_count = tp.len() - param_start;
            let mut closure_params = Vec::with_capacity(explicit_count);
            let mut call_args = Vec::with_capacity(explicit_count);
            // When `is_receiver` is true, `params[0]` is `this` inside the receiver lambda.
            // Calling `callee_name(arg1, ...)` with `explicit_count` arguments (`fp.len() - 1`)
            // routes through `calls.rs::call_receiver_value_with_this`, forwarding `this`
            // (shared or mutable) as the receiver automatically.
            for (i, (from_p, to_p)) in tp[param_start..]
                .iter()
                .zip(fp[param_start..].iter())
                .enumerate()
            {
                let p_name = format!("a{}_{}", depth, i);
                closure_params.push(ClosureParameter {
                    name: p_name.clone(),
                    ty: Some(written_type(from_p, span)),
                    span,
                    destructured: None,
                });
                let arg = thunk_convert_expr(
                    Expr::new(ExprKind::Ident(p_name), span),
                    from_p,
                    to_p,
                    depth + 1,
                    span,
                );
                call_args.push(CallArg {
                    name: None,
                    value: arg,
                    span,
                    is_trailing_lambda: false,
                    is_spread: false,
                });
            }
            let inner_call = Expr::new(
                ExprKind::Call {
                    callee: Box::new(Expr::new(ExprKind::Ident(callee_name), span)),
                    type_arguments: Vec::new(),
                    args: call_args,
                },
                span,
            );
            let body_tail = thunk_convert_expr(inner_call, fr, tr, depth + 1, span);
            let closure = Expr::new(
                ExprKind::Closure {
                    params: closure_params,
                    arrow: (explicit_count > 0).then_some(span),
                    body: Block {
                        statements: Vec::new(),
                        tail: Some(Box::new(body_tail)),
                        span,
                        close_brace: span,
                    },
                },
                span,
            );
            // Inside any synthesized `Block` or nested position (`needs_bind || depth > 0`), bind
            // the closure to an explicitly typed `val` so `check_expr` sees the exact `to` type
            // (preserving `is_compose`, `receiver`, parameter types, and return coercions).
            if needs_bind || depth > 0 {
                let mut statements = Vec::new();
                if needs_bind {
                    statements.push(Statement::new(
                        StatementKind::Local {
                            is_var: false,
                            name: fn_name,
                            ty: None,
                            initializer: expr,
                            delegate: None,
                        },
                        span,
                    ));
                }
                let result_name = format!("t#r{}", depth);
                statements.push(Statement::new(
                    StatementKind::Local {
                        is_var: false,
                        name: result_name.clone(),
                        ty: Some(written_type(to, span)),
                        initializer: closure,
                        delegate: None,
                    },
                    span,
                ));
                return Expr::new(
                    ExprKind::Block(Block {
                        statements,
                        tail: Some(Box::new(Expr::new(ExprKind::Ident(result_name), span))),
                        span,
                        close_brace: span,
                    }),
                    span,
                );
            }
            return closure;
        }
    }
    expr
}

/// Whether the lowered member form `implemented` already matches `introduced` without needing
/// a joining-class thunk: an un-inferred expression body (`Type::Error`) matches a concrete
/// non-word, non-function position (such as `Unit` on `override fun add(i: Int, e: Int) = ...`),
/// while word and function positions still require exact matches.
fn same_member_form(implemented: &Type, introduced: &Type) -> bool {
    match (implemented, introduced) {
        (Type::Error, other) if !other.is_word() && !other.is_function_value() => true,
        (
            Type::Fn {
                is_compose: ic,
                receiver: ir,
                params: ip,
                ret: iret,
            },
            Type::Fn {
                is_compose: jc,
                receiver: jr,
                params: jp,
                ret: jret,
            },
        ) => {
            ic == jc
                && ir == jr
                && ip.len() == jp.len()
                && ip.iter().zip(jp).all(|(a, b)| same_member_form(a, b))
                && same_member_form(iret, jret)
        }
        _ => implemented == introduced,
    }
}

impl TypeChecker {
    /// The signature, in its machine form, with which the class or interface `owner`
    /// declares the member keyed `key` (function, property getter, or property `#set`).
    fn member_form(&self, owner: &NominalId, key: &str) -> Option<Type> {
        let info = self.classes.get(owner)?;
        let prop_name = key
            .strip_suffix(prism_ast::decl::SETTER_SUFFIX)
            .unwrap_or(key);
        match info.members.get(prop_name)? {
            super::classes::Member::Function(function) if prop_name == key => {
                Some(machine_form(&function.extension.symbol.ty()))
            }
            super::classes::Member::Property(property) => {
                property_accessor_type(property, key).map(|ty| machine_form(&ty))
            }
            _ => None,
        }
    }

    /// The interface among `interface` and those it extends that declares the member keyed
    /// `key`: the introducer whose form an interface call passes.
    fn interface_introducer(&self, interface: &NominalId, key: &str) -> Option<NominalId> {
        let declares = |candidate: &NominalId| {
            self.classes
                .get(candidate)
                .is_some_and(|info| super::inheritance::member_with_key(info, key).is_some())
        };
        if declares(interface) {
            return Some(interface.clone());
        }
        self.types
            .implemented_interfaces(interface)
            .into_iter()
            .find(|candidate| declares(candidate))
    }

    /// Whether the class `id` implements the member keyed `key` of its interface `introducer`
    /// by a class's or another interface's member whose form or caller-tracking differs from
    /// the introducer's.
    fn forms_differ(&self, id: &NominalId, key: &str, introducer: &NominalId) -> bool {
        let prism_typed_tree::hierarchy::Implementation::Declared(owner) =
            self.types.implementation(id, key)
        else {
            return false;
        };
        if &owner == introducer {
            return false;
        }
        if self.member_tracks_caller(&owner, key) != self.member_tracks_caller(introducer, key) {
            return true;
        }
        match (
            self.known_member_form(&owner, key),
            self.known_member_form(introducer, key),
        ) {
            (Some(implemented), Some(introduced)) => !same_member_form(&implemented, &introduced),
            _ => false,
        }
    }

    /// The machine form of the member function keyed `key` (named `name`) of `owner`, whether
    /// this file registered its members or knows it for its contents alone.
    fn known_member_form(&self, owner: &NominalId, key: &str) -> Option<Type> {
        self.member_form(owner, key).or_else(|| {
            let (ty, _) = self.hidden_member_signatures.get(owner)?.get(key)?;
            Some(machine_form(ty))
        })
    }

    /// The members the class `id` joins in two forms (D9): a member of an interface the class
    /// implements, filled by a class's or another interface's member whose form or
    /// caller-tracking is not the interface's, unless its superclass joined them already.
    fn joined_members(&self, id: &NominalId) -> Vec<(String, NominalId)> {
        // A class that lists no interface joins nothing its superclass did not, unless it
        // overrides an interface default method inherited by its superclass (which can adopt
        // a different interface's form or caller-tracking than the default's).
        let superclass = self.types.superclass(id).cloned();
        let overrides_interface_default = superclass.as_ref().is_some_and(|superclass| {
            self.classes.get(id).is_some_and(|info| {
                info.members.keys().any(|key| {
                    matches!(
                        self.types.implementation(superclass, key),
                        prism_typed_tree::hierarchy::Implementation::Declared(owner)
                            if self.types.is_interface(&owner)
                    )
                })
            })
        });
        if !overrides_interface_default
            && self
                .types
                .class_hierarchy(id)
                .is_none_or(|hierarchy| hierarchy.interfaces.is_empty())
        {
            return Vec::new();
        }
        let mut thunks: Vec<(String, NominalId)> = Vec::new();
        for interface in self.types.implemented_interfaces(id) {
            for key in self.types.interface_table(&interface) {
                let Some(introducer) = self.interface_introducer(&interface, &key) else {
                    continue;
                };
                if thunks.contains(&(key.clone(), introducer.clone()))
                    || !self.forms_differ(id, &key, &introducer)
                {
                    continue;
                }
                let joined_above = superclass.as_ref().is_some_and(|superclass| {
                    let super_impl = self.types.implementation(superclass, &key);
                    let same_or_class_owner = match &super_impl {
                        prism_typed_tree::hierarchy::Implementation::Declared(owner)
                            if self.types.is_interface(owner) =>
                        {
                            self.types.implementation(id, &key) == super_impl
                        }
                        _ => true,
                    };
                    same_or_class_owner
                        && self
                            .types
                            .implemented_interfaces(superclass)
                            .contains(&introducer)
                        && self.forms_differ(superclass, &key, &introducer)
                });
                if !joined_above {
                    thunks.push((key, introducer));
                }
            }
        }
        thunks
    }

    /// Records the thunks of another file's class `id` (D9): the members it joins in two
    /// forms, found by the rule its own file used, so that the tables this file lays out for
    /// a subclass of it fill those positions with its thunks, which its own unit defines.
    pub(super) fn record_imported_thunks(&mut self, id: &NominalId) {
        let thunks = self.joined_members(id);
        if thunks.is_empty() {
            return;
        }
        if let Some(mut hierarchy) = self.types.class_hierarchy(id).cloned() {
            hierarchy.thunks = thunks;
            self.types.set_class_hierarchy(id, hierarchy);
        }
    }

    /// Records the members the class `id` joins in two forms and writes their thunks (D9),
    /// [`Self::joined_members`]. Each thunk takes the interface's form, converts, and calls the
    /// member through the class's table.
    pub(super) fn record_thunks(&mut self, id: &NominalId) {
        let thunks = self.joined_members(id);
        if thunks.is_empty() {
            return;
        }
        let mut declarations = Vec::new();
        let mut built = Vec::new();
        let written: usize = self.pending_thunks.values().map(Vec::len).sum();
        for (key, introducer) in thunks {
            let index = written + declarations.len();
            if let Some(pending) = self.thunk_declaration(id, &key, &introducer, index) {
                declarations.push(pending);
                built.push((key, introducer));
            }
        }
        if !built.is_empty() {
            if let Some(mut hierarchy) = self.types.class_hierarchy(id).cloned() {
                hierarchy.thunks = built;
                self.types.set_class_hierarchy(id, hierarchy);
            }
            self.pending_thunks.insert(id.clone(), declarations);
        }
    }

    /// The declaration of the thunk of the class `id` for the member keyed `key` that
    /// `introducer` introduces: `fun <Class>.<member>#as(<Interface>)(...)`, taking the
    /// introducer's form with the class's arguments substituted, and calling the member with
    /// each word unboxed, checked, to the type the class gives it.
    fn thunk_declaration(
        &self,
        id: &NominalId,
        key: &str,
        introducer: &NominalId,
        index: usize,
    ) -> Option<PendingThunk> {
        use prism_ast::expr::{CallArg, Expr, ExprKind};
        use prism_ast::statement::{Block, Statement, StatementKind};
        let member = super::inheritance::member_with_key(self.classes.get(introducer)?, key)?;
        let arguments = self
            .types
            .supertype_arguments(id, introducer)
            .map(|arguments| arguments.as_ref().clone())
            .unwrap_or_default();
        // A position of its own, past any source text, so that its item is its own.
        let start = THUNK_POSITIONS + index;
        let span = Span {
            start,
            end: start,
            line: 1,
            column: 1,
        };
        // A generic class's thunk takes its receiver with the class's own type parameters
        // (`C<T, ...>`), so its body checks once over words with `T` in scope, just as the
        // class's own member functions do.
        let receiver_ty = match self.own_object_type(id) {
            Type::Class { arguments, .. } if arguments.is_empty() => {
                prism_ast::types::Type::named(id.name.clone(), span)
            }
            Type::Class { arguments, .. } => prism_ast::types::Type::generic(
                id.name.clone(),
                arguments
                    .iter()
                    .map(|argument| written_type(argument, span))
                    .collect(),
                span,
            ),
            _ => return None,
        };
        let (is_compose, thunk_params, ret_ty, body, target_member) = match member {
            super::classes::Member::Function(declared) => {
                let name = prism_typed_tree::hierarchy::member_symbol(key);
                let Type::Fn {
                    is_compose,
                    params,
                    ret,
                    ..
                } = declared.extension.symbol.ty()
                else {
                    return None;
                };
                let given: Vec<Type> = params
                    .iter()
                    .map(|param| param.substitute(&arguments))
                    .collect();
                let given_ret = ret.substitute(&arguments);
                let mut thunk_params = Vec::new();
                let mut call_args = Vec::new();
                for (index, (param, given)) in params.iter().zip(&given).enumerate() {
                    let parameter = format!("value{}", index);
                    let declared_ty = if is_generic_function_position(param) {
                        erased_member_type(param, &arguments)
                    } else if (is_word_position(param) || param.is_word())
                        && !is_word_position(given)
                    {
                        nullable_any()
                    } else {
                        given.clone()
                    };
                    thunk_params.push(prism_ast::Param {
                        annotations: Vec::new(),
                        name: parameter.clone(),
                        ty: written_type(&declared_ty, span),
                        inline_modifier: prism_ast::InlineModifier::None,
                        default_value: None,
                        is_vararg: false,
                        span,
                    });
                    let read = Expr::new(ExprKind::Ident(parameter), span);
                    let value = thunk_convert_expr(read, &declared_ty, given, 0, span);
                    call_args.push(CallArg {
                        name: None,
                        value,
                        span,
                        is_trailing_lambda: false,
                        is_spread: false,
                    });
                }
                let ret_ty = if is_generic_function_position(&ret) {
                    erased_member_type(&ret, &arguments)
                } else if is_word_position(&ret) || ret.is_word() {
                    nullable_any()
                } else {
                    given_ret.clone()
                };
                let call = Expr::new(
                    ExprKind::Call {
                        callee: Box::new(Expr::new(ExprKind::Ident(name.to_string()), span)),
                        type_arguments: Vec::new(),
                        args: call_args,
                    },
                    span,
                );
                let body_expr = thunk_convert_expr(call, &given_ret, &ret_ty, 100, span);
                (
                    is_compose,
                    thunk_params,
                    ret_ty,
                    prism_ast::FunctionBody::Expr(body_expr),
                    name.to_string(),
                )
            }
            super::classes::Member::Property(declared) => {
                let is_setter = key.ends_with(prism_ast::decl::SETTER_SUFFIX);
                let prop_name = key
                    .strip_suffix(prism_ast::decl::SETTER_SUFFIX)
                    .unwrap_or(key);
                if is_setter {
                    let param = declared
                        .setter
                        .as_ref()
                        .and_then(|s| match s.symbol.ty() {
                            Type::Fn { params, .. } => params.into_iter().next(),
                            _ => None,
                        })
                        .or_else(|| declared.ty.clone())?;
                    let given = param.substitute(&arguments);
                    let declared_ty = if is_generic_function_position(&param) {
                        erased_member_type(&param, &arguments)
                    } else if (is_word_position(&param) || param.is_word())
                        && !is_word_position(&given)
                    {
                        nullable_any()
                    } else {
                        given.clone()
                    };
                    let parameter = "value0".to_string();
                    let thunk_params = vec![prism_ast::Param {
                        annotations: Vec::new(),
                        name: parameter.clone(),
                        ty: written_type(&declared_ty, span),
                        inline_modifier: prism_ast::InlineModifier::None,
                        default_value: None,
                        is_vararg: false,
                        span,
                    }];
                    let read = Expr::new(ExprKind::Ident(parameter), span);
                    let converted = thunk_convert_expr(read, &declared_ty, &given, 0, span);
                    let assign = Statement::new(
                        StatementKind::Assign {
                            target: Expr::new(
                                ExprKind::MemberAccess {
                                    target: Box::new(Expr::new(ExprKind::This, span)),
                                    member: prop_name.to_string(),
                                    is_safe_nav: false,
                                },
                                span,
                            ),
                            value: converted,
                        },
                        span,
                    );
                    let body = prism_ast::FunctionBody::Block(Block {
                        statements: vec![assign],
                        tail: None,
                        span,
                        close_brace: span,
                    });
                    (false, thunk_params, Type::Unit, body, prop_name.to_string())
                } else {
                    let (is_compose, ret) = declared
                        .getter
                        .as_ref()
                        .and_then(|g| match g.symbol.ty() {
                            Type::Fn {
                                is_compose, ret, ..
                            } => Some((is_compose, *ret)),
                            _ => None,
                        })
                        .or_else(|| declared.ty.clone().map(|ty| (false, ty)))?;
                    let given_ret = ret.substitute(&arguments);
                    let ret_ty = if is_generic_function_position(&ret) {
                        erased_member_type(&ret, &arguments)
                    } else if is_word_position(&ret) || ret.is_word() {
                        nullable_any()
                    } else {
                        given_ret.clone()
                    };
                    let read = Expr::new(
                        ExprKind::MemberAccess {
                            target: Box::new(Expr::new(ExprKind::This, span)),
                            member: prop_name.to_string(),
                            is_safe_nav: false,
                        },
                        span,
                    );
                    let body_expr = thunk_convert_expr(read, &given_ret, &ret_ty, 100, span);
                    (
                        is_compose,
                        Vec::new(),
                        ret_ty,
                        prism_ast::FunctionBody::Expr(body_expr),
                        prop_name.to_string(),
                    )
                }
            }
        };
        let target_owner = match self.types.implementation(id, key) {
            prism_typed_tree::hierarchy::Implementation::Declared(owner) if owner != *id => {
                Some((id.clone(), owner, target_member))
            }
            _ => None,
        };
        let declaration = prism_ast::FunctionDecl {
            annotations: Vec::new(),
            context: None,
            visibility: prism_ast::Visibility::Public,
            is_compose,
            is_inline: false,
            is_operator: false,
            receiver: Some(Box::new(prism_ast::Receiver {
                ty: receiver_ty,
                mode: prism_ast::ReceiverMode::Consuming,
                span,
            })),
            name: format!(
                "{}#as({})",
                prism_typed_tree::hierarchy::thunk_member_name(key),
                introducer.name
            ),
            type_parameters: Vec::new(),
            params: thunk_params,
            return_type: Some(written_type(&ret_ty, span)),
            body: Some(body),
            library: None,
            span,
        };
        Some(PendingThunk {
            declaration,
            target_owner,
        })
    }
}
