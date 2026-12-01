//! Kotlin's enum classes (D9 of `data-enum-sealed`) as the declarations they stand for.
//!
//! `enum class Color(val rgb: Int) { Red(0xFF0000), Green(0x00FF00); fun hex(): String = .. }`
//! is read as a class with entries ([`ClassDecl::entries`]), which the formatter prints, and
//! the parser puts beside it the declarations every later stage compiles instead
//! ([`ClassDecl::enum_class_declarations`]):
//!
//! - **the type**, a Prism enum without payloads marked as an enum class
//!   ([`crate::EnumDecl::class_form`]): its values are the ordinals of its entries, so `when`,
//!   exhaustiveness and `Color.Red` are today's enum's, and the type checker gives it the
//!   representation of an ordinal and a word form (an immediate of a registered type id);
//! - **the entries' state**, when the class has a constructor or stored properties: a hidden
//!   final class `Color$Entry` with the constructor and the stored properties, and a hidden
//!   top-level `val Color$table: List<Color$Entry>` that constructs one object per entry, in
//!   order, on its first read, as every top-level value is initialized;
//! - **the members**, each an extension of the enum class: a property reads its entry's object
//!   in the table (`val Color.rgb: Int get() = Color$table[this.ordinal].rgb`), a member
//!   function is the same function with the enum class as its receiver, so `this` is the entry;
//! - **`entries`**, a hidden top-level `val Color$entries: List<Color>` of the entries in order,
//!   which `Color.entries` reads.
//!
//! `name`, `ordinal`, `toString()`, `hashCode()`, `compareTo` and `valueOf` are the type
//! checker's, read from the enum class's static table where they are written: nothing is
//! generated for them. No name a generated declaration has can be written in source (`$`), and
//! each carries the annotation [`GENERATED_ANNOTATION`], which the formatter skips.

use crate::class::{ClassDecl, ClassMember, PropertyModifier};
use crate::decl::{
    Annotation, Declaration, EnumDecl, EnumVariant, ExtensionPropertyDecl, FunctionBody,
    FunctionDecl, Getter, Receiver, ReceiverMode, Setter, TopLevelVarDecl, Visibility,
};
use crate::expr::{CallArg, Expr, ExprKind};
use crate::span::Span;
use crate::statement::{Block, Statement, StatementKind};
use crate::types::{Type, TypeKind};

/// The annotation of a declaration an enum class stands for, which no source writes.
pub const GENERATED_ANNOTATION: &str = "#enum-class";

/// The name of the built-in list construction a generated initializer calls: the type checker
/// reads `$list(e1, ..., en)` as the list of its arguments, the construction a vararg call
/// builds, so a file declaring an enum class needs no import.
pub const LIST_BUILDER: &str = "$list";

/// An entry of an enum class: `Red`, `Red(0xFF0000)`, `Plus { override fun .. }`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EnumEntry {
    pub name: String,
    pub name_span: Span,
    /// The constructor arguments, when a parenthesized list is written.
    pub arguments: Option<Vec<CallArg>>,
    /// The members of the entry's body, when one is written.
    pub body: Option<Vec<ClassMember>>,
    /// From the name to the end of the arguments or the body.
    pub span: Span,
}

/// The name of the hidden class whose objects hold the entries' properties.
pub fn entry_class_name(enum_name: &str) -> String {
    format!("{}$Entry", enum_name)
}

/// The name of the hidden top-level value holding one object of the entry class per entry.
pub fn table_name(enum_name: &str) -> String {
    format!("{}$table", enum_name)
}

/// The name of the hidden top-level value that `E.entries` reads.
pub fn entries_name(enum_name: &str) -> String {
    format!("{}$entries", enum_name)
}

/// Whether `annotations` mark a declaration an enum class stands for.
pub fn is_generated(annotations: &[Annotation]) -> bool {
    annotations
        .iter()
        .any(|annotation| annotation.name == GENERATED_ANNOTATION)
}

impl Declaration {
    /// Whether the declaration stands for part of an enum class and is written by no source.
    pub fn is_generated(&self) -> bool {
        match self {
            Declaration::Function(f) => is_generated(&f.annotations),
            Declaration::Var(v) => is_generated(&v.annotations),
            Declaration::ExtensionProperty(p) => is_generated(&p.annotations),
            Declaration::Class(c) => is_generated(&c.annotations),
            Declaration::Struct(_) | Declaration::Enum(_) => false,
        }
    }
}

impl ClassDecl {
    /// Whether the class is declared `enum class`.
    pub fn is_enum(&self) -> bool {
        self.entries.is_some()
    }

    /// The type the enum class declares: a Prism enum of its entries, without payloads, that
    /// keeps the class as written.
    pub fn enum_type_declaration(&self) -> EnumDecl {
        let entries = self.entries.as_deref().unwrap_or_default();
        EnumDecl {
            annotations: self.annotations.clone(),
            visibility: self.visibility,
            name: self.name.clone(),
            name_span: self.name_span,
            type_parameters: Vec::new(),
            marker: None,
            variants: entries
                .iter()
                .map(|entry| EnumVariant {
                    name: entry.name.clone(),
                    fields: Vec::new(),
                    span: entry.name_span,
                })
                .collect(),
            span: self.span,
            class_form: Some(Box::new(self.clone())),
        }
    }

    /// The declarations the enum class stands for beside its type
    /// ([`Self::enum_type_declaration`]): the hidden entry class and table when it has state,
    /// its members as extensions, and its `entries`.
    pub fn enum_class_declarations(&self) -> Vec<Declaration> {
        let entries = self.entries.as_deref().unwrap_or_default();
        let span = self.name_span;
        let generated = || {
            vec![Annotation {
                target: None,
                name: GENERATED_ANNOTATION.to_string(),
                arguments: None,
                span,
            }]
        };
        let enum_type = || Type::named(self.name.clone(), span);
        let list_of = |element: Type| {
            Type::new(
                TypeKind::Named {
                    name: "List".to_string(),
                    type_args: vec![element],
                },
                span,
            )
        };
        let call = |callee: Expr, args: Vec<CallArg>, span: Span| {
            Expr::new(
                ExprKind::Call {
                    callee: Box::new(callee),
                    type_arguments: Vec::new(),
                    args,
                },
                span,
            )
        };
        let argument = |value: Expr| CallArg {
            name: None,
            span: value.span,
            value,
            is_trailing_lambda: false,
            is_spread: false,
        };
        let ident = |name: &str, span: Span| Expr::new(ExprKind::Ident(name.to_string()), span);

        let mut declarations = Vec::new();

        // A member's visibility: the one written, else the class's. A function whose result
        // type is inferred stays in its file, which then is all that may call it.
        let member_visibility = |written: Option<Visibility>| match written {
            Some(Visibility::Protected) | Some(Visibility::Private) => Visibility::Private,
            Some(visibility) => visibility,
            None => self.visibility,
        };

        // The state of the entries: the constructor's parameters, the stored and delegated
        // properties, the initializers and secondary constructors, in a hidden class of one
        // object per entry.
        let holds_state = |property: &crate::class::PropertyDecl| {
            property.is_stored() || property.delegate.is_some()
        };
        let stored: Vec<&crate::class::PropertyDecl> = self
            .members
            .iter()
            .filter_map(|member| match member {
                ClassMember::Property(property) if holds_state(property) => Some(property),
                _ => None,
            })
            .collect();
        let has_init = self
            .members
            .iter()
            .any(|member| matches!(member, ClassMember::Init(_)));
        let has_state = self.constructor.is_some()
            || !stored.is_empty()
            // Arguments without a constructor are checked against the entry class's, which
            // has no parameter.
            || entries.iter().any(|entry| entry.arguments.is_some())
            || has_init
            || self
                .members
                .iter()
                .any(|member| matches!(member, ClassMember::Constructor(_)));
        let table_read = |member: &str, span: Span| {
            let table = ident(&table_name(&self.name), span);
            let ordinal = Expr::new(
                ExprKind::MemberAccess {
                    target: Box::new(Expr::new(ExprKind::This, span)),
                    member: "ordinal".to_string(),
                    is_safe_nav: false,
                },
                span,
            );
            let entry = Expr::new(
                ExprKind::Index {
                    target: Box::new(table),
                    indices: vec![ordinal],
                },
                span,
            );
            Expr::new(
                ExprKind::MemberAccess {
                    target: Box::new(entry),
                    member: member.to_string(),
                    is_safe_nav: false,
                },
                span,
            )
        };
        // A property's read borrows its entry's object in the table, which takes no share of it
        // (half the instructions of reading through a temporary share): `{ val entry =
        // &E$table[this.ordinal]; return entry.p }`.
        let table_borrow = |member: &str, span: Span| {
            let ExprKind::MemberAccess { target, .. } = table_read(member, span).kind else {
                unreachable!("a table read is a member access")
            };
            let borrow = Expr::new(
                ExprKind::Unary {
                    op: crate::expr::UnaryOp::Borrow,
                    expr: target,
                },
                span,
            );
            let entry = Statement {
                kind: StatementKind::Local {
                    is_var: false,
                    name: "entry#".to_string(),
                    ty: None,
                    initializer: borrow,
                    delegate: None,
                },
                span,
                annotations: Vec::new(),
            };
            let read = Expr::new(
                ExprKind::MemberAccess {
                    target: Box::new(ident("entry#", span)),
                    member: member.to_string(),
                    is_safe_nav: false,
                },
                span,
            );
            FunctionBody::Block(Block {
                statements: vec![entry],
                tail: Some(Box::new(read)),
                span,
                close_brace: span,
            })
        };
        let property_extension =
            |name: &str, ty: &Type, is_var: bool, visibility: Option<Visibility>, span: Span| {
                let setter = is_var.then(|| {
                    let assignment = Statement {
                        kind: StatementKind::Assign {
                            target: table_read(name, span),
                            value: ident("value", span),
                        },
                        span,
                        annotations: Vec::new(),
                    };
                    Box::new(Setter {
                        annotations: Vec::new(),
                        parameter: "value".to_string(),
                        parameter_span: span,
                        parameter_type: None,
                        body: FunctionBody::Block(Block {
                            statements: vec![assignment],
                            tail: None,
                            span,
                            close_brace: span,
                        }),
                        // A span of its own, after the getter's: the type checker files items
                        // by span.
                        span: Span {
                            start: span.end,
                            ..span
                        },
                    })
                });
                Declaration::ExtensionProperty(ExtensionPropertyDecl {
                    annotations: generated(),
                    visibility: member_visibility(visibility),
                    library: None,
                    type_parameters: Vec::new(),
                    receiver: enum_type(),
                    name: name.to_string(),
                    ty: ty.clone(),
                    writable: is_var,
                    getter: Some(Getter {
                        annotations: Vec::new(),
                        is_compose: false,
                        body: table_borrow(name, span),
                        span,
                    }),
                    setter,
                    span,
                })
            };
        if has_state {
            let mut entry_class = self.clone();
            entry_class.annotations = generated();
            // Every declaration has a span of its own: the type checker files items by span.
            entry_class.span = Span {
                end: self.name_span.end,
                ..self.span
            };
            entry_class.name = entry_class_name(&self.name);
            entry_class.qualified_name = entry_class.name.clone();
            entry_class.visibility = Visibility::Private;
            entry_class.visibility_written = false;
            entry_class.supertypes = Vec::new();
            entry_class.entries = None;
            let provide_entry_self = !stored.is_empty() || has_init;
            if let Some(constructor) = &mut entry_class.constructor {
                constructor.visibility = None;
                for parameter in &mut constructor.params {
                    if let Some(property) = &mut parameter.property {
                        *property = PropertyModifier {
                            is_var: property.is_var,
                            visibility: None,
                        };
                    }
                }
            }
            if provide_entry_self {
                let entry_self_param = crate::class::ConstructorParam {
                    property: Some(PropertyModifier {
                        is_var: false,
                        visibility: Some(Visibility::Private),
                    }),
                    modifiers: crate::class::Modifiers::default(),
                    param: crate::decl::Param {
                        annotations: Vec::new(),
                        name: "entry$self".to_string(),
                        ty: enum_type(),
                        kind: crate::ParameterKind::Plain,
                        inline_modifier: crate::decl::InlineModifier::None,
                        default_value: None,
                        is_vararg: false,
                        span,
                    },
                    span,
                };
                match &mut entry_class.constructor {
                    Some(constructor) => constructor.params.insert(0, entry_self_param),
                    None => {
                        entry_class.constructor = Some(crate::class::PrimaryConstructor {
                            visibility: None,
                            has_keyword: false,
                            params: vec![entry_self_param],
                            span,
                        });
                    }
                }
            }
            entry_class.members = self
                .members
                .iter()
                .filter_map(|member| match member {
                    ClassMember::Property(property) if holds_state(property) => {
                        let mut property = property.clone();
                        property.visibility = None;
                        if let Some(setter) = &mut property.setter {
                            setter.visibility = None;
                        }
                        Some(ClassMember::Property(property))
                    }
                    ClassMember::Init(_) => Some(member.clone()),
                    ClassMember::Constructor(secondary) => {
                        let mut secondary = secondary.clone();
                        if provide_entry_self {
                            secondary.params.insert(
                                0,
                                crate::decl::Param {
                                    annotations: Vec::new(),
                                    name: "entry$self".to_string(),
                                    ty: enum_type(),
                                    kind: crate::ParameterKind::Plain,
                                    inline_modifier: crate::decl::InlineModifier::None,
                                    default_value: None,
                                    is_vararg: false,
                                    span: secondary.span,
                                },
                            );
                            if !secondary.super_call {
                                match &mut secondary.delegation {
                                    Some((args, _)) => {
                                        args.insert(
                                            0,
                                            argument(ident("entry$self", secondary.span)),
                                        );
                                    }
                                    None if self.constructor.is_none() => {
                                        secondary.delegation = Some((
                                            vec![argument(ident("entry$self", secondary.span))],
                                            secondary.span,
                                        ));
                                    }
                                    None => {}
                                }
                            }
                        }
                        Some(ClassMember::Constructor(secondary))
                    }
                    _ => None,
                })
                .collect();
            if provide_entry_self {
                let declares = |member_name: &str| {
                    self.constructor
                        .as_ref()
                        .is_some_and(|c| c.params.iter().any(|p| p.param.name == member_name))
                        || self.members.iter().any(|m| match m {
                            ClassMember::Property(p) => p.name == member_name,
                            _ => false,
                        })
                };
                let entry_getter = |member_name: &str, ty_name: &str, prop_span: Span| {
                    ClassMember::Property(crate::class::PropertyDecl {
                        annotations: Vec::new(),
                        visibility: Some(Visibility::Private),
                        modifiers: crate::class::Modifiers::default(),
                        is_var: false,
                        is_const: false,
                        name: member_name.to_string(),
                        name_span: prop_span,
                        ty: Some(Type::named(ty_name, prop_span)),
                        initializer: None,
                        delegate: None,
                        getter: Some(Getter {
                            annotations: Vec::new(),
                            is_compose: false,
                            body: FunctionBody::Expr(Expr::new(
                                ExprKind::MemberAccess {
                                    target: Box::new(ident("entry$self", prop_span)),
                                    member: member_name.to_string(),
                                    is_safe_nav: false,
                                },
                                prop_span,
                            )),
                            span: prop_span,
                        }),
                        setter: None,
                        getter_first: true,
                        uses_field: false,
                        span: prop_span,
                    })
                };
                if !declares("name") {
                    let prop_span = Span::new(
                        self.span.start,
                        self.span.start + 1,
                        self.span.line,
                        self.span.column,
                    );
                    entry_class
                        .members
                        .push(entry_getter("name", "String", prop_span));
                }
                if !declares("ordinal") {
                    let prop_span = Span::new(
                        self.span.start,
                        self.span.start + 2,
                        self.span.line,
                        self.span.column,
                    );
                    entry_class
                        .members
                        .push(entry_getter("ordinal", "Int", prop_span));
                }
            }
            declarations.push(Declaration::Class(entry_class));

            let objects = entries
                .iter()
                .map(|entry| {
                    let mut arguments = entry.arguments.clone().unwrap_or_default();
                    if provide_entry_self {
                        let entry_ref = Expr::new(
                            ExprKind::MemberAccess {
                                target: Box::new(ident(&self.name, entry.name_span)),
                                member: entry.name.clone(),
                                is_safe_nav: false,
                            },
                            entry.name_span,
                        );
                        arguments.insert(0, argument(entry_ref));
                    }
                    argument(call(
                        ident(&entry_class_name(&self.name), entry.name_span),
                        arguments,
                        entry.span,
                    ))
                })
                .collect();
            let entry_type = Type::named(entry_class_name(&self.name), span);
            let table_span = match (entries.first(), entries.last()) {
                (Some(first), Some(last)) => first.span.merge(last.span),
                _ => Span {
                    end: span.start,
                    ..span
                },
            };
            declarations.push(Declaration::Var(TopLevelVarDecl {
                annotations: generated(),
                visibility: Visibility::Private,
                is_const: false,
                name: table_name(&self.name),
                ty: Some(list_of(entry_type)),
                initializer: call(ident(LIST_BUILDER, span), objects, table_span),
                span: table_span,
            }));
            if let Some(constructor) = &self.constructor {
                for parameter in &constructor.params {
                    if let Some(property) = parameter.property {
                        declarations.push(property_extension(
                            &parameter.param.name,
                            &parameter.param.ty,
                            property.is_var,
                            property.visibility,
                            parameter.param.span,
                        ));
                    }
                }
            }
            for property in &stored {
                if let Some(ty) = &property.ty {
                    declarations.push(property_extension(
                        &property.name,
                        ty,
                        property.is_var,
                        property.visibility,
                        property.name_span,
                    ));
                }
            }
        }

        // Members: a computed property and a function are extensions of the enum class.
        for member in &self.members {
            match member {
                ClassMember::Property(property) if !holds_state(property) => {
                    let Some(ty) = &property.ty else { continue };
                    declarations.push(Declaration::ExtensionProperty(ExtensionPropertyDecl {
                        annotations: generated(),
                        visibility: member_visibility(property.visibility),
                        library: None,
                        type_parameters: Vec::new(),
                        receiver: enum_type(),
                        name: property.name.clone(),
                        ty: ty.clone(),
                        writable: property.is_var,
                        getter: property.getter.clone(),
                        setter: property
                            .written_setter()
                            .map(|setter| Box::new(setter.clone())),
                        span: property.span,
                    }));
                }
                ClassMember::Function(member) => {
                    let mut function: FunctionDecl = member.function.clone();
                    let mut annotations = generated();
                    annotations.append(&mut function.annotations);
                    function.annotations = annotations;
                    let written = member.visibility_written.then_some(function.visibility);
                    function.visibility = match &function.body {
                        Some(FunctionBody::Expr(_)) if function.return_type.is_none() => {
                            Visibility::Private
                        }
                        _ => member_visibility(written),
                    };
                    function.receiver = Some(Box::new(Receiver {
                        ty: enum_type(),
                        mode: ReceiverMode::Shared,
                        span: function.span,
                    }));
                    declarations.push(Declaration::Function(function));
                }
                _ => {}
            }
        }

        // `entries`: the entries in order.
        let values = entries
            .iter()
            .map(|entry| {
                argument(Expr::new(
                    ExprKind::MemberAccess {
                        target: Box::new(ident(&self.name, entry.name_span)),
                        member: entry.name.clone(),
                        is_safe_nav: false,
                    },
                    entry.name_span,
                ))
            })
            .collect();
        // A span of its own, empty, after the class's name.
        let entries_span = Span {
            start: span.end,
            ..span
        };
        declarations.push(Declaration::Var(TopLevelVarDecl {
            annotations: generated(),
            visibility: self.visibility,
            is_const: false,
            name: entries_name(&self.name),
            ty: Some(list_of(enum_type())),
            initializer: call(ident(LIST_BUILDER, span), values, span),
            span: entries_span,
        }));
        declarations
    }
}
