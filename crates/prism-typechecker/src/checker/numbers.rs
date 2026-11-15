//! Kotlin's numbers (`numeric-tower`): the type an integer literal takes from its value and
//! from what is expected of it (D3), expressions made only of integer literals, and the number
//! conversions the checker adds for mixed operands (D5).
//!
//! Every test here is constant time per node: a literal is typed from its value and its
//! expected type, and a literal-only expression is recognized once, at its root, and then typed
//! by one walk that tests nothing again.

use super::TypeChecker;
use crate::types::Type;
use prism_ast::expr::{BinaryOp, Expr, ExprKind, Literal, UnaryOp};
use prism_ast::Span;
use prism_typed_tree::{CoercionKind, ExpressionId, ExpressionKind, UnaryOperator};

impl TypeChecker {
    /// The node of the unsuffixed integer literal `value` (rules 1 and 2 of D3): of the expected
    /// integer type when the value fits it, else an `Int` when it fits one, else a `Long`.
    pub(super) fn infer_integer_literal(
        &mut self,
        value: i64,
        expected: Option<&Type>,
        span: Span,
    ) -> ExpressionId {
        let ty = integer_literal_type(value, expected);
        self.add(ExpressionKind::Literal(Literal::Int(value)), ty, span)
    }

    /// `-literal`, where `literal` is the unsuffixed `magnitude` (rule 3 of D3): the negated
    /// value is what must fit, and the negation keeps the literal's type, so `-128` is a `Byte`
    /// where one is expected and `-2147483648` an `Int`. The tree keeps its shape, a negation of
    /// the literal, whose constant the wrapping negation turns into the value written.
    pub(super) fn infer_negated_literal(
        &mut self,
        magnitude: i64,
        literal_span: Span,
        expected: Option<&Type>,
        span: Span,
    ) -> ExpressionId {
        let ty = integer_literal_type(magnitude.wrapping_neg(), expected);
        let literal = self.add(
            ExpressionKind::Literal(Literal::Int(magnitude)),
            ty.clone(),
            literal_span,
        );
        let kind = ExpressionKind::Unary {
            operator: UnaryOperator::Negate,
            operand: literal,
        };
        self.add(kind, ty, span)
    }

    /// Types the literal-only expression `expr` (rule 4 of D3) with `ty`, an integer type, given
    /// to each of its literals; the operations then run at the types their operands have, by
    /// the rank rule (D5), so `val b: Byte = 1 + 2` is an `Int` given to a `Byte`. The caller
    /// has tested `expr` with [`is_integer_literal_expression`]; nothing below tests it again.
    pub(super) fn infer_literal_arithmetic(&mut self, expr: &Expr, ty: &Type) -> ExpressionId {
        match &expr.kind {
            ExprKind::Literal(Literal::Int(value)) => {
                self.infer_integer_literal(*value, Some(ty), expr.span)
            }
            ExprKind::Unary {
                op: UnaryOp::Neg,
                expr: inner,
            } => {
                if let ExprKind::Literal(Literal::Int(magnitude)) = &inner.kind {
                    return self.infer_negated_literal(*magnitude, inner.span, Some(ty), expr.span);
                }
                let operand = self.infer_literal_arithmetic(inner, ty);
                self.builtin_unary(UnaryOp::Neg, operand, expr.span)
            }
            ExprKind::Binary { op, left, right } => {
                let left = self.infer_literal_arithmetic(left, ty);
                let right = self.infer_literal_arithmetic(right, ty);
                self.builtin_binary(*op, left, right, expr.span)
            }
            _ => unreachable!("only literal-only expressions are typed by their literals"),
        }
    }

    /// `operand`, a number, converted to the number type `target` (D5): itself when it has
    /// that type already, else a number coercion, which lowers to one conversion.
    pub(super) fn convert_number(&mut self, operand: ExpressionId, target: &Type) -> ExpressionId {
        let ty = self.ty(operand);
        let convertible = |ty: &Type| ty.is_number() || *ty == Type::Char;
        if ty == *target || !convertible(&ty) || !convertible(target) {
            return operand;
        }
        let span = self.builder.span_of(operand);
        let kind = ExpressionKind::Coerce {
            kind: CoercionKind::Number,
            value: operand,
        };
        self.add(kind, target.clone(), span)
    }
}

/// The help of a number given where a number of another type is expected (D5 of
/// `numeric-tower`): the conversion to write, `n.toLong()`. A number never converts on its
/// own; `None` for any other mismatch.
pub(super) fn conversion_help(expr: &Expr, found: &Type, expected: &Type) -> Option<String> {
    let found = super::ownership::peel_indirection(found);
    let target = match expected {
        Type::Nullable(inner) => inner.as_ref(),
        other => other,
    };
    if !found.is_number() || !target.is_number() || found == target {
        return None;
    }
    let receiver = match &expr.kind {
        ExprKind::Ident(_)
        | ExprKind::This
        | ExprKind::MemberAccess { .. }
        | ExprKind::Call { .. } => expr.to_string(),
        _ => format!("({})", expr),
    };
    // A floating-point number has no `toByte()` or `toShort()`: it goes through an `Int`.
    let conversion = match (found.is_floating_point(), target) {
        (true, Type::Byte | Type::Short) => format!("{}.toInt().to{}()", receiver, target),
        _ => format!("{}.to{}()", receiver, target),
    };
    Some(format!(
        "a number is not converted to '{}' implicitly: convert this '{}' with '{}'",
        target, found, conversion
    ))
}

/// The help of `toByte()` or `toShort()` called on a `Float` or a `Double`, which Kotlin does
/// not have: convert to an `Int` first (D4 of `numeric-tower`).
pub(super) fn narrowing_conversion_help(
    receiver: &Expr,
    ty: &Type,
    member: &str,
) -> Option<String> {
    let target = match member {
        "toByte" => "Byte",
        "toShort" => "Short",
        _ => return None,
    };
    if !super::ownership::peel_indirection(ty).is_floating_point() {
        return None;
    }
    let receiver = match &receiver.kind {
        ExprKind::Ident(_)
        | ExprKind::This
        | ExprKind::MemberAccess { .. }
        | ExprKind::Call { .. } => receiver.to_string(),
        _ => format!("({})", receiver),
    };
    Some(format!(
        "a floating-point number is converted to a '{}' through an 'Int': write '{}.toInt().{}()'",
        target, receiver, member
    ))
}

/// The integer type `expected` asks for, looking through `T?`: `Byte`, `Short`, `Int` or
/// `Long`.
pub(super) fn expected_integer(expected: Option<&Type>) -> Option<&Type> {
    match expected? {
        Type::Nullable(inner) => expected_integer(Some(inner)),
        ty if ty.is_integer() => Some(ty),
        _ => None,
    }
}

/// The type of the unsuffixed integer literal whose value is `value` (D3): the expected integer
/// type when `value` fits it, else `Int` or `Long`.
pub(super) fn integer_literal_type(value: i64, expected: Option<&Type>) -> Type {
    if let Some(ty) = expected_integer(expected) {
        if fits(value, ty) {
            return ty.clone();
        }
    }
    if prism_ast::fits_int(value) {
        Type::Int
    } else {
        Type::Long
    }
}

/// Whether `value` is a value of the integer type `ty`.
pub(super) fn fits(value: i64, ty: &Type) -> bool {
    match ty {
        Type::Byte => i8::try_from(value).is_ok(),
        Type::Short => i16::try_from(value).is_ok(),
        Type::Int => prism_ast::fits_int(value),
        Type::Long => true,
        _ => false,
    }
}

/// Whether `expr` is made only of unsuffixed integer literals, unary `-`, and the binary
/// arithmetic operators (rule 4 of D3); parentheses leave no node. It stops at the first node
/// that is none of these.
pub(super) fn is_integer_literal_expression(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Literal(Literal::Int(_)) => true,
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: inner,
        } => is_integer_literal_expression(inner),
        ExprKind::Binary { op, left, right } => {
            matches!(
                op,
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod
            ) && is_integer_literal_expression(left)
                && is_integer_literal_expression(right)
        }
        _ => false,
    }
}
