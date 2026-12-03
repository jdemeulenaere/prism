//! Overridable stored properties (D5 and D10 of `interfaces-and-inheritance`).
//!
//! A read or a write of an `open` property, or of an `override` one, is a call of its
//! accessor, which a subclass may replace: the property's table position holds the slot of
//! that accessor. A stored property whose accessors are the default ones has no function to put
//! there, so before a file is checked each such property is given the accessors it means,
//! `get() = field` and, for a `var`, `set(value) { field = value }`. A constructor property
//! with an inheritance modifier becomes a plain parameter and the first of the class's member
//! properties, initialized from it, which is the order its value is stored in anyway.
//!
//! The file's ABI is extracted from its own text: an importer knows such a property from its
//! modifiers, and calls its accessors (`ingest_class`).

use prism_ast::{
    Block, ClassDecl, ClassKind, ClassMember, Declaration, Expr, ExprKind, FunctionBody, Getter,
    PropertyDecl, PropertySetter, Setter, SourceFile, Statement, StatementKind,
};
use std::borrow::Cow;

/// Whether the stored property `property` of `class` has a table position its default
/// accessors must fill: it is `open` or an `override`, and one of its accessors is not written
/// (a written setter beside the default getter leaves the getter's position to fill).
fn needs_accessors(class: &ClassDecl, property: &PropertyDecl) -> bool {
    let default_accessor =
        property.getter.is_none() || (property.is_var && property.written_setter().is_none());
    class.kind == ClassKind::Class
        && default_accessor
        && property.is_stored()
        && !property.modifiers.is_abstract
        && (property.modifiers.is_open || property.modifiers.is_override)
}

/// Whether the class or a class nested in it has a property or a constructor property that
/// [`needs_accessors`].
fn class_needs_accessors(class: &ClassDecl) -> bool {
    class.with_nested().into_iter().any(|class| {
        class
            .properties()
            .any(|property| needs_accessors(class, property))
            || class.constructor.as_ref().is_some_and(|constructor| {
                constructor.params.iter().any(|parameter| {
                    parameter.property.is_some()
                        && (parameter.modifiers.is_open || parameter.modifiers.is_override)
                })
            })
    })
}

/// `name` as an identifier expression at the span `at`.
fn identifier(name: &str, at: prism_ast::Span) -> Expr {
    Expr::new(ExprKind::Ident(name.to_string()), at)
}

/// Gives the default accessors of `property` as written ones that read and write `field`,
/// keeping an accessor that is written.
fn write_accessors(property: &mut PropertyDecl) {
    let at = property.name_span;
    if property.getter.is_none() {
        property.getter = Some(Getter {
            annotations: Vec::new(),
            is_compose: false,
            body: FunctionBody::Expr(identifier("field", at)),
            span: at,
        });
        property.getter_first = true;
    }
    if property.is_var && property.written_setter().is_none() {
        let visibility = property
            .setter
            .as_ref()
            .and_then(|setter| setter.visibility);
        let assign = Statement {
            kind: StatementKind::Assign {
                target: identifier("field", at),
                value: identifier("value", at),
            },
            span: at,
            annotations: Vec::new(),
        };
        property.setter = Some(PropertySetter {
            visibility,
            setter: Some(Setter {
                annotations: Vec::new(),
                parameter: "value".to_string(),
                parameter_span: at,
                parameter_type: None,
                body: FunctionBody::Block(Block {
                    statements: vec![assign],
                    tail: None,
                    span: at,
                    close_brace: at,
                }),
                span: at,
            }),
            span: at,
        });
    }
    property.uses_field = true;
}

/// The class `class` with its overridable stored properties given their accessors.
fn rewrite_class(class: &mut ClassDecl) {
    let kind = class.kind;
    let mut moved = Vec::new();
    if let Some(constructor) = &mut class.constructor {
        for parameter in &mut constructor.params {
            let Some(modifier) = parameter.property else {
                continue;
            };
            if kind != ClassKind::Class
                || !(parameter.modifiers.is_open || parameter.modifiers.is_override)
            {
                continue;
            }
            let at = parameter.param.span;
            moved.push(ClassMember::Property(PropertyDecl {
                annotations: std::mem::take(&mut parameter.param.annotations),
                visibility: modifier.visibility,
                modifiers: parameter.modifiers,
                is_var: modifier.is_var,
                is_const: false,
                name: parameter.param.name.clone(),
                name_span: at,
                ty: Some(parameter.param.ty.clone()),
                initializer: Some(identifier(&parameter.param.name, at)),
                delegate: None,
                getter: None,
                setter: None,
                getter_first: true,
                uses_field: false,
                span: parameter.span,
            }));
            parameter.property = None;
            parameter.modifiers = Default::default();
        }
    }
    if !moved.is_empty() {
        // In Kotlin the name of a constructor property reads the property in the class's
        // initializers and `init` blocks, which a subclass may override; the parameter is
        // left to the supertype's arguments and the parameters' defaults.
        let names: Vec<String> = moved
            .iter()
            .filter_map(|member| match member {
                ClassMember::Property(property) => Some(property.name.clone()),
                _ => None,
            })
            .collect();
        super::object_expressions::read_as_properties(&mut class.members, &names);
        moved.append(&mut class.members);
        class.members = moved;
    }
    let snapshot = class.clone();
    for member in &mut class.members {
        match member {
            ClassMember::Property(property) if needs_accessors(&snapshot, property) => {
                write_accessors(property)
            }
            ClassMember::Class(nested) => rewrite_class(nested),
            _ => {}
        }
    }
}

/// `file` with the overridable stored properties of its classes given their accessors; the
/// file itself, uncopied, when no class has one.
pub(crate) fn with_accessors(file: &SourceFile) -> Cow<'_, SourceFile> {
    let needed = file.declarations.iter().any(|declaration| {
        matches!(declaration, Declaration::Class(class) if class_needs_accessors(class))
    });
    if !needed {
        return Cow::Borrowed(file);
    }
    let mut file = file.clone();
    for declaration in &mut file.declarations {
        if let Declaration::Class(class) = declaration {
            if class_needs_accessors(class) {
                rewrite_class(class);
            }
        }
    }
    Cow::Owned(file)
}
