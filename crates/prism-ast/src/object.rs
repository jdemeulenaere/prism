//! Object declarations (D10 of `data-enum-sealed`): `object Name`, `data object Name` and
//! `companion object [Name]`, as the declarations they stand for.
//!
//! An object is read as a final class without a constructor of its own ([`ClassDecl::object`]),
//! which the formatter prints, and the parser puts beside the file's declarations, for every
//! object at any depth, **its instance**: a hidden top-level `val Name$object: Name = Name()`
//! ([`instance_name`]), initialized on its first read by the top-level value mechanism (its
//! state byte, its protected call, the error for a read during its own initialization, the
//! retry after a raise, the drop at the end of `main`). The type checker reads the name of an
//! object in a value position as a read of that value, and rejects every other construction
//! (`E4047`). A data object's `toString()` and `hashCode()` are members the parser adds unless
//! the body declares them: its simple name, and Kotlin's hash of `<package>.<qualified name>`.
//! No name a generated declaration has can be written in source (`$`), and each carries the
//! annotation [`GENERATED_ANNOTATION`], which the formatter skips.

use crate::class::{ClassDecl, ClassMember, MemberFunction, Modifiers};
use crate::decl::{
    Annotation, Declaration, FunctionBody, FunctionDecl, TopLevelVarDecl, Visibility,
};
use crate::enum_class::GENERATED_ANNOTATION;
use crate::expr::{Expr, ExprKind, Literal};
use crate::types::Type;

/// What an object declaration declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObjectKind {
    /// `object Name` or `data object Name`, at the top level or in a class body.
    Object,
    /// `companion object [Name]` in a class or interface body: a nested object that `C.name`
    /// and `C` alone reach.
    Companion,
}

/// The name of a companion object written without one.
pub const COMPANION: &str = "Companion";

/// The name of the hidden top-level value holding the instance of the object `qualified`
/// (`Outer.Inner` gives `Outer$Inner$object`).
pub fn instance_name(qualified: &str) -> String {
    format!("{}$object", qualified.replace('.', "$"))
}

/// Whether `name` is the name of an object's hidden instance ([`instance_name`]).
pub fn is_instance_name(name: &str) -> bool {
    name.ends_with("$object")
}

/// Kotlin's `String.hashCode()` of `text`: `31 * h + unit` over its UTF-16 units.
pub fn kotlin_string_hash(text: &str) -> i32 {
    text.encode_utf16().fold(0i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

impl ClassDecl {
    /// Whether the declaration is an object or a companion object.
    pub fn is_object(&self) -> bool {
        self.object.is_some()
    }

    /// Whether the declaration is a companion object.
    pub fn is_companion(&self) -> bool {
        self.object == Some(ObjectKind::Companion)
    }

    /// The hidden instance of every object among the class and the classes nested in it, in
    /// declaration order. An object nested in a private class is private, as its class is.
    pub fn object_instances(&self) -> Vec<Declaration> {
        let mut out = Vec::new();
        collect_instances(self, false, &mut out);
        out
    }

    /// Adds a data object's `toString()` and `hashCode()`, here and in the classes nested
    /// here, unless its body declares them: the simple name, and the hash of the qualified
    /// name after the package (`probe.UiState.Loading`), as Kotlin generates them.
    pub fn add_data_object_members(&mut self, package: Option<&str>) {
        for member in &mut self.members {
            if let ClassMember::Class(nested) = member {
                nested.add_data_object_members(package);
            }
        }
        if !(self.is_object() && self.modifiers.is_data) {
            return;
        }
        let declares = |class: &ClassDecl, name: &str| {
            class
                .functions()
                .any(|f| f.function.name == name && f.function.params.is_empty())
        };
        let name_span = self.name_span;
        // Items are filed by their spans: each member has one no source position has (column
        // 0), empty for `toString`, one character long for `hashCode`.
        let member_span = |width: usize| {
            crate::span::Span::new(name_span.start, name_span.start + width, name_span.line, 0)
        };
        let member = |name: &str, return_type: &str, value: Literal, span: crate::span::Span| {
            let mut modifiers = Modifiers::default();
            modifiers.add("override");
            ClassMember::Function(MemberFunction {
                visibility_written: false,
                modifiers,
                function: FunctionDecl {
                    annotations: vec![Annotation {
                        target: None,
                        name: GENERATED_ANNOTATION.to_string(),
                        arguments: None,
                        span,
                    }],
                    context: None,
                    visibility: Visibility::Public,
                    is_compose: false,
                    is_inline: false,
                    is_operator: false,
                    receiver: None,
                    name: name.to_string(),
                    type_parameters: Vec::new(),
                    params: Vec::new(),
                    return_type: Some(Type::named(return_type.to_string(), span)),
                    body: Some(FunctionBody::Expr(Expr::new(
                        ExprKind::Literal(value),
                        span,
                    ))),
                    library: None,
                    span,
                },
                generated: None,
            })
        };
        let qualified = match package {
            Some(package) if !package.is_empty() => {
                format!("{}.{}", package, self.qualified_name)
            }
            _ => self.qualified_name.clone(),
        };
        let mut added = Vec::new();
        if !declares(self, "toString") {
            added.push(member(
                "toString",
                "String",
                Literal::String(self.name.clone()),
                member_span(0),
            ));
        }
        if !declares(self, "hashCode") {
            added.push(member(
                "hashCode",
                "Int",
                Literal::Int(i64::from(kotlin_string_hash(&qualified))),
                member_span(1),
            ));
        }
        self.members.splice(0..0, added);
    }
}

/// Whether `member` is a member the parser added to a data object, which no source writes.
pub fn is_generated_member(member: &ClassMember) -> bool {
    matches!(member, ClassMember::Function(function)
        if function.generated.is_some() || crate::enum_class::is_generated(&function.function.annotations))
}

fn collect_instances(class: &ClassDecl, private_outer: bool, out: &mut Vec<Declaration>) {
    let private = private_outer || class.visibility == Visibility::Private;
    if class.is_object() {
        let span = class.name_span;
        let callee = class
            .qualified_name
            .split('.')
            .fold(None::<Expr>, |target, part| {
                Some(match target {
                    None => Expr::new(ExprKind::Ident(part.to_string()), span),
                    Some(target) => Expr::new(
                        ExprKind::MemberAccess {
                            target: Box::new(target),
                            member: part.to_string(),
                            is_safe_nav: false,
                        },
                        span,
                    ),
                })
            })
            .expect("a qualified name has a part");
        out.push(Declaration::Var(TopLevelVarDecl {
            annotations: vec![Annotation {
                target: None,
                name: GENERATED_ANNOTATION.to_string(),
                arguments: None,
                span,
            }],
            visibility: if private {
                Visibility::Private
            } else {
                class.visibility
            },
            is_const: false,
            name: instance_name(&class.qualified_name),
            ty: Some(Type::named(class.qualified_name.clone(), span)),
            initializer: Expr::new(
                ExprKind::Call {
                    callee: Box::new(callee),
                    type_arguments: Vec::new(),
                    args: Vec::new(),
                },
                span,
            ),
            // Items are filed by where they start: the value starts where its class ends,
            // where nothing else starts.
            span: crate::span::Span::new(class.span.end, class.span.end, span.line, 0),
        }));
    }
    for member in &class.members {
        if let ClassMember::Class(nested) = member {
            collect_instances(nested, private, out);
        }
    }
}
