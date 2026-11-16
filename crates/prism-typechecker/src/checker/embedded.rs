//! Embedded fields (D7 of `library-state`): a library struct may annotate one `val` field
//! `@Embedded`, Go's embedded fields. A borrow of the struct then converts to a borrow of that
//! field where the field's type is expected, as an argument (the struct borrowed implicitly or
//! a reference to it) or a reference value, and a member or extension looked up on the struct
//! and not found continues on the field's type, with the receiver converted the same way. So
//! `&MutableState<T>` converts to `&State<T>` with no rule naming either type.
//!
//! The conversion is a borrow of the field, `&(*r).state` or `&s.state`: later stages see an
//! ordinary field borrow. Each test costs one map lookup of the struct's embedded field and a
//! type comparison; only one level is followed.

use super::ownership::{Adjustment, Site};
use super::TypeChecker;
use crate::types::{Type, TypeRelations};
use prism_typed_tree::{BorrowOrigin, ExpressionId, ExpressionKind};

impl TypeChecker {
    /// The embedded field of the struct `ty`, if it has one: its index, its name and its type
    /// with the struct's type arguments substituted.
    pub(super) fn embedded_field(&self, ty: &Type) -> Option<(usize, String, Type)> {
        let Type::Struct { id, arguments } = ty else {
            return None;
        };
        let index = self.types.embedded_field(id)?;
        let fields = self.types.struct_fields(id)?;
        let (name, _, _) = fields.get(index)?;
        let field_ty = self.types.instantiated_field(id, arguments, index)?;
        Some((index, name.clone(), field_ty))
    }

    /// The adjustment that lends the embedded field of `found` for a shared borrow `expected`
    /// of the field's type: from a reference to the struct at any site, or from the struct
    /// itself at an argument site, which borrows it implicitly.
    pub(super) fn embedded_coercion(
        &self,
        found: &Type,
        expected: &Type,
        site: Site,
    ) -> Option<Adjustment> {
        let Type::Reference {
            mutable: false,
            inner: wanted,
        } = expected
        else {
            return None;
        };
        let (structure, borrowed) = match found {
            Type::Reference { inner, .. } => (inner.as_ref(), true),
            other if matches!(site, Site::Argument { .. }) => (other, false),
            _ => return None,
        };
        let (_, _, field_ty) = self.embedded_field(structure)?;
        (field_ty != Type::Error && field_ty.is_assignable_in(wanted, &self.types))
            .then_some(Adjustment::Embedded { borrowed })
    }

    /// The embedded field of the struct place `structure`, a field node.
    pub(super) fn embedded_place(&mut self, structure: ExpressionId) -> ExpressionId {
        let structure = self.as_place(structure);
        let structure_ty = self.ty(structure);
        let (index, name, field_ty) = self
            .embedded_field(&structure_ty)
            .expect("an embedded field was found");
        let span = self.builder.span_of(structure);
        self.add(
            ExpressionKind::Field {
                base: structure,
                index,
                name,
            },
            field_ty,
            span,
        )
    }

    /// A shared borrow of the embedded field of the struct `value` reaches: through the
    /// reference `value` when `borrowed`, else of the struct `value` itself, lent where it lives
    /// or from a temporary.
    pub(super) fn borrow_embedded(&mut self, value: ExpressionId, borrowed: bool) -> ExpressionId {
        let structure = if borrowed {
            self.deref(value)
        } else {
            self.as_place(value)
        };
        let field = self.embedded_place(structure);
        self.borrow(false, BorrowOrigin::Argument, field)
    }

    /// The type an argument of type `found` is matched as against the declared `pattern`, for
    /// inference: the embedded field's type, under the same references, when `pattern` names
    /// another struct than `found` and the embedded field's type is that struct.
    pub(super) fn embedded_found_for_pattern(&self, pattern: &Type, found: &Type) -> Type {
        let pattern = match pattern {
            Type::Reference { inner, .. } => inner.as_ref(),
            other => other,
        };
        let Type::Struct { id: wanted, .. } = pattern else {
            return found.clone();
        };
        let (structure, layers) = match found {
            Type::Reference { mutable, inner } => (inner.as_ref(), Some(*mutable)),
            other => (other, None),
        };
        match structure {
            Type::Struct { id, .. } if id != wanted => {}
            _ => return found.clone(),
        }
        match self.embedded_field(structure) {
            Some((_, _, field_ty @ Type::Struct { .. })) if matches!(&field_ty, Type::Struct { id, .. } if id == wanted) => {
                match layers {
                    Some(mutable) => Type::Reference {
                        mutable,
                        inner: Box::new(field_ty),
                    },
                    None => field_ty,
                }
            }
            _ => found.clone(),
        }
    }
}
