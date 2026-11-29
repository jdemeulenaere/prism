//! Type tests and casts (`uniform-words` D7 to D9): `e is T`, `e !is T`, `e as T`, `e as? T`.
//!
//! A value of type `Any` or `Any?` is a word, whose type the program can ask for and read:
//!
//! - **`e is T`** and **`e !is T`** are a `Boolean`. `e` is an `Any` or an `Any?`, or a
//!   reference to one, read in place and never moved; `T` is a type with a word form, or the
//!   nullable of one. No fact follows: the operand keeps its type.
//! - **`e as T`**, when `e` is assignable to `T`, is that conversion and nothing more (`1.5 as
//!   Any`), and **`e as? T`** the same value as a `T?`. Otherwise a cast is an **unbox** of a
//!   word, checked when the program runs: `e as T` has the type `T`, and `e as? T` the type
//!   `T?`, giving `null` where `as` fails.
//! - **What a cast does to its operand** is what reading a field of that type out of the word
//!   would: a `Copy` type (a number, a character, a boolean) is copied out and the word stays
//!   usable, also through a reference; a share or a word is not `Copy`, so the operand is
//!   consumed, as a by-value argument is: a local moves, and a field, an element or a borrow is
//!   `E4017` with help naming `.clone()`.
//!
//! A test or cast that cannot be checked is `E4039` ([`TypeError::InvalidTypeTest`]): its
//! operand is not a word, or its type has no word form.

use super::ownership::{is_move_leaf, Site};
use super::{Origin, TypeChecker};
use crate::error::{InvalidTypeTestReason, TypeError};
use crate::types::{Type, TypeRelations};
use prism_ast::{Expr, ExprKind, Span};
use prism_typed_tree::{CoercionKind, ExpressionId, ExpressionKind};

impl TypeChecker {
    /// `operand is ty`, or `operand !is ty` when `negated` (D8): a type-test node of type
    /// `Boolean` over the operand read in place.
    pub(super) fn infer_type_test(
        &mut self,
        operand: &Expr,
        ty: &prism_ast::types::Type,
        negated: bool,
        span: Span,
    ) -> ExpressionId {
        let operator = if negated { "!is" } else { "is" };
        self.check_annotation_names(ty);
        let target = self.lower_type(ty);
        let value = self.with_origin(Origin::Value, |c| c.infer_declared_read(operand));
        let value = self.peel_reference_nodes(value);
        // A value of a word type parameter is tested as the word it holds (D6 of
        // `generic-classes`).
        let value = if super::generic_members::is_word_parameter(&self.ty(value)) {
            self.word_value(value)
        } else {
            value
        };
        let found = self.ty(value);
        if found == Type::Error || target == Type::Error {
            return self.error_node(vec![value], span);
        }
        if !self.is_checkable(operator, &found, &target, operand.span, ty.span) {
            return self.error_node(vec![value], span);
        }
        // A class's arguments are tested only as stars or as the operand implies them (D16 of
        // `generic-classes`); a star the operand implies narrows to the argument it implies.
        let target = match self.tested_arguments(operator, &found, &target, ty.span) {
            Some(target) => target,
            None => return self.error_node(vec![value], span),
        };
        let kind = ExpressionKind::TypeTest {
            value,
            target: target.clone(),
            negated,
        };
        let node = self.add(kind, Type::Bool, span);
        // An object's test gives its path the type (D17 of `interfaces-and-inheritance`).
        self.record_type_test(node, value, &target, negated);
        node
    }

    /// `operand as ty`, or `operand as? ty` when `safe` (D7): the plain conversion when the
    /// operand is assignable to the type (wrapped as a nullable for a safe cast), and otherwise
    /// an unbox coercion over a word, read in place when the cast's type is `Copy` and consumed
    /// otherwise.
    pub(super) fn infer_cast(
        &mut self,
        operand: &Expr,
        ty: &prism_ast::types::Type,
        safe: bool,
        span: Span,
    ) -> ExpressionId {
        let operator = if safe { "as?" } else { "as" };
        self.check_annotation_names(ty);
        let target = self.lower_type(ty);
        // The operand is inferred where it is: what the cast does to it is decided below.
        let value = self.with_origin(Origin::Value, |c| c.infer_read(operand));
        let found = self.ty(value);
        if found == Type::Error || target == Type::Error {
            return self.error_node(vec![value], span);
        }
        // A place's move waited for this decision, as a leaf's does where a value is checked
        // against a type.
        let deferred_move = is_move_leaf(operand) || matches!(operand.kind, ExprKind::This);
        // `e as T` with `e` assignable to `T` is that conversion alone, and `e as? T` the
        // same value as a `T?`: a cast that cannot fail, as in Kotlin.
        if found.is_assignable_in(&target, &self.types) {
            let converted = self.with_origin(Origin::Value, |c| {
                c.fit(operand, value, &target, Site::Value, deferred_move)
            });
            return match safe {
                true => self.coerce_to(converted, &target.nullable()),
                false => converted,
            };
        }
        // Otherwise the cast reads a word, through the references around it.
        let mut word = &found;
        while let Type::Reference { inner, .. } = word {
            word = inner;
        }
        let word = word.clone();
        if !self.is_checkable(operator, &word, &target, operand.span, ty.span) {
            return self.error_node(vec![value], span);
        }
        // A cast to a function type cannot check erased generic class/interface arguments inside
        // its signature (`(MutableState<String>) -> Unit`, `(List<Int>) -> Int`, `(Box<String>) -> Int`):
        // reject non-star erased arguments consistently with `is` (D1 of `shared-function-values`).
        let target = if target.is_function_value() {
            match self.tested_arguments(operator, &word, &target, ty.span) {
                Some(target) => target,
                None => return self.error_node(vec![value], span),
            }
        } else {
            target
        };
        // The code after `p as T` knows that `p` is a `T` (D17 of
        // `interfaces-and-inheritance`).
        if !safe {
            self.record_cast(value, &target);
        }
        let (kind, result) = if safe {
            (CoercionKind::UnboxOrNull, target.nullable())
        } else {
            (CoercionKind::Unbox, target)
        };
        let value = if self.is_copy(&result) {
            // A `Copy` value is read out of the word, which stays where it is.
            self.peel_reference_nodes(value)
        } else if result.is_shared_value() && self.builder.kind(value).is_place() {
            // A cast to a class or to `String` gives another reference to the object the word
            // holds, and leaves the word where it is (D3 and D16 of `classes`, D14 of
            // `strings-as-objects`): the word is cloned, and the clone is what the cast
            // consumes.
            self.infer_clone_call(value, false, &[], operand.span)
        } else {
            // A share or a word is the word itself: the operand is consumed as a value of
            // its own type is, so a local moves and a borrow, a field or an element is
            // `E4017`.
            self.with_origin(Origin::Value, |c| {
                c.fit(operand, value, &word, Site::Value, deferred_move)
            })
        };
        self.add(ExpressionKind::Coerce { value, kind }, result, span)
    }

    /// The type a test of an operand of type `found` checks for `target` (D16 of
    /// `generic-classes`): `target` itself when it is not a class or an interface with
    /// arguments; else with each star the operand implies replaced by the argument it implies.
    /// An argument that is neither a star nor implied is `E4039`, and gives `None`. An argument
    /// is implied when the operand's type is a class or an interface that the tested class
    /// reaches through its supertypes, giving it the parameter itself, with that argument.
    fn tested_arguments(
        &mut self,
        operator: &'static str,
        found: &Type,
        target: &Type,
        span: Span,
    ) -> Option<Type> {
        let (nullable, inner) = match target {
            Type::Nullable(inner) => (true, inner.as_ref()),
            other => (false, other),
        };
        let (id, arguments, interface) = match inner {
            Type::Class { id, arguments } if !arguments.is_empty() => (id, arguments, false),
            Type::Interface { id, arguments } if !arguments.is_empty() => (id, arguments, true),
            Type::Fn { .. } => {
                if !self.check_function_tested_parts(operator, target, inner, span) {
                    return None;
                }
                return Some(target.clone());
            }
            _ => return Some(target.clone()),
        };
        // The arguments the operand implies, by the tested class's parameter.
        let operand = match found {
            Type::Nullable(inner) => inner.as_ref(),
            other => other,
        };
        let mut implied: Vec<Option<Type>> = vec![None; arguments.len()];
        if let Type::Class {
            id: operand_id,
            arguments: operand_arguments,
        }
        | Type::Interface {
            id: operand_id,
            arguments: operand_arguments,
        } = operand
        {
            let map = if operand_id == id {
                Some(
                    (0..arguments.len())
                        .map(|index| {
                            self.types
                                .nominal_parameters(id)
                                .get(index)
                                .map_or(Type::Error, crate::types::TypeParameter::as_type)
                        })
                        .collect::<Vec<_>>(),
                )
            } else {
                self.types
                    .supertype_arguments(id, operand_id)
                    .map(|map| map.as_ref().clone())
            };
            for (given, operand_argument) in map.iter().flatten().zip(operand_arguments) {
                if let Type::Parameter(parameter) = given {
                    if parameter.is_class_parameter() && !operand_argument.is_star() {
                        if let Some(slot) = implied.get_mut(parameter.index as usize) {
                            *slot = Some(operand_argument.clone());
                        }
                    }
                }
            }
        }
        let mut tested = Vec::with_capacity(arguments.len());
        for (argument, implied) in arguments.iter().zip(implied) {
            match implied {
                Some(implied) if argument.is_star() || *argument == implied => tested.push(implied),
                _ if argument.is_star() || *argument == Type::Error => {
                    tested.push(argument.clone())
                }
                _ => {
                    let star = Type::Class {
                        id: id.clone(),
                        arguments: vec![Type::star(); arguments.len()],
                    };
                    let star = if interface {
                        Type::Interface {
                            id: id.clone(),
                            arguments: vec![Type::star(); arguments.len()],
                        }
                    } else {
                        star
                    };
                    self.errors.push(TypeError::InvalidTypeTest {
                        operator,
                        reason: InvalidTypeTestReason::ErasedArgument {
                            argument: argument.clone(),
                            star,
                        },
                        span,
                    });
                    return None;
                }
            }
        }
        let tested = if interface {
            Type::Interface {
                id: id.clone(),
                arguments: tested,
            }
        } else {
            Type::Class {
                id: id.clone(),
                arguments: tested,
            }
        };
        Some(if nullable { tested.nullable() } else { tested })
    }

    /// Whether a test or cast of an operand of type `found`, references peeled, for the type
    /// `target` can be checked (D9): the operand is a word and the type has a word form.
    /// Reports `E4039` otherwise, at the operand or at the type.
    fn is_checkable(
        &mut self,
        operator: &'static str,
        found: &Type,
        target: &Type,
        operand_span: Span,
        target_span: Span,
    ) -> bool {
        // An object of a class or an interface type is tested as the word that refers to it
        // (D16 of `interfaces-and-inheritance`).
        let object = |ty: &Type| {
            let inner = match ty {
                Type::Nullable(inner) => inner.as_ref(),
                other => other,
            };
            matches!(inner, Type::Class { .. } | Type::Interface { .. })
        };
        if !found.is_word() && !object(found) {
            self.errors.push(TypeError::InvalidTypeTest {
                operator,
                reason: InvalidTypeTestReason::OperandNotAWord(found.clone()),
                span: operand_span,
            });
            return false;
        }
        let payload = match target {
            Type::Nullable(inner) => inner.as_ref(),
            other => other,
        };
        let reason = match payload {
            _ if self.types.has_word_form(target) => return true,
            Type::Class { .. } | Type::Interface { .. } => return true,
            // A type parameter does not exist when the program runs.
            Type::Parameter(parameter) => {
                InvalidTypeTestReason::TypeParameter(parameter.name.clone())
            }
            // A reference is no value at all.
            Type::Reference { .. } => InvalidTypeTestReason::NoWordForm(target.clone()),
            // A share whose contents may carry loans, and a function value or a keeper, a
            // share of which would: an `Any` never holds one, so sharing it is no help.
            _ if self.types.carries_loans(payload) => {
                InvalidTypeTestReason::MayHoldBorrows(target.clone())
            }
            _ => InvalidTypeTestReason::NoWordForm(target.clone()),
        };
        self.errors.push(TypeError::InvalidTypeTest {
            operator,
            reason,
            span: target_span,
        });
        false
    }

    /// Recursively checks the parameter, receiver, and return types inside a tested/cast function
    /// type: any generic class or interface argument that is not a star (`*`) is erased at run
    /// time and rejected with `E4039`, and any un-reified type parameter is rejected likewise.
    fn check_function_tested_parts(
        &mut self,
        operator: &'static str,
        whole: &Type,
        part: &Type,
        span: Span,
    ) -> bool {
        match part {
            Type::Nullable(inner)
            | Type::Reference { inner, .. }
            | Type::Heap(inner)
            | Type::Rc(inner)
            | Type::List(inner) => self.check_function_tested_parts(operator, whole, inner, span),
            Type::Struct { arguments, .. } | Type::Enum { arguments, .. } => arguments
                .iter()
                .all(|arg| self.check_function_tested_parts(operator, whole, arg, span)),
            Type::Class { arguments, .. } | Type::Interface { arguments, .. } => {
                for argument in arguments {
                    if !argument.is_star() && *argument != Type::Error {
                        self.errors.push(TypeError::InvalidTypeTest {
                            operator,
                            reason: InvalidTypeTestReason::ErasedArgument {
                                argument: argument.clone(),
                                star: star_project_erased(whole),
                            },
                            span,
                        });
                        return false;
                    }
                }
                true
            }
            Type::Fn { params, ret, .. } => {
                params
                    .iter()
                    .all(|param| self.check_function_tested_parts(operator, whole, param, span))
                    && self.check_function_tested_parts(operator, whole, ret, span)
            }
            Type::Parameter(parameter) if !parameter.is_star() => {
                self.errors.push(TypeError::InvalidTypeTest {
                    operator,
                    reason: InvalidTypeTestReason::TypeParameter(parameter.name.clone()),
                    span,
                });
                false
            }
            _ => true,
        }
    }
}

/// Replaces every generic class/interface type argument inside `ty` with `*`, for `E4039`'s
/// suggested test type.
fn star_project_erased(ty: &Type) -> Type {
    match ty {
        Type::Nullable(inner) => Type::Nullable(Box::new(star_project_erased(inner))),
        Type::Reference { mutable, inner } => Type::Reference {
            mutable: *mutable,
            inner: Box::new(star_project_erased(inner)),
        },
        Type::Heap(inner) => Type::Heap(Box::new(star_project_erased(inner))),
        Type::Rc(inner) => Type::Rc(Box::new(star_project_erased(inner))),
        Type::List(inner) => Type::List(Box::new(star_project_erased(inner))),
        Type::Struct { id, arguments } => Type::Struct {
            id: id.clone(),
            arguments: arguments.iter().map(star_project_erased).collect(),
        },
        Type::Enum { id, arguments } => Type::Enum {
            id: id.clone(),
            arguments: arguments.iter().map(star_project_erased).collect(),
        },
        Type::Class { id, arguments } => Type::Class {
            id: id.clone(),
            arguments: vec![Type::star(); arguments.len()],
        },
        Type::Interface { id, arguments } => Type::Interface {
            id: id.clone(),
            arguments: vec![Type::star(); arguments.len()],
        },
        Type::Fn {
            is_compose,
            receiver,
            params,
            kinds,
            ret,
        } => Type::Fn {
            is_compose: *is_compose,
            receiver: *receiver,
            params: params.iter().map(star_project_erased).collect(),
            kinds: kinds.clone(),
            ret: Box::new(star_project_erased(ret)),
        },
        other => other.clone(),
    }
}
