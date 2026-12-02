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
    Body, BuiltinFunction, Call, Callee, CompoundFunction, ExpressionKind, ForIteration,
    FunctionItem, Item, Pattern, ProtocolCall, StatementKind, TypedFile, WrittenOf,
};
use crate::types::Type;

fn lower(ty: &mut Type) {
    if ty.mentions_class() {
        *ty = ty.lowered_classes();
    }
}

/// Lowers the type a test or a cast checks for: an interface, a function type (so its written
/// interface/class parameter and return identities reach runtime fingerprints and cast text), or
/// the nullable of one, stays itself (D16 of `interfaces-and-inheritance`, D1 of
/// `shared-function-values`); everything else is lowered.
fn lower_tested(ty: &mut Type) {
    let keep = match ty {
        Type::Interface { .. } | Type::Fn { .. } => true,
        Type::Nullable(inner) => {
            matches!(inner.as_ref(), Type::Interface { .. } | Type::Fn { .. })
        }
        _ => false,
    };
    if !keep {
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
    // `remember` keeps its value's type as written after its other type arguments: its slot's
    // fingerprint tells `MutableState<Int>` from `MutableState<String>`, both a word once
    // lowered (`compose`, "State Whose Type Changed Is Reset").
    let written = match (&call.callee, call.type_arguments.first()) {
        (Callee::Builtin(BuiltinFunction::Remember), Some(value)) if value.mentions_class() => {
            Some(value.clone())
        }
        _ => None,
    };
    lower_all(&mut call.type_arguments);
    call.type_arguments.extend(written);
}

/// The types of `function`'s arguments and result as written, when one of them names a class
/// or an interface ([`crate::Body::written_signature`]), one per argument in order. A receiver
/// over its type's own parameters (a member's, `G<T>`, or a generic extension's) is given as
/// lowered: its arguments are the callee's type parameters, words to every caller, so it tells
/// callers nothing its representation forgets, and a class that gains a type parameter keeps
/// its members' contracts, as its tables do.
fn written_function_signature(function: &FunctionItem) -> Option<Box<[Type]>> {
    let over_parameters = |ty: &Type| match ty {
        Type::Class { arguments, .. } | Type::Interface { arguments, .. } => arguments
            .iter()
            .all(|argument| matches!(argument, Type::Parameter(_))),
        _ => false,
    };
    let written: Vec<Type> = function
        .context
        .iter()
        .map(|context| context.1.clone())
        .chain(function.receiver.iter().map(|(_, ty)| {
            if over_parameters(ty) {
                ty.lowered_classes()
            } else {
                ty.clone()
            }
        }))
        .chain(function.parameters.iter().map(|(_, ty)| ty.clone()))
        .chain(std::iter::once(function.return_type.clone()))
        .collect();
    written
        .iter()
        .any(Type::mentions_class)
        .then(|| written.into_boxed_slice())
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
    // The written types of the closures (and function-reference adapters) and of the locals
    // they capture, which their contracts and runtime descriptors cover.
    let mut written = Vec::new();
    for (id, expression) in body.expressions.iter() {
        match &expression.kind {
            ExpressionKind::Closure { captures, .. } => {
                if expression.ty.mentions_class() || expression.ty.mentions_function_parameter() {
                    written.push((WrittenOf::Closure(id), expression.ty.clone()));
                }
                for capture in captures {
                    let ty = &body.locals[capture.local].ty;
                    let of = WrittenOf::Local(capture.local);
                    if ty.mentions_class() && !written.iter().any(|(key, _)| *key == of) {
                        written.push((of, ty.clone()));
                    }
                }
            }
            ExpressionKind::FunctionReference(_)
            | ExpressionKind::VariantConstructor { .. }
            | ExpressionKind::Coerce {
                kind: crate::tree::CoercionKind::Subtype,
                ..
            } if expression.ty.is_function_value()
                && (expression.ty.mentions_class()
                    || expression.ty.mentions_function_parameter()) =>
            {
                written.push((WrittenOf::Closure(id), expression.ty.clone()));
            }
            ExpressionKind::Coerce {
                value,
                kind: crate::tree::CoercionKind::AdaptFunction { .. },
            } => {
                if expression.ty.is_function_value()
                    && (expression.ty.mentions_class()
                        || expression.ty.mentions_function_parameter())
                {
                    written.push((WrittenOf::Closure(id), expression.ty.clone()));
                }
                let from_ty = &body.expressions[*value].ty;
                if from_ty.is_function_value()
                    && (from_ty.mentions_class() || from_ty.mentions_function_parameter())
                {
                    written.push((WrittenOf::AdapterFrom(id), from_ty.clone()));
                }
            }
            _ => {}
        }
    }
    body.written_closures = written;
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
            ExpressionKind::Try { catches, .. } => {
                for clause in catches {
                    lower(&mut clause.ty);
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
                    if let Some(written) = written_function_signature(function) {
                        file.bodies[function.body].written_signature = Some(written);
                    }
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
                Item::Value(value) => {
                    if value.ty.mentions_class() {
                        file.bodies[value.body].written_signature =
                            Some(vec![value.ty.clone()].into_boxed_slice());
                    }
                    lower(&mut value.ty)
                }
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
