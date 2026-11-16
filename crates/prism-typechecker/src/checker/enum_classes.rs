//! Kotlin's enum classes in the type checker (D9 of `data-enum-sealed`).
//!
//! An enum class is a Prism enum without payloads whose values are ordinals
//! ([`Type::EnumClass`]); the parser put its members beside it as extensions and hidden
//! declarations (`prism_ast::enum_class`). What is left to the checker is what Kotlin gives
//! every enum class and no declaration spells, each written at its use as a built-in that
//! reads the enum class's static table, so nothing is compiled per enum class or per entry:
//!
//! - `E.Entry`, the entry, a constant ordinal;
//! - `E.entries`, a read of the hidden top-level value `E$entries`;
//! - `E.valueOf(name)`, [`BuiltinFunction::EnumValueOf`];
//! - `e.name` and `e.toString()`, [`BuiltinFunction::EnumName`]; `e.ordinal`,
//!   [`BuiltinFunction::EnumOrdinal`]; `e.hashCode()`, [`BuiltinFunction::EnumHash`];
//!   `e.compareTo(other)`, [`BuiltinFunction::EnumCompare`]; `<` and the other comparisons
//!   compare ordinals, as `==` and `===` do.
//!
//! Compile-time cost: one lookup per use; nothing per declaration.

use super::TypeChecker;
use crate::error::TypeError;
use crate::types::{NominalId, Type};
use prism_ast::{CallArg, Expr, ExprKind, Span};
use prism_typed_tree::{
    Argument, BuiltinFunction, Call, Callee, ConstructKind, ExpressionId, ExpressionKind,
    ParameterKind,
};

impl TypeChecker {
    /// The type of the property `member` of an enum class's value, `name` or `ordinal`.
    pub(super) fn enum_class_property_type(member: &str) -> Option<Type> {
        match member {
            "name" => Some(Type::String),
            "ordinal" => Some(Type::Int),
            _ => None,
        }
    }

    /// The built-in reading the property `member` of an enum class's value.
    pub(super) fn enum_class_property_builtin(member: &str) -> BuiltinFunction {
        match member {
            "name" => BuiltinFunction::EnumName,
            _ => BuiltinFunction::EnumOrdinal,
        }
    }

    /// The node of the entry `index` of the enum class `id`: its ordinal.
    pub(super) fn enum_entry_node(
        &mut self,
        id: &NominalId,
        index: usize,
        name: &str,
        span: Span,
    ) -> ExpressionId {
        let kind = ExpressionKind::Construct {
            kind: ConstructKind::Variant {
                enum_id: id.clone(),
                index,
                name: name.to_string(),
            },
            fields: Vec::new(),
            evaluation_order: Vec::new(),
        };
        self.add(kind, Type::EnumClass(id.clone()), span)
    }

    /// `E.member` on the name of the enum class `id`: an entry, or `entries`.
    pub(super) fn enum_class_type_member(
        &mut self,
        id: &NominalId,
        member: &str,
        span: Span,
    ) -> ExpressionId {
        if let Some(index) = self.types.variant_index(id, member) {
            return self.enum_entry_node(id, index, member, span);
        }
        if member == "entries" {
            let read = Expr::new(
                ExprKind::Ident(prism_ast::enum_class::entries_name(&id.name)),
                span,
            );
            return self.infer_expr(&read);
        }
        self.errors.push(TypeError::UnknownField {
            target_type: Type::EnumClass(id.clone()),
            field_name: member.to_string(),
            span,
            help: None,
            import_suggestions: Vec::new(),
        });
        self.error_node(Vec::new(), span)
    }

    /// `E.valueOf(name)` on the name of the enum class `id`, or `None` for another member.
    pub(super) fn enum_class_static_call(
        &mut self,
        id: &NominalId,
        member: &str,
        args: &[CallArg],
        span: Span,
    ) -> Option<ExpressionId> {
        if member != "valueOf" {
            return None;
        }
        let [argument] = args else {
            self.errors.push(TypeError::CallSignatureMismatch {
                message: "'valueOf' takes one argument, the name of an entry".to_string(),
                span,
            });
            let children = args
                .iter()
                .map(|arg| self.abandoned_argument(&arg.value))
                .collect();
            return Some(self.error_node(children, span));
        };
        let name = self.check_operand(&argument.value, &Type::String);
        let name = self.as_place(name);
        Some(self.builtin_member_call_typed(
            BuiltinFunction::EnumValueOf,
            name,
            Vec::new(),
            Type::EnumClass(id.clone()),
            span,
        ))
    }

    /// A call of a member every enum class has on `receiver`, a value of the enum class `id`:
    /// `toString()`, `hashCode()` or `compareTo(other)`; `None` for another member.
    pub(super) fn enum_class_method(
        &mut self,
        id: &NominalId,
        receiver: ExpressionId,
        member: &str,
        args: &[CallArg],
        span: Span,
    ) -> Option<ExpressionId> {
        let builtin = match (member, args) {
            ("toString", []) => BuiltinFunction::EnumName,
            ("hashCode", []) => BuiltinFunction::EnumHash,
            ("compareTo", [_]) => BuiltinFunction::EnumCompare,
            _ => return None,
        };
        let arguments = args
            .iter()
            .map(|arg| self.check_operand(&arg.value, &Type::EnumClass(id.clone())))
            .collect();
        let base = self.peel_indirection_nodes(receiver);
        Some(self.builtin_member_call(builtin, base, arguments, span))
    }

    /// `$list(e1, ..., en)` (`prism_ast::LIST_BUILDER`), which only declarations an enum class
    /// stands for call: the built-in list of its arguments, each checked against the element
    /// type the expected `List<T>` gives, as a vararg's elements are.
    pub(super) fn infer_list_builder(
        &mut self,
        args: &[CallArg],
        expected: Option<&Type>,
        span: Span,
    ) -> ExpressionId {
        let element = match expected {
            Some(Type::List(element)) => (**element).clone(),
            _ => Type::Error,
        };
        let elements: Vec<Argument> = args
            .iter()
            .map(|arg| {
                let node = self.with_consuming(true, |c| c.check_expr(&arg.value, &element));
                Argument::Written(node)
            })
            .collect();
        let count = elements.len();
        let parameter = BuiltinFunction::list_element_parameter().as_type();
        let names: Vec<String> = (1..=count).map(|i| format!("e{}", i)).collect();
        let construction = Call {
            callee: Callee::Builtin(BuiltinFunction::VarargList),
            arguments: elements,
            parameters: super::arguments::parameter_list(&names, &vec![parameter; count]),
            parameter_kinds: vec![ParameterKind::Plain; count],
            type_arguments: vec![element.clone()],
            evaluation_order: (0..count).collect(),
            has_receiver: false,
            has_context: false,
            is_compose: false,
            operator: None,
            keeps: Vec::new(),
        };
        self.add(
            ExpressionKind::Call(construction),
            Type::List(Box::new(element)),
            span,
        )
    }
}
