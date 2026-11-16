//! Data classes (D2, D3 and D5 of `data-enum-sealed`): the rules of their declarations, the
//! types their properties may have, the record their unit's glue is generated from, and the
//! identity rule.
//!
//! Their members `copy`, `componentK`, `equals`, `hashCode` and `toString` are declared by
//! the parser from the class's header ([`prism_ast::ClassDecl::data_members`]) and registered
//! and checked as written members; this module checks only what is particular to data classes.
//!
//! Compile-time cost: one pass over the primary constructor's parameters and one word-form
//! test per property.

use super::TypeChecker;
use crate::types::Type;
use prism_ast::{ClassDecl, ClassMember, GeneratedMember};
use prism_typed_tree::DataClassDef;

impl TypeChecker {
    /// Checks the declaration of the data class `class` (`E4044`): at least one primary
    /// constructor parameter, each a `val` or a `var` and none `vararg`, and not `open` or
    /// `abstract`; and each property's type, `types` in the parameters' order (D3).
    pub(super) fn check_data_class_declaration(&mut self, class: &ClassDecl, types: &[Type]) {
        let before = self.errors.len();
        self.check_data_class_rules(class, types);
        if self.errors.len() > before {
            let id = self.class_id(class);
            if let Some(info) = self.classes.get_mut(&id) {
                info.invalid_data_class = true;
            }
        }
    }

    fn check_data_class_rules(&mut self, class: &ClassDecl, types: &[Type]) {
        if class.modifiers.is_open || class.modifiers.is_abstract {
            self.invalid_data_class(
                format!(
                    "data class '{}' cannot be '{}': a data class is final",
                    class.name,
                    if class.modifiers.is_open {
                        "open"
                    } else {
                        "abstract"
                    }
                ),
                None,
                class.name_span,
            );
        }
        let parameters = class
            .constructor
            .as_ref()
            .map(|constructor| constructor.params.as_slice())
            .unwrap_or_default();
        if parameters.is_empty() {
            self.invalid_data_class(
                format!(
                    "data class '{}' must have at least one primary constructor parameter",
                    class.name
                ),
                Some(format!(
                    "declare its properties, as in 'data class {}(val id: Int)', or make it a class",
                    class.name
                )),
                class.name_span,
            );
            return;
        }
        for (parameter, ty) in parameters.iter().zip(types) {
            if parameter.param.is_vararg {
                self.invalid_data_class(
                    "a data class's primary constructor cannot take a 'vararg' parameter"
                        .to_string(),
                    None,
                    parameter.span,
                );
                continue;
            }
            if parameter.property.is_none() {
                self.invalid_data_class(
                    format!(
                        "a data class's primary constructor takes only properties: write 'val {}' or 'var {}'",
                        parameter.param.name, parameter.param.name
                    ),
                    None,
                    parameter.span,
                );
                continue;
            }
            if let Some(help) = self.data_property_help(ty) {
                self.invalid_data_class(
                    format!(
                        "property '{}' of data class '{}' cannot have the type '{}' yet",
                        parameter.param.name, class.name, ty
                    ),
                    Some(help),
                    parameter.param.ty.span,
                );
            }
        }
    }

    /// Why a data class's property cannot have the type `ty` yet, with what lifts it; `None`
    /// when it may: a type with a word form, or a `Copy` struct or enum, which is copied (D3).
    fn data_property_help(&self, ty: &Type) -> Option<String> {
        if *ty == Type::Error || self.types.has_word_form(ty) {
            return None;
        }
        let payload = match ty {
            Type::Nullable(inner) => inner.as_ref(),
            other => other,
        };
        match payload {
            Type::Struct { .. } | Type::Enum { .. } if self.types.is_copy(ty) => None,
            Type::List(_) => Some(
                "a list is an object from 'kotlin-collections' on; until then hold it in a class"
                    .to_string(),
            ),
            Type::Fn { .. } => Some(
                "a function value is an object once function values are shared; until then hold it in a class"
                    .to_string(),
            ),
            Type::Struct { id, .. } => Some(format!(
                "declare it as 'data class {}', or mark the struct 'Copy'",
                id.name
            )),
            Type::Enum { id, .. } => Some(format!(
                "declare it as an 'enum class', or as a sealed interface, or mark '{}' 'Copy'",
                id.name
            )),
            _ => Some(format!(
                "a property of a data class is a number, a 'Char', a 'Boolean', a 'String', an object or a word; '{}' is none",
                ty
            )),
        }
    }

    fn invalid_data_class(&mut self, message: String, help: Option<String>, span: prism_ast::Span) {
        self.errors
            .push(crate::error::TypeError::InvalidClassDeclaration {
                message,
                help,
                span,
            });
    }

    /// The record of the data class `class` of this file: its properties in order, and which
    /// of its members are glue (D2).
    pub(super) fn data_class_record(class: &ClassDecl) -> Option<DataClassDef> {
        if !class.is_data() {
            return None;
        }
        let properties = class
            .constructor
            .as_ref()
            .map(|constructor| {
                constructor
                    .params
                    .iter()
                    .filter(|parameter| parameter.property.is_some())
                    .map(|parameter| parameter.param.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let mut glue = 0;
        for member in &class.members {
            if let ClassMember::Function(function) = member {
                glue |= match function.generated {
                    Some(GeneratedMember::Equals) => DataClassDef::EQUALS,
                    Some(GeneratedMember::HashCode) => DataClassDef::HASH_CODE,
                    Some(GeneratedMember::ToString) => DataClassDef::TO_STRING,
                    _ => 0,
                };
            }
        }
        Some(DataClassDef {
            name: class.name.clone(),
            properties,
            only_val_properties: class.has_only_val_properties(),
            glue,
            inherited: 0,
        })
    }

    /// Records that the data class `id` inherits its superclass's final member keyed `key`
    /// (`equals()`, `hashCode()` or `toString()`) rather than generating it: its glue calls the
    /// superclass's member (D3), and its entry still lists the member, so that no importer's
    /// table differs.
    pub(super) fn inherit_final_data_member(&mut self, id: &crate::types::NominalId, key: &str) {
        let bit = match key {
            "equals()" => DataClassDef::EQUALS,
            "hashCode()" => DataClassDef::HASH_CODE,
            "toString()" => DataClassDef::TO_STRING,
            _ => return,
        };
        if let Some(mut class) = self.types.class(id).cloned() {
            if let Some(data) = &mut class.data {
                data.inherited |= bit;
            }
            self.types.insert_class(id.clone(), class);
        }
    }

    /// Whether values of `ty` are objects of a data class whose properties are all `val`s,
    /// whose identity no typed code may test (D5).
    pub(super) fn is_data_class_of_values(&self, ty: &Type) -> bool {
        let payload = match ty {
            Type::Nullable(inner) => inner.as_ref(),
            other => other,
        };
        match payload {
            Type::Class { id, .. } => self
                .types
                .class(id)
                .and_then(|class| class.data.as_ref())
                .is_some_and(|data| data.only_val_properties),
            _ => false,
        }
    }
}
