//! The line to write for a member used from another file whose declaration gives no type
//! (`E4043`, D14 of `classes`).
//!
//! The file that reports the error knows the member by name only: its inferred type is in no
//! ABI, so that no other file's check depends on a body. The help quotes the declaration with
//! the type written in, which takes the declaring file's own check. That check runs here, on
//! the error path only, once per declaring file: a program that compiles never pays for it.

use prism_ast::{ClassDecl, ClassMember, Declaration, FunctionBody};
use prism_resolver::{DependencyGraph, SourceNode};
use prism_typechecker::TypeError;
use prism_typed_tree::{Item, NominalId, Type, TypedFile};
use std::cell::Cell;
use std::collections::HashMap;
use std::path::Path;

thread_local! {
    /// Whether a declaring file is being checked for its members' types: its own `E4043`
    /// errors are not quoted, so two files that use each other's members end.
    static QUOTING: Cell<bool> = const { Cell::new(false) };
}

/// Gives each `E4043` of `errors` the declaration of its member with the inferred type
/// written in, when the declaring file's check, `check`, infers one.
pub(crate) fn quote_unwritten_members(
    graph: &DependencyGraph,
    module_of: impl Fn(&SourceNode) -> String,
    errors: &mut [TypeError],
    check: impl Fn(&Path) -> TypedFile,
) {
    let unwritten = |error: &TypeError| matches!(error, TypeError::TypeNotWritten { .. });
    if !errors.iter().any(unwritten) || QUOTING.with(Cell::get) {
        return;
    }
    QUOTING.with(|quoting| quoting.set(true));
    let mut checked: HashMap<String, Option<(&SourceNode, TypedFile)>> = HashMap::new();
    for error in errors.iter_mut() {
        let TypeError::TypeNotWritten {
            member,
            class,
            declaration,
            ..
        } = error
        else {
            continue;
        };
        let file = checked.entry(class.module.clone()).or_insert_with(|| {
            let node = graph
                .nodes
                .values()
                .find(|node| module_of(node) == class.module)?;
            Some((node, check(&node.path)))
        });
        if let Some((node, typed)) = file {
            *declaration = declaration_with_type(node, typed, class, member);
        }
    }
    QUOTING.with(|quoting| quoting.set(false));
}

/// The first line of the declaration of `member` in the class `class` of `node`, with the
/// type `typed` infers for it written where Kotlin writes it.
fn declaration_with_type(
    node: &SourceNode,
    typed: &TypedFile,
    class: &NominalId,
    member: &str,
) -> Option<String> {
    let declared =
        node.source_file()
            .declarations
            .iter()
            .find_map(|declaration| match declaration {
                Declaration::Class(declared) => class_named(declared, &class.name),
                _ => None,
            })?;
    let source = node.source.as_str();
    declared.members.iter().find_map(|declared| match declared {
        ClassMember::Property(property) if property.name == member && property.ty.is_none() => {
            let ty = property_type(typed, class, member)?;
            let head = source.get(property.span.start..property.name_span.end)?;
            let rest = source.get(property.name_span.end..property.span.end)?;
            Some(format!("{}: {}{}", head, ty, first_line(rest)))
        }
        ClassMember::Function(function)
            if function.function.name == member && function.function.return_type.is_none() =>
        {
            let function = &function.function;
            let Some(FunctionBody::Expr(body)) = &function.body else {
                return None;
            };
            let ty = function_type(typed, class, member)?;
            // The `=` of an expression body is the last one before the expression.
            let header = source.get(function.span.start..body.span.start)?;
            let equals = header.rfind('=')?;
            let rest = source.get(function.span.start + equals..function.span.end)?;
            Some(format!(
                "{}: {} {}",
                header[..equals].trim_end(),
                ty,
                first_line(rest)
            ))
        }
        _ => None,
    })
}

/// The class named `qualified` (`Outer.Inner`) among `class` and the classes nested in it.
fn class_named<'a>(class: &'a ClassDecl, qualified: &str) -> Option<&'a ClassDecl> {
    if class.qualified_name == qualified {
        return Some(class);
    }
    class.members.iter().find_map(|member| match member {
        ClassMember::Class(nested) => class_named(nested, qualified),
        _ => None,
    })
}

/// What stands on the first line of `text`, without the spaces that end it.
fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or("").trim_end()
}

/// The inferred type of the stored property `member` of `class`, as source writes it.
fn property_type(typed: &TypedFile, class: &NominalId, member: &str) -> Option<String> {
    typed.items.iter().find_map(|item| match item {
        Item::Class(item) if item.id == *class => item
            .properties
            .iter()
            .find(|property| property.name == member)
            .and_then(|property| written(&property.ty)),
        _ => None,
    })
}

/// The inferred result type of the member function `member` of `class`, as source writes it.
fn function_type(typed: &TypedFile, class: &NominalId, member: &str) -> Option<String> {
    typed.items.iter().find_map(|item| match item {
        Item::Function(function)
            if function.path.name == member
                && matches!(&function.path.receiver, Some(Type::Class { id, .. }) if id == class) =>
        {
            written(&function.return_type)
        }
        _ => None,
    })
}

/// `ty` as a declaration writes it, when the check gave a type.
fn written(ty: &Type) -> Option<String> {
    let text = ty.to_string();
    (!text.contains("<error>")).then_some(text)
}
