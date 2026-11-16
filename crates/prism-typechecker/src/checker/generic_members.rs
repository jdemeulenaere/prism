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

/// The type a use of a member records for the declared type `declared`, under the class's
/// arguments `arguments` (D3): the word, `Any?`, for a word position, and the substituted type
/// otherwise, which lowers like the declared one since a class's arguments are erased.
pub(super) fn recorded_type(declared: &Type, arguments: &[Type]) -> Type {
    if is_word_position(declared) {
        nullable_any()
    } else {
        declared.substitute(arguments)
    }
}

/// `Any?`, the word a type-parameter position holds (D2).
pub(super) fn nullable_any() -> Type {
    Type::Nullable(Box::new(Type::Any))
}

/// Whether `ty` is a word as a class's or an interface's type parameter is: the parameter or
/// its nullable, which is `Any?` in the bodies compiled once (D11).
fn is_class_word(ty: &Type) -> bool {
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
        let own = given.len() == parameters.len()
            && given.iter().zip(parameters).all(
                |(argument, parameter)| matches!(argument, Type::Parameter(p) if p == parameter),
            );
        (!own).then_some(given)
    }

    /// The type arguments a value of type `reached` gives the class or interface `owner`, its
    /// supertype or itself: `None` when `owner` has no type parameters or `reached` is written
    /// without arguments.
    pub(super) fn arguments_toward(&self, reached: &Type, owner: &NominalId) -> Option<Vec<Type>> {
        let reached = match peel_indirection(reached) {
            Type::Nullable(inner) => peel_indirection(inner),
            other => other,
        };
        let (id, arguments) = match reached {
            Type::Class { id, arguments } | Type::Interface { id, arguments } => (id, arguments),
            _ => return None,
        };
        let parameters = self.types.nominal_parameters(owner);
        if parameters.is_empty() || arguments.is_empty() {
            return None;
        }
        Some(if id == owner {
            arguments.clone()
        } else {
            let map = self.types.supertype_arguments(id, owner)?;
            map.iter()
                .map(|argument| argument.substitute(arguments))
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
    pub(super) fn into_word(&mut self, value: ExpressionId) -> ExpressionId {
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
}

impl TypeChecker {
    /// Whether the node `id` is a value read out of a word position (D3): a coercion of a word
    /// or of a share of one, a temporary that no place is moved out of.
    pub(super) fn is_word_read(&self, id: ExpressionId) -> bool {
        matches!(
            self.builder.kind(id),
            ExpressionKind::Coerce {
                kind: CoercionKind::Unbox | CoercionKind::Upcast,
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
        self.into_word(id)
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
