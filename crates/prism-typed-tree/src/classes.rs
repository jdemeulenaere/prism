//! Class types after the type checker (D2 of `classes`).
//!
//! The type checker and the typed tree give a class value its own type, [`Type::Class`], so
//! that every rule about what the program wrote, and every diagnostic, names the class. From
//! MIR on, a class value is the share of its contents, `Rc<Struct { id }>`, and is judged and
//! compiled by the machinery of shares. [`TypedFile::with_lowered_classes`] is where the one
//! becomes the other: it rewrites every type of a file, and nothing else.
//!
//! Declaration paths keep their class types: a path names a declaration, a member's by its
//! class, and is compared and printed, never laid out.

use crate::tree::{
    Body, Call, CompoundFunction, ExpressionKind, ForIteration, Item, Pattern, ProtocolCall,
    StatementKind, TypedFile,
};
use crate::types::Type;

fn lower(ty: &mut Type) {
    if ty.mentions_class() {
        *ty = ty.lowered_classes();
    }
}

/// Lowers the type a test or a cast checks for: an interface, or the nullable of one, stays
/// itself, since the test reads the interface's id (D16 of `interfaces-and-inheritance`);
/// everything else is lowered.
fn lower_tested(ty: &mut Type) {
    let interface = match ty {
        Type::Interface { .. } => true,
        Type::Nullable(inner) => matches!(inner.as_ref(), Type::Interface { .. }),
        _ => false,
    };
    if !interface {
        lower(ty);
    }
}

fn lower_all(types: &mut [Type]) {
    for ty in types {
        lower(ty);
    }
}

fn lower_parameters(parameters: &mut [(Option<String>, Type)]) {
    for (_, ty) in parameters {
        lower(ty);
    }
}

fn lower_call(call: &mut Call) {
    lower_parameters(&mut call.parameters);
    lower_all(&mut call.type_arguments);
}

fn lower_protocol_call(call: &mut ProtocolCall) {
    lower_parameters(&mut call.parameters);
    lower_all(&mut call.type_arguments);
}

fn lower_compound_function(function: &mut CompoundFunction) {
    lower_parameters(&mut function.parameters);
    lower_all(&mut function.type_arguments);
}

fn lower_pattern(pattern: &mut Pattern) {
    match pattern {
        Pattern::Variant {
            arguments, fields, ..
        }
        | Pattern::Struct {
            arguments, fields, ..
        } => {
            lower_all(arguments);
            for field in fields {
                lower_pattern(field);
            }
        }
        Pattern::NonNull(inner) | Pattern::Deref(inner) => lower_pattern(inner),
        Pattern::Wildcard
        | Pattern::Binding { .. }
        | Pattern::Value(_)
        | Pattern::Range { .. }
        | Pattern::Condition(_)
        | Pattern::Else => {}
    }
}

fn lower_body(body: &mut Body) {
    for (_, local) in body.locals.iter_mut() {
        lower(&mut local.ty);
    }
    for (_, expression) in body.expressions.iter_mut() {
        match &expression.kind {
            ExpressionKind::Coerce {
                kind: crate::tree::CoercionKind::Unbox | crate::tree::CoercionKind::UnboxOrNull,
                ..
            } => lower_tested(&mut expression.ty),
            _ => lower(&mut expression.ty),
        }
        match &mut expression.kind {
            ExpressionKind::TypeTest { target, .. } => lower_tested(target),
            ExpressionKind::Call(call) => lower_call(call),
            ExpressionKind::Construct { fields, .. } => {
                for field in fields {
                    lower(&mut field.ty);
                }
            }
            ExpressionKind::When { branches, .. } => {
                for branch in branches {
                    for pattern in &mut branch.patterns {
                        lower_pattern(pattern);
                    }
                }
            }
            _ => {}
        }
    }
    for (_, statement) in body.statements.iter_mut() {
        match &mut statement.kind {
            StatementKind::CompoundAssign {
                function: Some(function),
                ..
            } => lower_compound_function(function),
            StatementKind::For {
                iteration: ForIteration::Cursor(protocol),
                ..
            } => {
                lower_protocol_call(&mut protocol.iterator);
                lower_protocol_call(&mut protocol.has_next);
                lower_protocol_call(&mut protocol.next);
                lower(&mut protocol.cursor);
                lower(&mut protocol.element);
            }
            StatementKind::For {
                iteration: ForIteration::Protocol(protocol),
                ..
            } => lower(&mut protocol.element),
            StatementKind::Destructure { pattern, .. } => lower_pattern(pattern),
            _ => {}
        }
    }
}

impl TypedFile {
    /// The file with every class type replaced by the share of its contents
    /// ([`Self::lower_classes`], on a copy of the file): for a caller that still reads the
    /// tree with its class types, such as a dump.
    pub fn with_lowered_classes(&self) -> TypedFile {
        let mut file = self.clone();
        file.lower_classes();
        file
    }

    /// Replaces every class type of the file by the share of its contents
    /// ([`Type::lowered_classes`]), in place: in its items' signatures, in its bodies'
    /// bindings and nodes, and in its type table. Linear in the file, and without the copy
    /// of the tree, which costs more than the rewrite.
    pub fn lower_classes(&mut self) {
        let file = self;
        file.types = file.types.lowered_classes().into_owned();
        for item in &mut file.items {
            match item {
                Item::Function(function) => {
                    if let Some((_, receiver)) = &mut function.receiver {
                        lower(receiver);
                    }
                    if let Some(context) = &mut function.context {
                        lower(&mut context.1);
                    }
                    for (_, ty) in &mut function.parameters {
                        lower(ty);
                    }
                    lower(&mut function.return_type);
                }
                Item::Struct(structure) => {
                    for (_, _, ty) in &mut structure.fields {
                        lower(ty);
                    }
                }
                Item::Enum(enumeration) => {
                    for (_, payloads) in &mut enumeration.variants {
                        lower_all(payloads);
                    }
                }
                Item::Value(value) => lower(&mut value.ty),
                Item::Class(class) => {
                    for property in &mut class.properties {
                        lower(&mut property.ty);
                    }
                }
            }
        }
        for (_, body) in file.bodies.iter_mut() {
            lower_body(body);
        }
    }
}
