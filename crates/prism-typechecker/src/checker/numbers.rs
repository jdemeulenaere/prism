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

    /// `-literal`, where `literal` is the unsuffixed `magnitude` (rule 3 of D3), negated once
    /// for each span of `negations` (outermost first): the value written is what must fit, and
    /// every negation keeps the literal's type, so `-128` is a `Byte` where one is expected,
    /// `-2147483648` an `Int` and `-(-2147483648)` a `Long`, as in Kotlin, which folds a
    /// negation into its literal. The tree keeps its shape, negations of the literal, whose
    /// constant the wrapping negations turn into the value written.
    pub(super) fn infer_negated_literal(
        &mut self,
        negations: &[Span],
        magnitude: i64,
        literal_span: Span,
        expected: Option<&Type>,
    ) -> ExpressionId {
        let value = negated_value(negations.len(), magnitude);
        let ty = integer_literal_type(value, expected);
        let mut node = self.add(
            ExpressionKind::Literal(Literal::Int(magnitude)),
            ty.clone(),
            literal_span,
        );
        for span in negations.iter().rev() {
            let kind = ExpressionKind::Unary {
                operator: UnaryOperator::Negate,
                operand: node,
            };
            node = self.add(kind, ty.clone(), *span);
        }
        node
    }

    /// Types the literal-only expression `expr` (rule 4 of D3) where the integer type `ty` is
    /// expected, as Kotlin does: a single literal, negated or not, takes `ty` when its value fits
    /// (rules 2 and 3); an expression of several literals is typed as without an expected type,
    /// each literal on its own and the operations by the rank rule (D5), and an `Int` result is
    /// then widened where a `Long` is expected. So `val big: Long = 1000000 * 1000000` is
    /// -727,379,968, computed in `Int` as Kotlin computes it, and `val b: Byte = 1 + 2` is an
    /// `Int` given to a `Byte`. The caller has tested `expr` with
    /// [`is_integer_literal_expression`]; nothing below tests it again.
    pub(super) fn infer_literal_expression(&mut self, expr: &Expr, ty: &Type) -> ExpressionId {
        if is_single_literal(expr) {
            return self.infer_literal_arithmetic(expr, Some(ty));
        }
        let value = self.infer_literal_arithmetic(expr, None);
        if *ty == Type::Long && self.ty(value) == Type::Int {
            self.convert_number(value, &Type::Long)
        } else {
            value
        }
    }

    /// Types the literal-only expression `expr`, each literal with `expected` (rules 2 and 3
    /// of D3) and each operation by the rank rule (D5).
    fn infer_literal_arithmetic(&mut self, expr: &Expr, expected: Option<&Type>) -> ExpressionId {
        match &expr.kind {
            ExprKind::Literal(Literal::Int(value)) => {
                self.infer_integer_literal(*value, expected, expr.span)
            }
            ExprKind::Unary {
                op: UnaryOp::Neg,
                expr: inner,
            } => {
                if let Some((negations, magnitude, literal_span)) = negated_literal(expr) {
                    return self.infer_negated_literal(
                        &negations,
                        magnitude,
                        literal_span,
                        expected,
                    );
                }
                let operand = self.infer_literal_arithmetic(inner, expected);
                self.builtin_unary(UnaryOp::Neg, operand, expr.span)
            }
            ExprKind::Binary { op, left, right } => {
                let left = self.infer_literal_arithmetic(left, expected);
                let right = self.infer_literal_arithmetic(right, expected);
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
        | ExprKind::Call { .. }
        // An operation's text is parenthesized already.
        | ExprKind::Binary { .. }
        | ExprKind::Unary { .. } => expr.to_string(),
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
        | ExprKind::Call { .. }
        | ExprKind::Binary { .. }
        | ExprKind::Unary { .. } => receiver.to_string(),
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

/// The negations `expr` applies to an unsuffixed integer literal, directly or through other
/// negations (rule 3 of D3): their spans, outermost first, the literal's magnitude and its span.
pub(super) fn negated_literal(expr: &Expr) -> Option<(Vec<Span>, i64, Span)> {
    let mut negations = Vec::new();
    let mut current = expr;
    while let ExprKind::Unary {
        op: UnaryOp::Neg,
        expr: inner,
    } = &current.kind
    {
        negations.push(current.span);
        current = inner;
    }
    match &current.kind {
        ExprKind::Literal(Literal::Int(magnitude)) if !negations.is_empty() => {
            Some((negations, *magnitude, current.span))
        }
        _ => None,
    }
}

/// `magnitude` negated `count` times, in 64 bits.
fn negated_value(count: usize, magnitude: i64) -> i64 {
    if count % 2 == 1 {
        magnitude.wrapping_neg()
    } else {
        magnitude
    }
}

/// The value of `expr` when it is an unsuffixed integer literal or negations of one (rules 2
/// and 3 of D3): the literal-only expressions that take an expected `Byte` or `Short`.
pub(super) fn single_literal_value(expr: &Expr) -> Option<i64> {
    match &expr.kind {
        ExprKind::Literal(Literal::Int(value)) => Some(*value),
        _ => negated_literal(expr)
            .map(|(negations, magnitude, _)| negated_value(negations.len(), magnitude)),
    }
}

/// Whether `expr` is an unsuffixed integer literal or negations of one.
pub(super) fn is_single_literal(expr: &Expr) -> bool {
    single_literal_value(expr).is_some()
}

/// The type of the literal-only expression `expr` of several literals, as
/// [`TypeChecker::infer_literal_expression`] gives it without an expected type: a `Long` when
/// one of its literals does not fit an `Int`, else an `Int`.
pub(super) fn literal_expression_type(expr: &Expr) -> Type {
    fn has_long(expr: &Expr) -> bool {
        if let Some(value) = single_literal_value(expr) {
            return !prism_ast::fits_int(value);
        }
        match &expr.kind {
            ExprKind::Unary { expr: inner, .. } => has_long(inner),
            ExprKind::Binary { left, right, .. } => has_long(left) || has_long(right),
            _ => false,
        }
    }
    if has_long(expr) {
        Type::Long
    } else {
        Type::Int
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
