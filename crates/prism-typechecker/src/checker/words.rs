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
}
