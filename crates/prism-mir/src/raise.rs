//! Which parts of MIR can raise a runtime error (D3 of `error-unwinding`): the raise sites the
//! backend's shadow frames are planned around, and the compose validator's rule for framed
//! closures.
//!
//! - **Inline checks** fail in a statement, in the evaluation of a terminator's operands, or in
//!   a built-in the terminator calls, which checks before it consumes anything: arithmetic on
//!   integers (division by zero: since `numeric-tower` the other operators wrap), a checked unbox, a place or an operand with an
//!   [`Projection::Index`] (bounds), an operand reading a top-level value (its accessor, which
//!   runs the initializer), a field access (`BeginAccess`), a checked property, and the
//!   built-ins that check an index or an empty list, or index a string.
//! - **Calls** of a function, a function value, a default generator, a dispatched member,
//!   `remember` and `key` ([`call_raises`]), and of an external the runtime's table marks.
//!
//! Glue, composer operations and the other built-ins raise nothing (D15).

use crate::mir::{
    Body, Callee, Constant, Operand, Place, Projection, Rvalue, Statement, StatementKind,
    TemplatePart, Terminator, TerminatorKind,
};
use prism_typed_tree::{BinaryOperator, BuiltinFunction, Type, TypeTable};

/// Whether reading or addressing `place` can raise: a bounds check of an element.
pub fn place_raises(place: &Place) -> bool {
    place
        .projections
        .iter()
        .any(|projection| matches!(projection, Projection::Index(_)))
}

/// Whether evaluating `operand` can raise: an element read, or a top-level value's accessor.
pub fn operand_raises(operand: &Operand) -> bool {
    match operand {
        Operand::Copy(place, _) | Operand::Move(place, _) => place_raises(place),
        Operand::Constant(Constant::TopLevelValue(_)) => true,
        Operand::Constant(_) => false,
    }
}

/// Whether `operator` on operands of type `ty` checks its operands: integer division.
fn arithmetic_raises(operator: BinaryOperator, ty: &Type) -> bool {
    matches!(ty, Type::Byte | Type::Short | Type::Int | Type::Long)
        && matches!(operator, BinaryOperator::Divide | BinaryOperator::Remainder)
}

/// Whether `operator` on operands of type `ty` may run an override of `equals`, which may
/// raise (D9 of `kotlin-collections`): `==` and `!=` of anything but a number, a `Boolean`, a
/// `Char`, a `String`, `Unit` and their nullables, whose equality runs no program code.
fn equality_raises(operator: BinaryOperator, ty: &Type) -> bool {
    fn runs_no_code(ty: &Type) -> bool {
        match ty {
            Type::Bool
            | Type::Char
            | Type::Byte
            | Type::Short
            | Type::Int
            | Type::Long
            | Type::Float
            | Type::Double
            | Type::String
            | Type::Unit
            | Type::Nothing
            | Type::Error => true,
            Type::Nullable(inner) => runs_no_code(inner),
            _ => false,
        }
    }
    matches!(operator, BinaryOperator::Equal | BinaryOperator::NotEqual) && !runs_no_code(ty)
}

/// Whether computing `rvalue` in `body` can raise.
pub fn rvalue_raises(body: &Body, types: &TypeTable, rvalue: &Rvalue) -> bool {
    match rvalue {
        Rvalue::Use(operand)
        | Rvalue::WrapNullable(operand)
        | Rvalue::Subtype(operand)
        | Rvalue::Box(operand)
        | Rvalue::UnboxOrNull(operand)
        | Rvalue::IsType(operand, _)
        | Rvalue::Keep(operand)
        | Rvalue::Convert(operand) => operand_raises(operand),
        Rvalue::Unbox(_) => true,
        Rvalue::Binary(operator, left, right) => {
            operand_raises(left)
                || operand_raises(right)
                || left.try_ty(body, types).is_some_and(|ty| {
                    arithmetic_raises(*operator, &ty) || equality_raises(*operator, &ty)
                })
        }
        Rvalue::Unary(_, operand) => operand_raises(operand),
        Rvalue::Bits(_, left, right) => operand_raises(left) || operand_raises(right),
        Rvalue::Borrow { place, .. } | Rvalue::Discriminant(place) | Rvalue::Share(place) => {
            place_raises(place)
        }
        Rvalue::Aggregate(_, operands) => operands.iter().any(operand_raises),
        Rvalue::Template(parts) => parts.iter().any(|part| match part {
            TemplatePart::Value(operand) => operand_raises(operand),
            TemplatePart::Text(_) => false,
        }),
        Rvalue::Closure { captures, .. } => captures
            .iter()
            .any(|capture| capture.place().is_some_and(place_raises)),
    }
}

/// Whether `statement` of `body` can raise an inline check's error.
pub fn statement_raises(body: &Body, types: &TypeTable, statement: &Statement) -> bool {
    match &statement.kind {
        StatementKind::Assign(place, rvalue) => {
            place_raises(place) || rvalue_raises(body, types, rvalue)
        }
        StatementKind::Read(place) | StatementKind::KeepShare(place) => place_raises(place),
        StatementKind::BeginAccess { .. } | StatementKind::CheckInitialized { .. } => true,
        StatementKind::StorageLive(_)
        | StatementKind::StorageDead(_)
        | StatementKind::Destructure { .. }
        | StatementKind::GroupStart(_)
        | StatementKind::GroupEnd(_)
        | StatementKind::AccessDepth { .. }
        | StatementKind::EndAccesses { .. } => false,
    }
}

/// Whether the built-in `builtin` checks an index, an empty list or a string's index before it
/// consumes its operands.
pub fn builtin_raises(builtin: BuiltinFunction) -> bool {
    matches!(
        builtin,
        BuiltinFunction::StringCharacter
            | BuiltinFunction::ArrayGet
            | BuiltinFunction::ArraySet
            | BuiltinFunction::ArrayNew
            | BuiltinFunction::ArrayCopyOf
            | BuiltinFunction::ArrayCopyInto
            | BuiltinFunction::ArrayFill
            | BuiltinFunction::ArrayListNext
            | BuiltinFunction::EnumValueOf
            | BuiltinFunction::VarargList
            | BuiltinFunction::VarargSpread
            | BuiltinFunction::ListInsert
            | BuiltinFunction::ListRemoveAt
            | BuiltinFunction::ListRemoveLast
    )
}

/// Whether a call of `callee` can raise in its callee (D3 of `error-unwinding`): a function, a
/// function value, a default generator, a member found in the receiver's tables, `remember`
/// and `key`, whose calculation and content the compose transform calls, and `iterationList`,
/// which calls the member a class's descriptor names (D11 of `state-objects`). An external raises
/// when the runtime's table says so, which only the backend reads: here none does. Glue,
/// composer operations and the other built-ins raise nothing.
pub fn call_raises(callee: &Callee) -> bool {
    matches!(
        callee,
        Callee::Function(_)
            | Callee::Value(..)
            | Callee::Default { .. }
            | Callee::Dispatched(_)
            | Callee::Builtin(
                BuiltinFunction::Remember | BuiltinFunction::Key | BuiltinFunction::IterationList
            )
    )
}

/// Whether `terminator` can raise an inline check's error: in evaluating its operands or its
/// callee's place, in the drop of an element, or in a built-in that checks. A raise in a call's
/// callee is not one ([`call_raises`]).
pub fn terminator_raises(terminator: &Terminator) -> bool {
    match &terminator.kind {
        TerminatorKind::SwitchInt { value, .. } => operand_raises(value),
        TerminatorKind::Call {
            callee, arguments, ..
        } => {
            arguments.iter().any(operand_raises)
                || match callee {
                    Callee::Value(place, _) => place_raises(place),
                    Callee::Builtin(builtin) => builtin_raises(*builtin),
                    _ => false,
                }
        }
        TerminatorKind::Drop { place, .. } => place_raises(place),
        TerminatorKind::Remembered { composer, .. } => operand_raises(composer),
        // The fall-through of an exhaustive `when` raises `NoWhenBranchMatchedException`
        // (D12 of `data-enum-sealed`).
        TerminatorKind::Unreachable => true,
        TerminatorKind::Goto(_) | TerminatorKind::Return => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism_typed_tree::{DeclarationPath, Dispatch, DispatchKind, NominalId};

    #[test]
    fn a_dispatched_call_raises() {
        let path = DeclarationPath::new("main", "f");
        assert!(call_raises(&Callee::Function(path.clone())));
        assert!(!call_raises(&Callee::External(path.clone())));
        assert!(!call_raises(&Callee::Builtin(BuiltinFunction::Print)));
        let dispatch = Dispatch {
            member: path,
            kind: DispatchKind::Virtual {
                class: NominalId {
                    module: "main".to_string(),
                    name: "Shape".to_string(),
                },
            },
            position: 3,
        };
        assert!(call_raises(&Callee::Dispatched(Box::new(dispatch))));
    }
}
