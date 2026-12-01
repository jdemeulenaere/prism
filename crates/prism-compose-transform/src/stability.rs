//! Parameters that can be kept, and restartable composables (D7 of `compose-transform`, D8 of
//! `composable-arguments-outlive`).
//!
//! There is no stability inference: a composable returning `Unit` is restartable, and so
//! skippable, when every parameter can be kept. A parameter can be kept when its type is `Copy`
//! and holds no borrow, by its declared markers alone (a type parameter only by its `Copy`
//! bound), compared by `==`; or when it is a shared reference `&T` to any type, a function
//! type included, or a nullable of one, kept as its address and compared by it: whatever a
//! composable is given outlives it (D1 of `composable-arguments-outlive`). By-value values
//! that are not `Copy` (an owned function value, composable content), and `&mut` borrows cannot
//! be kept: a restart could pass them again only by cloning or aliasing. Deciding it costs one
//! marker lookup per parameter type, and nothing reads fields, bodies or other files.

use prism_mir::{Body, BodyOwner, LocalId};
use prism_typed_tree::{Type, TypeTable};

/// Whether a parameter of type `ty` can be kept: a `Copy` value without borrows, a string,
/// kept as a reference to it and compared by `==` (D13 of `strings-as-objects`), a function
/// value (nullable or not, composable content included), kept by a share and compared by word
/// then D8 (`shared-function-values` D10), or a shared reference, kept as its address (D8 of
/// `composable-arguments-outlive`).
pub fn is_keepable(ty: &Type, types: &TypeTable) -> bool {
    // An object of a class, a data class included, is kept by a share and compared by
    // identity, or by `==` for a data class of values (D8 of `data-enum-sealed`). A value of
    // an interface type, a word, is kept by a share of its object and compared by the word's
    // `==`, which is identity unless its class declares `equals` (compose, "Parameters That
    // Can Be Kept").
    if is_shared_reference(ty)
        || ty.is_string_value()
        || ty.is_function_value()
        || types.is_object_reference(ty)
        || ty.is_word()
    {
        return true;
    }
    types.is_copy(ty) && ty.reference_outside_functions().is_none() && !is_reference(ty)
}

/// Whether a kept parameter of type `ty` is kept as another reference to it, which the slot
/// owns: a string (D13 of `strings-as-objects`), a function value (`shared-function-values`
/// D10), or a share of an object (D8 of `data-enum-sealed`), the only shares a parameter can
/// be kept as.
pub fn is_kept_by_share(ty: &Type) -> bool {
    let payload = match ty {
        Type::Nullable(inner) => inner.as_ref(),
        other => other,
    };
    ty.is_string_value() || ty.is_function_value() || matches!(payload, Type::Rc(_)) || ty.is_word()
}

/// Whether `ty` is a shared borrow `&T` or a nullable `(&T)?` of one.
fn is_shared_reference(ty: &Type) -> bool {
    match ty {
        Type::Reference { mutable, .. } => !mutable,
        Type::Nullable(inner) => matches!(**inner, Type::Reference { mutable: false, .. }),
        _ => false,
    }
}

fn is_reference(ty: &Type) -> bool {
    match ty {
        Type::Reference { .. } => true,
        Type::Nullable(inner) => is_reference(inner),
        _ => false,
    }
}

/// Whether the composable function `body` is skippable: it returns `Unit` and every parameter,
/// the context and the receiver included, can be kept. Closures never are (D14).
pub fn is_skippable(body: &Body, types: &TypeTable) -> bool {
    // A composable with explicit groups never skips (D5 of `compose-library-in-prism`).
    if !body.is_compose || body.explicit_groups || !matches!(body.owner, BodyOwner::Function(_)) {
        return false;
    }
    if *body.return_type() != Type::Unit {
        return false;
    }
    (1..=body.argument_count).all(|index| {
        let local = &body.locals[LocalId(index as u32)];
        !local.is_inline_parameter && is_keepable(&local.ty, types)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism_ast::TypeMarker;
    use prism_typed_tree::{NominalId, TypeDef, TypeParameter};

    fn types() -> TypeTable {
        let mut types = TypeTable::with_builtins();
        for (name, marker) in [("Point", Some(TypeMarker::Copy)), ("User", None)] {
            let id = NominalId::new("main", name);
            types.insert_definition(
                id.clone(),
                TypeDef::Struct {
                    parameters: Vec::new(),
                    fields: vec![("x".to_string(), false, Type::Int)],
                },
            );
            types.insert_marker(id, marker, Vec::new());
        }
        types
    }

    fn function(is_compose: bool) -> Type {
        Type::function(is_compose, Vec::new(), Type::Unit)
    }

    fn shared(ty: Type) -> Type {
        Type::Reference {
            mutable: false,
            inner: Box::new(ty),
        }
    }

    /// compose, "Parameters That Can Be Kept".
    #[test]
    fn keepability_follows_parameter_types() {
        let types = types();
        let parameter = |bound| {
            Type::Parameter(TypeParameter {
                index: 0,
                name: "T".to_string(),
                bound,
                ..Default::default()
            })
        };
        let keepable = [
            Type::Int,
            Type::Double,
            Type::Bool,
            Type::Char,
            Type::Int.nullable(),
            Type::plain_struct(NominalId::new("main", "Point")),
            parameter(Some(TypeMarker::Copy)),
            shared(Type::Int),
            Type::String,
            Type::String.nullable(),
            shared(Type::String).nullable(),
            shared(function(false)),
            shared(function(false)).nullable(),
            function(false),
            function(false).nullable(),
            function(true),
            function(true).nullable(),
            Type::Any,
            Type::Any.nullable(),
        ];
        for ty in &keepable {
            assert!(is_keepable(ty, &types), "{} can be kept", ty);
        }
        let unkeepable = [
            Type::plain_struct(NominalId::new("main", "User")),
            Type::Reference {
                mutable: true,
                inner: Box::new(Type::Int),
            },
            parameter(None),
            parameter(Some(TypeMarker::Clone)),
            Type::Heap(Box::new(Type::Int)),
        ];
        for ty in &unkeepable {
            assert!(!is_keepable(ty, &types), "{} cannot be kept", ty);
        }
    }
}
