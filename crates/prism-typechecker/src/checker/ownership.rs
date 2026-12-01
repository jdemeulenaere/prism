//! Ownership: the single-owner memory model in the type checker.
//!
//! Everything that implements moves, borrows and references, the `Copy` and `Clone` markers,
//! `Heap<T>`, `Rc<T>`, `clone()`, `unbox()`, receiver modes and what a default value or a
//! closure keeps borrowed is here, so that the migration to automatic sharing
//! (`docs/design/memory-model.md`) can delete this module at its last stage. What the rest
//! of the checker uses is `pub(super)`: types and functions are imported by name from
//! `super::ownership`, and methods are called on the checker. A function of another module
//! that holds a share of this logic is marked `// Also ownership:`.

use super::arguments::{parameter_list, CheckedArguments, GenericSignature, NormalizedArguments};
use super::declarations::type_parameters_of;
use super::names::binding_name;
use super::{Origin, TypeChecker, THIS};
use crate::error::TypeError;
use crate::scope::{Mutability, SymbolKind};
use crate::types::{NominalId, Type, TypeRelations};
use prism_ast::decl::{Declaration, ReceiverMode};
use prism_ast::expr::{CallArg, Expr, ExprKind, UnaryOp};
use prism_ast::module::SourceFile;
use prism_ast::{Span, TypeMarker};
use prism_typed_tree::{
    Argument, BorrowOrigin, BuiltinFunction, Call, Callee, ExpressionId, ExpressionKind,
    ParameterKind, SafeNavigationOrigin,
};

/// The name of the built-in box type and of its constructor (D2 of `heap-boxes`).
pub(super) const HEAP: &str = "Heap";

/// The name of the built-in shared owner and of its constructor (D1 of `shared-references`),
/// reserved like [`HEAP`].
pub(super) const RC: &str = "Rc";

/// Helper to peel reference (`&T`, `&mut T`) and `Heap<T>` indirection layers to access the underlying nominal type.
pub fn peel_indirection(mut ty: &Type) -> &Type {
    loop {
        match ty {
            Type::Reference { inner, .. } => ty = inner,
            Type::Heap(inner) | Type::Rc(inner) => ty = inner,
            _ => return ty,
        }
    }
}

/// Peels reference (`&T`, `&mut T`) layers, keeping `Heap<T>`.
pub(super) fn peel_references(mut ty: &Type) -> &Type {
    while let Type::Reference { inner, .. } = ty {
        ty = inner;
    }
    ty
}

/// How a value is made to fit the type expected where it is used, when its own type is not
/// assignable as it is (the `references` spec). [`TypeChecker::apply_adjustment`] turns it into
/// typed-tree nodes (D5 of `typed-tree`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Adjustment {
    /// The value is used as it is: moved, or copied when it is `Copy`.
    None,
    /// A `Copy` value read out of `layers` references and boxes, inside a `?` when
    /// `through_nullable` (`(&Int)?` used as an `Int?`).
    CopyOut {
        layers: usize,
        through_nullable: bool,
    },
    /// An argument place borrowed where it lives (`greet(name)`).
    Borrow,
    /// An argument that is not a place, evaluated into a temporary that is borrowed until the end
    /// of the statement (`greet("Ada")`).
    BorrowTemporary,
    /// An argument place of type `T?` borrowed as a `(&T)?` (`show(u.nick)`).
    BorrowContents,
    /// An argument place of type `&mut T` reborrowed for the call instead of moved.
    Reborrow,
    /// A borrowed nullable `&(T?)` read as an optional borrow `(&T)?`.
    NullableView,
    /// The contents of a box borrowed (D4 of `heap-boxes`), reached by `steps` dereferences of
    /// references and boxes and, when `through_nullable`, the payload of one nullable: an
    /// argument lending them to a reference parameter (`eval(h)` for `h: Heap<Expr>`), or a
    /// borrowed box viewed as borrowed contents (`&Heap<T>` as `&T`, `&(Heap<T>?)` as `(&T)?`).
    BoxContents {
        steps: usize,
        through_nullable: bool,
        mutable: bool,
        origin: BorrowOrigin,
    },
    /// The embedded field of a struct borrowed shared (D7 of `library-state`): through a
    /// reference to the struct when `borrowed`, else the struct itself, an argument.
    Embedded { borrowed: bool },
}

/// Where a value is checked against an expected type, which decides the implicit borrows
/// allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Site {
    /// Any value position other than an argument: no implicit borrow.
    Value,
    /// A call argument whose parameter is a reference, and whether the argument is a place.
    Argument { is_place: bool },
}

/// The outcome of [`TypeChecker::coerce`].
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Coercion {
    /// The value fits after the adjustment.
    Fits(Adjustment),
    /// The value fits only by moving `ty` out of a borrow, which is not `Copy` (`E4017`).
    /// `nullable` is true when the borrow is inside a `?`, and `through_box` when every layer
    /// around `ty` is a `Heap<T>`, whose contents move out only through `unbox()`.
    MovesOutOfBorrow {
        ty: Type,
        nullable: bool,
        through_box: bool,
        /// Whether the value is the contents of a share, which are never moved out (D2 of
        /// `shared-references`).
        through_share: bool,
    },
    /// The value does not fit.
    NoFit,
}

/// A call `target.unbox()` whose receiver, already typed as the node `receiver`, is a box.
pub(super) struct UnboxCall<'a> {
    pub(super) target: &'a Expr,
    pub(super) receiver: ExpressionId,
    /// Whether the receiver is a place, read in place, rather than a consumed temporary.
    pub(super) is_place: bool,
    pub(super) is_safe_nav: bool,
    pub(super) type_arguments: &'a [prism_ast::types::Type],
    pub(super) args: &'a [CallArg],
}

/// How the receiver of an extension call is passed (D8 of `extension-methods`).
/// [`TypeChecker::apply_receiver_adjustment`] turns it into the call's first argument (D5 of
/// `typed-tree`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ReceiverAdjustment {
    /// The number of `&`, `&mut` and `Heap<T>` layers looked through to reach the extension's
    /// receiver type.
    dereferences: usize,
    /// Whether the receiver is the payload of a nullable reached by a `?.` call.
    through_nullable: bool,
    pass: ReceiverPass,
    /// Whether the receiver is a temporary, which lives until the end of the statement, rather
    /// than a place.
    temporary: bool,
}

/// What a call does with the receiver reached by [`ReceiverAdjustment::dereferences`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReceiverPass {
    /// `fun`: a shared borrow, or a reborrow through the looked-through references.
    SharedBorrow,
    /// `mut fun`: a mutable borrow, or a reborrow of a `&mut`.
    MutableBorrow,
    /// `consuming fun`: the receiver is moved in (or copied, when it is `Copy`).
    Move,
    /// `consuming fun` through references or boxes: a `Copy` receiver is copied out.
    CopyOut,
    /// `consuming fun` through boxes only: the outermost box is moved and unboxed once per box
    /// layer (D7 of `heap-boxes`).
    Unbox,
}

/// A layer looked through to reach an extension's receiver type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Layer {
    Reference {
        mutable: bool,
    },
    Heap,
    /// A share, whose contents read like a shared reference's referent (D2 of
    /// `shared-references`).
    Rc,
}

/// The receiver of an extension call, as [`TypeChecker::pass_receiver`] sees it.
pub(super) struct ReceiverSite<'a> {
    pub(super) expr: &'a Expr,
    /// The receiver's type, before any layer is looked through.
    pub(super) ty: &'a Type,
    /// Whether the receiver is a place (or an optional place), rather than a temporary.
    pub(super) is_place: bool,
    /// Whether the place itself may be written (a `var` binding, a mutable field path); a
    /// temporary is writable.
    pub(super) writable: bool,
    /// The layers looked through to reach the extension's receiver type, outermost first.
    pub(super) layers: &'a [Layer],
    /// Whether the extension is called on the payload of a nullable (`u?.greet()`).
    pub(super) through_nullable: bool,
}

impl TypeChecker {
    /// The referent of `id`, a `&T`, `&mut T` or `Heap<T>`.
    pub(super) fn deref(&mut self, id: ExpressionId) -> ExpressionId {
        let referent = match self.builder.type_of(id) {
            Type::Reference { inner, .. } | Type::Heap(inner) | Type::Rc(inner) => {
                inner.as_ref().clone()
            }
            other => other.clone(),
        };
        let span = self.builder.span_of(id);
        self.add(ExpressionKind::Deref { pointer: id }, referent, span)
    }

    /// Dereferences every `&` and `&mut` layer of `id`, as operators read through references.
    pub(super) fn peel_reference_nodes(&mut self, mut id: ExpressionId) -> ExpressionId {
        while matches!(self.builder.type_of(id), Type::Reference { .. }) {
            id = self.deref(id);
        }
        id
    }

    /// Dereferences every `&`, `&mut` and `Heap<T>` layer of `id`, as field access does.
    pub(super) fn peel_indirection_nodes(&mut self, mut id: ExpressionId) -> ExpressionId {
        while matches!(
            self.builder.type_of(id),
            Type::Reference { .. } | Type::Heap(_) | Type::Rc(_)
        ) {
            id = self.deref(id);
        }
        id
    }

    /// Dereferences `&`, `&mut` and `Heap<T>` layers of `id` until its type is `target`.
    pub(super) fn deref_until(&mut self, mut id: ExpressionId, target: &Type) -> ExpressionId {
        while self.builder.type_of(id) != target
            && matches!(
                self.builder.type_of(id),
                Type::Reference { .. } | Type::Heap(_) | Type::Rc(_)
            )
        {
            id = self.deref(id);
        }
        // A receiver found on the embedded field's type is that field (D7 of `library-state`).
        if self.builder.type_of(id) != target
            && self
                .embedded_field(self.builder.type_of(id))
                .is_some_and(|(_, _, field_ty)| &field_ty == target)
        {
            id = self.embedded_place(id);
        }
        id
    }

    /// Wraps the consumed node `id` in a move, or in a copy when its type is `Copy`, when it is a
    /// place (D5); a consumed safe navigation moves or copies its final place inside the chain.
    /// Any other value is fresh, so consuming it needs no node.
    pub(super) fn consume(&mut self, id: ExpressionId) -> ExpressionId {
        match self.builder.kind(id).clone() {
            ExpressionKind::SafeNavigation { chain, origin } => {
                let inner = self.consume(chain);
                if inner != chain {
                    self.builder.expression_mut(id).kind = ExpressionKind::SafeNavigation {
                        chain: inner,
                        origin,
                    };
                }
                id
            }
            ExpressionKind::Error { .. } => id,
            kind if kind.is_place() => {
                let place = self.as_place(id);
                let (ty, span) = (self.ty(place), self.builder.span_of(place));
                // A place that holds a reference to an object, a class value or a string, is
                // shared, and stays as it was (D3 of `classes`, D10 of `strings-as-objects`).
                let kind = if ty.is_shared_value() {
                    ExpressionKind::Share { place }
                } else if self.is_copy(&ty) {
                    ExpressionKind::Copy { place }
                } else {
                    ExpressionKind::Move { place }
                };
                self.add(kind, ty, span)
            }
            _ => id,
        }
    }

    /// Whether values of `ty` are duplicated implicitly by a bitwise copy (the `ownership` spec,
    /// "Built-In Copy Types"). The error type counts as `Copy`, so an earlier error is not
    /// reported again as a move.
    pub fn is_copy(&self, ty: &Type) -> bool {
        self.types.is_copy(ty)
    }

    /// Whether values of `ty` can be duplicated by an explicit `.clone()` (the `ownership` spec,
    /// "Built-In Clone Types"). Every `Copy` type is `Clone`.
    pub fn is_clone(&self, ty: &Type) -> bool {
        self.types.is_clone(ty)
    }

    /// Checks every `: Copy` and `: Clone` declaration of the file structurally: each field or
    /// variant payload must itself be `Copy` (or `Clone`), else `E4016` is reported once per
    /// offending member. Markers are shallow, so this needs no recursion or cycle guard.
    pub(super) fn check_marker_declarations(&mut self, source_file: &SourceFile) {
        for decl in &source_file.declarations {
            let (marker, type_name, type_parameters, members) = match decl {
                Declaration::Struct(s) => (
                    s.marker,
                    &s.name,
                    &s.type_parameters,
                    s.fields
                        .iter()
                        .map(|f| (format!("field '{}'", f.name), &f.ty, f.span))
                        .collect::<Vec<_>>(),
                ),
                Declaration::Enum(e) => (
                    e.marker,
                    &e.name,
                    &e.type_parameters,
                    e.variants
                        .iter()
                        .flat_map(|v| {
                            v.fields.iter().enumerate().map(|(i, ty)| {
                                (
                                    format!("payload {} of variant '{}'", i + 1, v.name),
                                    ty,
                                    ty.span,
                                )
                            })
                        })
                        .collect(),
                ),
                _ => continue,
            };
            let Some(marker) = marker else { continue };
            // A clone hook builds the type's clones, so its fields need not be `Clone` (D6 of
            // `drop-and-clone-hooks`).
            let id = NominalId::new(self.module_path.clone(), type_name.clone());
            if marker == TypeMarker::Clone && self.types.has_clone_hook(&id) {
                continue;
            }
            // Each marker parameter counts as satisfying the marker (D6 of `generics`): it is
            // lowered as a type parameter bounded by it.
            let member_types: Vec<&prism_ast::types::Type> =
                members.iter().map(|(_, ty, _)| *ty).collect();
            let marker_parameters = prism_abi::marker_parameters(type_parameters, &member_types);
            let mut parameters = type_parameters_of(type_parameters);
            for parameter in &mut parameters {
                if marker_parameters.contains(&parameter.index) {
                    parameter.bound = Some(marker);
                }
            }
            let member_types: Vec<Type> = self.with_type_parameters(parameters, |c| {
                member_types.iter().map(|ty| c.lower_type(ty)).collect()
            });
            for ((member, _, span), member_type) in members.into_iter().zip(member_types) {
                let accepted = match marker {
                    TypeMarker::Copy => self.is_copy(&member_type),
                    TypeMarker::Clone => self.is_clone(&member_type),
                };
                if !accepted {
                    let member_is_clone = self.is_clone(&member_type);
                    self.errors.push(TypeError::InvalidMarkerDeclaration {
                        marker,
                        type_name: type_name.clone(),
                        member,
                        member_type,
                        member_is_clone,
                        span,
                    });
                }
            }
        }
    }

    /// Reports `E4022` when the written type argument `arg` of `owner` holds a borrow outside a
    /// function type.
    pub(super) fn check_borrow_free_annotation(
        &mut self,
        arg: &prism_ast::types::Type,
        owner: &str,
    ) {
        let lowered = self.lower_type(arg);
        if lowered.reference_outside_functions().is_some() {
            self.errors.push(TypeError::BorrowInTypeArgument {
                argument: lowered,
                owner: format!("'{}'", owner),
                span: arg.span,
            });
        }
    }

    /// Runs `f` on an expression in a consuming position (`consuming` is true) or a reading one.
    pub(super) fn with_consuming<T>(
        &mut self,
        consuming: bool,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        self.consuming = consuming;
        let result = f(self);
        self.consuming = false;
        result
    }

    /// Fits a borrowed value `value_id` (written `expr`) to its referent, copying it out of its
    /// borrows when the referent is `Copy` and reporting a move out of a borrow (`E4017`)
    /// otherwise (`generics`, "Type Arguments Are Borrow-Free"). Returns `(fitted_id, referent)`.
    pub(super) fn copy_value_out_of_borrow(
        &mut self,
        value_id: ExpressionId,
        expr: &Expr,
    ) -> (ExpressionId, Type) {
        let mut referent = self.ty(value_id);
        while let Type::Reference { inner, .. } = referent {
            referent = *inner;
        }
        let fitted = self.with_origin(Origin::Return, |c| {
            c.fit(expr, value_id, &referent, Site::Value, false)
        });
        (fitted, referent)
    }

    /// Fits the borrowed tail `tail` of the closure body `block_id` to its referent, copying it
    /// out of its borrows when the referent is `Copy` and reporting a move out of a borrow
    /// (`E4017`) otherwise, as a borrowed argument of a by-value type parameter is (`generics`,
    /// "Type Arguments Are Borrow-Free"). The body is not checked again: only its tail's node is
    /// wrapped. The block takes the referent's type either way, so the type parameter it solves
    /// is the referent and an error is reported once.
    pub(super) fn copy_result_out_of_borrow(
        &mut self,
        block_id: ExpressionId,
        tail: &Expr,
    ) -> ExpressionId {
        let ExpressionKind::Block {
            statements,
            tail: Some(tail_id),
            close_brace,
        } = self.builder.kind(block_id).clone()
        else {
            return block_id;
        };
        let (fitted, referent) = self.copy_value_out_of_borrow(tail_id, tail);
        let kind = ExpressionKind::Block {
            statements,
            tail: Some(fitted),
            close_brace,
        };
        let span = self.builder.span_of(block_id);
        self.builder.replace(block_id, kind, referent, span);
        block_id
    }

    /// Reads the borrowed nullable `id`, a `&(T?)` or `&mut (T?)`, as the optional borrow `(&T)?`
    /// or `(&mut T)?`: a chain borrowing the payload of its referent (D7 of `typed-tree`).
    pub(super) fn nullable_view_chain(&mut self, id: ExpressionId) -> ExpressionId {
        let mutable = matches!(
            self.builder.type_of(id),
            Type::Reference { mutable: true, .. }
        );
        let span = self.builder.span_of(id);
        let referent = self.deref(id);
        let payload = self.non_null(referent);
        let borrow = self.borrow(mutable, BorrowOrigin::Conversion, payload);
        self.close_chain(None, borrow, SafeNavigationOrigin::NullableView, span)
    }

    /// A borrow of `id`, held in a temporary when it is not a place (D5 of `typed-tree`).
    pub(super) fn borrow(
        &mut self,
        mutable: bool,
        origin: BorrowOrigin,
        id: ExpressionId,
    ) -> ExpressionId {
        if mutable {
            self.make_accessors_mutable(id);
        }
        let place = self.as_place(id);
        let (ty, span) = (self.ty(place), self.builder.span_of(place));
        // What a binding holds may be replaced through a mutable borrow of it: its facts end
        // (D5 of `smart-casts`).
        if mutable {
            self.place_written(place, span);
        }
        let kind = ExpressionKind::Borrow {
            mutable,
            origin,
            place,
        };
        let ty = Type::Reference {
            mutable,
            inner: Box::new(ty),
        };
        self.add(kind, ty, span)
    }

    pub(super) fn infer_unary_op(&mut self, op: UnaryOp, inner: &Expr, span: Span) -> ExpressionId {
        if let Some(field) = self.implicit_this_field(inner) {
            return self.infer_unary_op(op, &field, span);
        }
        match op {
            UnaryOp::Neg | UnaryOp::Not => self.infer_operator_unary(op, inner, span),
            // The parser produces `*` only at the top of an assignment target, which
            // `check_assignment` handles; reads through references are implicit.
            UnaryOp::Deref => {
                debug_assert!(false, "'*' outside an assignment target: {}", inner);
                self.error_node(Vec::new(), span)
            }
            // A place is borrowed where it lives; anything else is a temporary, which is
            // consumed (D2 of `reference-access`).
            UnaryOp::Borrow => {
                let value = self.with_consuming(!self.is_place(inner), |c| c.infer_expr(inner));
                if self.ty(value) == Type::Error {
                    return self.error_node(vec![value], span);
                }
                let borrow = self.borrow(false, BorrowOrigin::Written, value);
                self.builder.expression_mut(borrow).span = span;
                borrow
            }
            UnaryOp::BorrowMut => {
                // The borrow may write `null`: it is of the declared place, whatever is known
                // of it (D3 of `smart-casts`).
                let (value, writable) = if self.is_place(inner) {
                    self.infer_declared_place(inner)
                } else {
                    (self.with_consuming(true, |c| c.infer_expr(inner)), true)
                };
                let ty = self.ty(value);
                if ty == Type::Error {
                    return self.error_node(vec![value], span);
                }
                if self.reject_guard_mutation(inner, span) {
                    return self.error_node(vec![value], span);
                }
                match (binding_name(inner), &inner.kind) {
                    (Some(name), _) => {
                        let is_val = matches!(
                            self.env.lookup(name).map(|sym| &sym.kind),
                            Some(SymbolKind::Variable {
                                mutability: Mutability::Val,
                                ..
                            })
                        );
                        if is_val {
                            // `&mut r` borrows the binding itself, even when it holds a `&mut T`.
                            let help = matches!(ty, Type::Reference { mutable: true, .. }).then(|| {
                                format!(
                                    "'{}' is already a mutable borrow: pass '{}' itself, which reborrows it",
                                    name, name
                                )
                            });
                            self.errors.push(TypeError::ImmutabilityViolation {
                                message: format!(
                                    "cannot take mutable borrow '&mut' of immutable 'val' binding '{}'",
                                    name
                                ),
                                span,
                                help,
                            });
                        }
                    }
                    (None, ExprKind::MemberAccess { member, .. }) if !writable => {
                        self.errors.push(TypeError::ImmutabilityViolation {
                            message: format!(
                                "cannot take mutable borrow '&mut' of immutable 'val' struct field '{}'",
                                member
                            ),
                            span,
                            help: None,
                        });
                        self.explain_accessor_write(value);
                    }
                    (None, ExprKind::Index { .. })
                        if !writable && self.builder.accessor_places.contains_key(&value) =>
                    {
                        self.errors.push(TypeError::ImmutabilityViolation {
                            message: format!(
                                "cannot take mutable borrow '&mut' of '{}': the element is not a mutable place",
                                inner
                            ),
                            span,
                            help: None,
                        });
                        self.explain_accessor_write(value);
                    }
                    _ => {}
                }
                let borrow = self.borrow(true, BorrowOrigin::Written, value);
                self.builder.expression_mut(borrow).span = span;
                borrow
            }
        }
    }

    /// Reports `name op= value` for a binding of reference type `target_ty`, which would
    /// re-point the binding to a number or a string (D7 of `compound-assignment`): a `val`
    /// reports only `E4003`, a `var` `E4002`, each with help pointing at `*name op= value` for a
    /// `&mut` reference.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn reject_compound_repoint(
        &mut self,
        name: &str,
        is_var: bool,
        is_mutable_reference: bool,
        compound: &str,
        target_ty: &Type,
        value_ty: &Type,
        value: &Expr,
        span: Span,
    ) {
        let help = Some(if is_mutable_reference {
            format!(
                "to write through the reference, use '*{} {} {}'",
                name, compound, value
            )
        } else {
            format!(
                "'{}' is a shared '&' borrow, which cannot be written through",
                name
            )
        });
        self.errors.push(if is_var {
            TypeError::TypeMismatch {
                expected: target_ty.clone(),
                found: value_ty.clone(),
                span: value.span,
                help,
            }
        } else {
            TypeError::ImmutabilityViolation {
                message: format!(
                    "cannot reassign to immutable 'val' binding '{}' of reference type",
                    name
                ),
                span,
                help,
            }
        });
    }

    /// Types the place written by `*reference = ...` (D5 of `reference-access`, D5 of
    /// `heap-boxes`): each `*` peels exactly one layer, a reference or a box, of `reference`,
    /// which is read in place. A reference layer must be `&mut`, reached by a path that may be
    /// written through, and a box layer must be a mutable place (a `var` binding, a `var` field
    /// on a writable path, or a box reached through `&mut`), as field writes through boxes are
    /// (`contents_writable`). Returns the written place (a dereference), its type and whether
    /// the write is allowed; a refusal is reported once, at the first layer that refuses it.
    pub(super) fn write_through(
        &mut self,
        reference: &Expr,
        span: Span,
    ) -> (ExpressionId, Type, bool) {
        let (node, ty, writable, _) = self.write_through_layer(reference, span);
        (node, ty, writable)
    }

    /// One layer of [`Self::write_through`]: the place `*reference` denotes, its type, whether
    /// it may be written, and whether it lies behind a reference.
    fn write_through_layer(
        &mut self,
        reference: &Expr,
        span: Span,
    ) -> (ExpressionId, Type, bool, bool) {
        let (node, ty, writable, behind_reference) = match &reference.kind {
            ExprKind::Unary {
                op: UnaryOp::Deref,
                expr: inner,
            } => self.write_through_layer(inner, span),
            _ if self.is_place(reference) => {
                let (id, writable) = self.infer_place(reference);
                let ty = self.ty(id);
                (id, ty, writable, false)
            }
            _ => {
                let id = self.infer_expr(reference);
                (id, self.ty(id), true, false)
            }
        };
        // Whether a refusal was reported at an inner layer: a write through a layer that may
        // not be written is refused there, not again.
        let refused = matches!(
            &reference.kind,
            ExprKind::Unary {
                op: UnaryOp::Deref,
                ..
            }
        ) && !writable;
        match ty {
            Type::Error => (node, Type::Error, false, behind_reference),
            Type::Reference { mutable, inner } => {
                let through = if behind_reference {
                    writable && mutable
                } else {
                    mutable
                };
                if !through && !refused {
                    // The variable of a loop over a list borrowed shared (D9 of `collections`).
                    let loop_help = binding_name(reference)
                        .and_then(|name| self.env.lookup(name))
                        .and_then(|sym| self.shared_loop_variables.get(&sym.span))
                        .map(|list| {
                            format!(
                                "iterate the list mutably to write its elements: 'for ({} in &mut {})'",
                                reference, list
                            )
                        });
                    self.errors.push(TypeError::ImmutabilityViolation {
                        message: format!(
                            "cannot write through '{}': it is a shared '&' borrow, which cannot be written through",
                            reference
                        ),
                        span,
                        help: Some(loop_help.unwrap_or_else(|| {
                            "take a mutable borrow '&mut' where the reference is created"
                                .to_string()
                        })),
                    });
                }
                let referent = self.deref(node);
                (referent, *inner, through, true)
            }
            Type::Heap(inner) => {
                if !writable && !refused {
                    self.errors.push(TypeError::ImmutabilityViolation {
                        message: format!(
                            "cannot write the contents of the box '{}': it is not in a mutable place",
                            reference
                        ),
                        span,
                        help: Some(box_write_help(reference, behind_reference)),
                    });
                }
                let contents = self.deref(node);
                (contents, *inner, writable, behind_reference)
            }
            // A share's contents are never replaced (D2 of `shared-references`).
            Type::Rc(inner) => {
                if !refused {
                    self.errors.push(TypeError::ImmutabilityViolation {
                        message: format!(
                            "cannot write the contents of the share '{}': an 'Rc' is a shared reference to its value, whose 'var' fields alone can be written",
                            reference
                        ),
                        span,
                        help: Some(
                            "write the 'var' fields of the value, or build a new share with 'Rc(...)'"
                                .to_string(),
                        ),
                    });
                }
                let contents = self.deref(node);
                (contents, *inner, false, true)
            }
            other if refused => (self.wrap_error(node), other, false, behind_reference),
            other => {
                self.errors.push(TypeError::NotAReference {
                    ty: other,
                    span: reference.span,
                });
                (self.wrap_error(node), Type::Error, false, behind_reference)
            }
        }
    }

    /// Checks `name = value` for a binding of reference type `target_ty` (D6 of
    /// `reference-access`). Assigning a reference re-points the binding. Assigning a value of the
    /// referent's type is rejected with help pointing at `*name = value`: a `val` reports only
    /// `E4003`, a `var` `E4002`. Returns the value's node.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn check_repoint(
        &mut self,
        name: &str,
        is_var: bool,
        is_mutable_reference: bool,
        referent: &Type,
        target_ty: &Type,
        value: &Expr,
        span: Span,
    ) -> ExpressionId {
        let deferred_move = is_move_leaf(value);
        let found_id = self.with_consuming(!deferred_move, |c| c.infer_expr(value));
        let found = self.ty(found_id);
        if found == Type::Error
            || matches!(
                self.coerce(&found, target_ty, Site::Value),
                Coercion::Fits(_)
            )
            || !matches!(
                self.coerce(&found, referent, Site::Value),
                Coercion::Fits(_)
            )
        {
            // A re-point, or a value that fits neither: the usual checks apply.
            if !is_var && found != Type::Error {
                self.errors.push(TypeError::ImmutabilityViolation {
                    message: format!("cannot reassign to immutable 'val' binding '{}'", name),
                    span,
                    help: None,
                });
            }
            return self.fit(value, found_id, target_ty, Site::Value, deferred_move);
        }
        let help = Some(if is_mutable_reference {
            format!(
                "to write through the reference instead of re-pointing it, use '*{} = {}'",
                name, value
            )
        } else {
            format!(
                "'{}' is a shared '&' borrow, which cannot be written through; assign a reference to re-point it",
                name
            )
        });
        self.errors.push(if is_var {
            TypeError::TypeMismatch {
                expected: target_ty.clone(),
                found,
                span: value.span,
                help,
            }
        } else {
            TypeError::ImmutabilityViolation {
                message: format!(
                    "cannot reassign to immutable 'val' binding '{}' of reference type",
                    name
                ),
                span,
                help,
            }
        });
        self.wrap_error(found_id)
    }

    /// Checks `Heap(value)` or `Heap<T>(value)`, a call of the built-in box constructor, typed as
    /// `fun <T> Heap(value: T): Heap<T>` (D2 of `heap-boxes`): the contents' type comes from the
    /// written type argument, else from an expected `Heap<T>` (or `Heap<T>?`), else from the
    /// argument, which is checked against it in a consuming position. It takes exactly one
    /// positional argument (`E4004`), and the contents' type may hold no borrow (`E4022`).
    /// `Rc(value)` is checked the same way, as `fun <T> Rc(value: T): Rc<T>` (D1 of
    /// `shared-references`), when `builtin` is [`BuiltinFunction::RcAllocate`].
    pub(super) fn infer_heap_construction(
        &mut self,
        builtin: BuiltinFunction,
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
        expected: Option<&Type>,
        span: Span,
    ) -> ExpressionId {
        let name = builtin.name();
        if args.iter().any(|arg| arg.name.is_some()) {
            self.errors.push(TypeError::CallSignatureMismatch {
                message: format!("'{}' takes no named arguments", name),
                span,
            });
            let children = args
                .iter()
                .map(|arg| self.with_origin(Origin::Value, |c| c.infer_expr(&arg.value)))
                .collect();
            return self.error_node(children, span);
        }
        let parameter = BuiltinFunction::heap_contents_parameter();
        let contents = Box::new(parameter.as_type());
        let ret = match builtin {
            BuiltinFunction::RcAllocate => Type::Rc(contents),
            _ => Type::Heap(contents),
        };
        let signature = GenericSignature {
            owner: format!("'{}'", name),
            type_parameters: vec![parameter.clone()],
            params: vec![parameter.as_type()],
            ret,
            receiver: None,
        };
        // A box assigned to a nullable box takes its contents' type from it too, and a share
        // from a nullable share.
        let expected = match expected {
            Some(Type::Nullable(inner)) if matches!(**inner, Type::Heap(_) | Type::Rc(_)) => {
                Some(&**inner)
            }
            other => other,
        };
        let names = vec!["value".to_string()];
        let checked = self.check_generic_call_arguments(
            &signature,
            type_arguments,
            expected,
            &names,
            &[None],
            None,
            args,
            span,
        );
        match checked {
            Err(CheckedArguments(children)) => self.error_node(children, span),
            Ok((
                NormalizedArguments {
                    arguments,
                    evaluation_order,
                },
                solution,
            )) => {
                let ty = signature.ret.substitute(&solution);
                let call = Call {
                    callee: Callee::Builtin(builtin),
                    arguments,
                    parameters: parameter_list(&names, &signature.params),
                    parameter_kinds: vec![ParameterKind::Plain; signature.params.len()],
                    inline_parameters: prism_typed_tree::InlineParameters::NONE,
                    type_arguments: solution,
                    evaluation_order,
                    has_receiver: false,
                    has_context: false,
                    is_compose: false,
                    operator: None,
                    keeps: Vec::new(),
                };
                self.add(ExpressionKind::Call(call), ty, span)
            }
        }
    }

    /// Types a call of the built-in `unbox()` of a box, `h.unbox()` or `h?.unbox()` on a
    /// `Heap<T>?` (D6 of `heap-boxes`): the receiver is a consuming position, so a whole local,
    /// parameter or temporary is moved and a field or top-level `val` is `E4017`, and a box
    /// behind a reference is `E4017` naming the borrow. The call moves the contents out and frees
    /// the box, and has the contents' type. It takes no arguments (`E4004`).
    pub(super) fn infer_unbox_call(&mut self, call: UnboxCall, span: Span) -> ExpressionId {
        let UnboxCall {
            target,
            receiver,
            is_place,
            is_safe_nav,
            type_arguments,
            args,
        } = call;
        self.reject_type_arguments("'unbox'", type_arguments);
        if !args.is_empty() {
            self.errors.push(TypeError::CallSignatureMismatch {
                message: format!("'unbox()' takes no arguments, found {}", args.len()),
                span,
            });
            return self.give_up_call(receiver, args, span);
        }
        let receiver_ty = self.ty(receiver);
        let (boxed, nullable) = clone_target(&receiver_ty, is_safe_nav);
        let behind_reference = match &receiver_ty {
            Type::Reference { .. } => true,
            Type::Nullable(inner) if nullable => matches!(**inner, Type::Reference { .. }),
            _ => false,
        };
        if behind_reference {
            let clone = self.is_clone(&boxed).then(|| match nullable {
                true => format!("{}?.clone()?.unbox()", target),
                false => format!("{}.clone().unbox()", target),
            });
            self.errors.push(TypeError::CannotMoveOut {
                source: format!("borrow '{}'", target),
                ty: boxed,
                borrow: None,
                clone,
                destructure: None,
                unbox: None,
                remove: None,
                captured: false,
                span: target.span,
            });
            return self.error_node(vec![receiver], span);
        }
        // A temporary was consumed when it was inferred.
        if is_place {
            self.check_move_source(target, &receiver_ty);
        }
        let (joined, base) = if nullable {
            self.open_chain(receiver)
        } else {
            (None, receiver)
        };
        let moved = self.consume(base);
        let call = self.unbox(moved, span);
        if nullable {
            self.close_chain(joined, call, SafeNavigationOrigin::Written, span)
        } else {
            call
        }
    }

    /// A call of the built-in `unbox` on `moved`, a moved box or a temporary one.
    fn unbox(&mut self, moved: ExpressionId, span: Span) -> ExpressionId {
        let boxed = self.ty(moved);
        let contents = match &boxed {
            Type::Heap(contents) => contents.as_ref().clone(),
            other => other.clone(),
        };
        let call = Call {
            callee: Callee::Builtin(BuiltinFunction::Unbox),
            arguments: vec![Argument::Written(moved)],
            parameters: vec![(Some(THIS.to_string()), boxed)],
            parameter_kinds: vec![ParameterKind::Plain],
            inline_parameters: prism_typed_tree::InlineParameters::NONE,
            type_arguments: Vec::new(),
            evaluation_order: vec![0],
            has_receiver: true,
            has_context: false,
            is_compose: false,
            operator: None,
            keeps: Vec::new(),
        };
        self.add(ExpressionKind::Call(call), contents, span)
    }

    /// The first argument of an extension call: the receiver `receiver` passed as `adjustment`
    /// decides (D5 of `typed-tree`). Returns the written chain the call joins, for a safe call
    /// on one, and the argument.
    pub(super) fn apply_receiver_adjustment(
        &mut self,
        receiver: ExpressionId,
        adjustment: ReceiverAdjustment,
        reached: &Type,
    ) -> (Option<ExpressionId>, ExpressionId) {
        let (joined, base) = if adjustment.through_nullable {
            self.open_chain(receiver)
        } else {
            (None, receiver)
        };
        if adjustment.pass == ReceiverPass::Unbox {
            let span = self.builder.span_of(base);
            let mut argument = self.consume(base);
            for _ in 0..adjustment.dereferences {
                argument = self.unbox(argument, span);
            }
            return (joined, argument);
        }
        let place = self.deref_until(base, reached);
        let argument = match adjustment.pass {
            ReceiverPass::SharedBorrow => self.borrow(false, BorrowOrigin::Receiver, place),
            ReceiverPass::MutableBorrow => self.borrow(true, BorrowOrigin::Receiver, place),
            // A whole receiver is moved (or copied); a temporary is the consumed value itself.
            ReceiverPass::Move => self.consume(place),
            ReceiverPass::CopyOut => self.copy(place),
            ReceiverPass::Unbox => unreachable!("unboxed above"),
        };
        (joined, argument)
    }

    /// A copy of the place `id`, or another reference to the object it refers to (D3 of
    /// `classes`).
    fn copy(&mut self, id: ExpressionId) -> ExpressionId {
        let place = self.as_place(id);
        let (ty, span) = (self.ty(place), self.builder.span_of(place));
        let kind = if ty.is_shared_value() {
            ExpressionKind::Share { place }
        } else {
            ExpressionKind::Copy { place }
        };
        self.add(kind, ty, span)
    }

    /// Passes the receiver of a call of `extension` by its mode (D8 and D9 of
    /// `extension-methods`), reporting a `mut fun` receiver that is not a mutable place (`E4003`)
    /// and a `consuming fun` receiver that cannot be moved (`E4017`).
    pub(super) fn pass_receiver(
        &mut self,
        receiver: &ReceiverSite,
        mode: ReceiverMode,
        builtin: bool,
        method: &str,
    ) -> ReceiverAdjustment {
        let expr = receiver.expr;
        let pass = match mode {
            ReceiverMode::Shared => ReceiverPass::SharedBorrow,
            ReceiverMode::Mutable => {
                // A temporary may be mutated unless it is reached through a shared borrow.
                if !self.reject_guard_mutation(expr, expr.span)
                    && !contents_writable(receiver.ty, receiver.writable)
                {
                    let property = self.is_property_read(expr);
                    self.report_immutable_receiver(receiver, method);
                    // D3 of `collections`: there is no separate mutable list type.
                    if builtin && !property {
                        if let Some(TypeError::ImmutabilityViolation { help, .. }) =
                            self.errors.last_mut()
                        {
                            let fix = help
                                .take()
                                .map_or(String::new(), |fix| format!(": {}", fix));
                            *help = Some(format!(
                                "a list is changed through a 'var' or a '&mut'{}",
                                fix
                            ));
                        }
                    }
                }
                ReceiverPass::MutableBorrow
            }
            ReceiverMode::Consuming if receiver.layers.is_empty() => {
                // A temporary was consumed when it was inferred.
                if receiver.is_place {
                    self.check_move_source(expr, receiver.ty);
                }
                ReceiverPass::Move
            }
            ReceiverMode::Consuming => {
                let reached = peel_indirection(match peel_references(receiver.ty) {
                    Type::Nullable(inner) if receiver.through_nullable => inner,
                    other => other,
                })
                .clone();
                let through_boxes_only = receiver.layers.iter().all(|layer| layer == &Layer::Heap);
                let through_reference = receiver
                    .layers
                    .iter()
                    .any(|layer| matches!(layer, Layer::Reference { .. }));
                // A legacy `&F` function reference (until Group 7 removes `&F`) may point at a
                // composition-kept closure holding a slot pointer, so it must not be shared out
                // as a standalone consuming receiver.
                let ref_to_fn = through_reference && reached.is_function_value();
                // An object or a string behind references, boxes or shares is shared out (D4 of
                // `classes`, D10 of `strings-as-objects`).
                if !ref_to_fn && (self.is_copy(&reached) || reached.is_shared_value()) {
                    ReceiverPass::CopyOut
                } else if through_boxes_only {
                    // An owned receiver behind boxes is moved and unboxed, once per box (D7 of
                    // `heap-boxes`).
                    if receiver.is_place {
                        self.check_move_source(expr, receiver.ty);
                    }
                    ReceiverPass::Unbox
                } else if receiver.layers.contains(&Layer::Rc) {
                    // The contents of a share are never moved out (D2 of `shared-references`).
                    let clone = self
                        .is_clone(&reached)
                        .then(|| format!("val value: &{} = &{}; value.clone()", reached, expr));
                    self.errors.push(TypeError::CannotMoveOut {
                        source: format!("the contents of 'Rc' '{}'", expr),
                        ty: reached,
                        borrow: None,
                        clone,
                        destructure: None,
                        unbox: None,
                        remove: None,
                        captured: false,
                        span: expr.span,
                    });
                    ReceiverPass::CopyOut
                } else {
                    let clone = (!ref_to_fn && self.is_clone(&reached)).then(|| {
                        if receiver.through_nullable {
                            format!("{}?.clone()", expr)
                        } else {
                            format!("{}.clone()", expr)
                        }
                    });
                    self.errors.push(TypeError::CannotMoveOut {
                        source: format!("borrow '{}'", expr),
                        ty: reached,
                        borrow: None,
                        clone,
                        destructure: None,
                        unbox: None,
                        remove: None,
                        captured: false,
                        span: expr.span,
                    });
                    ReceiverPass::CopyOut
                }
            }
        };
        ReceiverAdjustment {
            dereferences: receiver.layers.len(),
            through_nullable: receiver.through_nullable,
            pass,
            temporary: !receiver.is_place,
        }
    }

    /// Reports `E4003` for the receiver of a call of `mut fun` `method` that is not a mutable
    /// place.
    fn report_immutable_receiver(&mut self, receiver: &ReceiverSite, method: &str) {
        let expr = receiver.expr;
        let shared_borrow = receiver
            .layers
            .iter()
            .any(|layer| layer == &Layer::Reference { mutable: false });
        let share = receiver.layers.contains(&Layer::Rc);
        let (message, help) = match (&expr.kind, binding_name(expr)) {
            // A property's getter lends what it reads shared (`library-state`): a state's value
            // is replaced, never changed in place.
            (ExprKind::MemberAccess { member, .. }, _) if self.is_property_read(expr) => (
                format!(
                    "cannot call 'mut fun' '{}' on '{}': the getter of '{}' lends it shared",
                    method, expr, member
                ),
                Some(format!(
                    "assign '{}' a new value through its setter, or keep a value that changes in place in a type whose functions change it",
                    member
                )),
            ),
            // A share's contents are reached like a shared reference's referent (D2 of
            // `shared-references`).
            _ if share && !shared_borrow => (
                format!(
                    "cannot call 'mut fun' '{}' on the contents of the share '{}': an 'Rc' is a shared reference to its value, whose 'var' fields alone can be written",
                    method, expr
                ),
                Some(format!(
                    "declare '{}' as a 'fun' that writes the value's 'var' fields",
                    method
                )),
            ),
            (ExprKind::This, _) if shared_borrow => (
                format!(
                    "cannot call 'mut fun' '{}' on 'this': in a 'fun' extension, 'this' is a shared '&' borrow",
                    method
                ),
                Some("declare the enclosing extension 'mut fun' to mutate its receiver".to_string()),
            ),
            (ExprKind::This, _) => (
                format!(
                    "cannot call 'mut fun' '{}' on 'this': in a 'consuming fun', 'this' is an immutable 'val'",
                    method
                ),
                Some("move it into a mutable binding first: 'var value = this'".to_string()),
            ),
            (_, Some(name)) if shared_borrow => (
                format!(
                    "cannot call 'mut fun' '{}' on '{}': it is a shared '&' borrow",
                    method, name
                ),
                Some("take a mutable borrow '&mut' where the reference is created".to_string()),
            ),
            (_, Some(name)) => (
                format!(
                    "cannot call 'mut fun' '{}' on '{}': it is an immutable 'val' binding",
                    method, name
                ),
                Some(format!("declare it with 'var {}' to call a 'mut fun' on it", name)),
            ),
            _ => (
                format!(
                    "cannot call 'mut fun' '{}' on '{}': it is a 'val' field or is reached through a 'val' binding, 'val' field or shared '&' borrow",
                    method, expr
                ),
                None,
            ),
        };
        self.errors.push(TypeError::ImmutabilityViolation {
            message,
            span: expr.span,
            help,
        });
    }

    /// Decides how a value of type `found` fits `expected` at `site`, in the order of D10 of
    /// `reference-access`: as it is, by an implicit borrow or reborrow (arguments only), by the
    /// nullable view, or by copying a `Copy` value out of borrows. Reports nothing.
    pub(super) fn coerce(&self, found: &Type, expected: &Type, site: Site) -> Coercion {
        let is_place = matches!(site, Site::Argument { is_place: true });
        if found.is_assignable_in(expected, &self.types) {
            return Coercion::Fits(
                if is_place && matches!(found, Type::Reference { mutable: true, .. }) {
                    Adjustment::Reborrow
                } else {
                    Adjustment::None
                },
            );
        }
        if let Site::Argument { is_place } = site {
            if let Some(adjustment) = implicit_borrow(found, expected, is_place) {
                return Coercion::Fits(adjustment);
            }
        }
        if let Some(adjustment) = box_contents(found, expected, site) {
            return Coercion::Fits(adjustment);
        }
        if let Some(adjustment) = self.embedded_coercion(found, expected, site) {
            return Coercion::Fits(adjustment);
        }
        if nullable_view(found).is_some_and(|view| view.is_assignable_in(expected, &self.types)) {
            return Coercion::Fits(Adjustment::NullableView);
        }
        self.copy_out(found, expected)
    }

    /// Copies a `Copy` value out of the references and boxes around `found` until it fits
    /// `expected`, directly or, for references, inside a `?` (`(&T)?` as a `T?`).
    fn copy_out(&self, found: &Type, expected: &Type) -> Coercion {
        let (found, expected, through_nullable) = match (found, expected) {
            (Type::Nullable(found), Type::Nullable(expected))
                if matches!(**found, Type::Reference { .. }) =>
            {
                (found.as_ref(), expected.as_ref(), true)
            }
            _ => (found, expected, false),
        };
        let mut referent = found;
        let mut layers = 0;
        let mut through_box = true;
        let mut through_share = false;
        let mut through_reference = false;
        loop {
            referent = match referent {
                Type::Reference { inner, .. } => {
                    through_box = false;
                    through_reference = true;
                    inner
                }
                Type::Heap(inner) if !through_nullable => inner,
                // A `Copy` value is copied out of a share as out of a reference (D2 of
                // `shared-references`).
                Type::Rc(inner) if !through_nullable => {
                    through_box = false;
                    through_share = true;
                    inner
                }
                _ => return Coercion::NoFit,
            };
            layers += 1;
            if !referent.is_assignable_in(expected, &self.types) {
                continue;
            }
            // A legacy `&F` function reference (until Group 7 removes `&F`) may point at a
            // composition-kept closure holding a slot pointer, so it must not be implicitly
            // shared out into an independent function value.
            let ref_to_fn = through_reference && referent.is_function_value();
            // A class value or a string is shared out of where it is borrowed (D4 of
            // `classes`, D10 of `strings-as-objects`).
            return if !ref_to_fn && (self.is_copy(referent) || referent.is_shared_value()) {
                Coercion::Fits(Adjustment::CopyOut {
                    layers,
                    through_nullable,
                })
            } else {
                Coercion::MovesOutOfBorrow {
                    ty: referent.clone(),
                    nullable: through_nullable,
                    through_box,
                    through_share,
                }
            };
        }
    }

    /// Builds the nodes of `adjustment`, which makes the node `found_id` fit `expected` (the
    /// table of D5 of `typed-tree`): copies and borrows of dereferences, temporaries and
    /// payloads, in a chain for the nullable conversions.
    pub(super) fn apply_adjustment(
        &mut self,
        found_id: ExpressionId,
        adjustment: Adjustment,
        expected: &Type,
    ) -> ExpressionId {
        let span = self.builder.span_of(found_id);
        let adjusted = match adjustment {
            Adjustment::None => found_id,
            Adjustment::CopyOut {
                layers,
                through_nullable,
            } => {
                let mut place = if through_nullable {
                    self.non_null(found_id)
                } else {
                    found_id
                };
                for _ in 0..layers {
                    // A box that is not a place is held in a temporary, which drops it at the
                    // end of the statement.
                    if matches!(self.ty(place), Type::Heap(_)) {
                        place = self.as_place(place);
                    }
                    place = self.deref(place);
                }
                let copy = self.copy(place);
                if through_nullable {
                    self.close_chain(None, copy, SafeNavigationOrigin::CopyOut, span)
                } else {
                    copy
                }
            }
            Adjustment::Borrow => self.borrow(false, BorrowOrigin::Argument, found_id),
            Adjustment::BorrowTemporary => match self.ty(found_id) {
                // A temporary is converted to the referent first, then borrowed: the borrow
                // must point at a value of the referent's representation.
                found
                    if !(is_null_type(&found) && matches!(expected, Type::Nullable(_)))
                        && found != temporary_referent(&found, expected) =>
                {
                    let referent = temporary_referent(&found, expected);
                    let converted = self.coerce_to(found_id, &referent);
                    return self.apply_adjustment(converted, Adjustment::BorrowTemporary, expected);
                }
                // A temporary lent as an optional borrow `(&T)?` lends its contents; `null`
                // lends nothing, so it is an empty optional borrow.
                Type::Nullable(inner)
                    if *inner == Type::Nothing && matches!(expected, Type::Nullable(_)) =>
                {
                    found_id
                }
                Type::Nullable(_) if matches!(expected, Type::Nullable(_)) => {
                    let temporary = self.as_place(found_id);
                    let payload = self.non_null(temporary);
                    let borrow = self.borrow(false, BorrowOrigin::Argument, payload);
                    self.close_chain(None, borrow, SafeNavigationOrigin::BorrowContents, span)
                }
                _ => self.borrow(false, BorrowOrigin::Argument, found_id),
            },
            Adjustment::BorrowContents => {
                let payload = self.non_null(found_id);
                let borrow = self.borrow(false, BorrowOrigin::Argument, payload);
                self.close_chain(None, borrow, SafeNavigationOrigin::BorrowContents, span)
            }
            Adjustment::Reborrow => {
                let mutable = matches!(
                    match expected {
                        Type::Nullable(inner) => inner.as_ref(),
                        other => other,
                    },
                    Type::Reference { mutable: true, .. }
                );
                let referent = self.deref(found_id);
                self.borrow(mutable, BorrowOrigin::Argument, referent)
            }
            Adjustment::NullableView => self.nullable_view_chain(found_id),
            Adjustment::BoxContents {
                steps,
                through_nullable,
                mutable,
                origin,
            } => {
                // An owned box is lent where it lives, or from a temporary that drops it at the
                // end of the statement; a borrowed one is reborrowed at its contents.
                let owned = !matches!(self.ty(found_id), Type::Reference { .. });
                let mut place = if owned {
                    self.as_place(found_id)
                } else {
                    found_id
                };
                for _ in 0..steps {
                    place = match self.ty(place) {
                        Type::Nullable(inner) => {
                            let inner = inner.as_ref().clone();
                            let kind = ExpressionKind::NonNullPayload { nullable: place };
                            self.add(kind, inner, span)
                        }
                        _ => self.deref(place),
                    };
                }
                let borrow = self.borrow(mutable, origin, place);
                if through_nullable {
                    let origin = if owned {
                        SafeNavigationOrigin::BorrowContents
                    } else {
                        SafeNavigationOrigin::NullableView
                    };
                    self.close_chain(None, borrow, origin, span)
                } else {
                    borrow
                }
            }
            Adjustment::Embedded { borrowed } => self.borrow_embedded(found_id, borrowed),
        };
        self.coerce_to(adjusted, expected)
    }

    /// Rejects moving `expr`, of type `ty`, out of where it lives (the `ownership` spec, "Moves
    /// Take Whole Values Only"). Only leaves are checked: a non-`Copy` value may be consumed from
    /// a whole local or parameter, or as a temporary, but not from a field, a safe navigation, an
    /// index, a top-level `val`, a binding a default value borrows or a binding the innermost
    /// closure captures. Pass-through forms (`if`, `when`, blocks, `?:`) mark their
    /// children as consumed instead.
    pub(super) fn check_move_source(&mut self, expr: &Expr, ty: &Type) {
        // No place of class or string type is ever moved: a consuming use takes a share (D3 of
        // `classes`, D10 of `strings-as-objects`).
        if self.is_copy(ty) || ty.is_shared_value() {
            return;
        }
        if let Some(field) = self.implicit_this_field(expr) {
            return self.check_move_source(&field, ty);
        }
        // A binding of the guard being checked may not move: the guard may be false (D9 of
        // `payload-patterns`).
        if let Some(name) = binding_name(expr) {
            if self.guard_binding(name).is_some() {
                self.errors.push(TypeError::MoveInGuard {
                    name: name.to_string(),
                    span: expr.span,
                });
                return;
            }
        }
        let Some((source, borrowed)) = self.move_source(expr) else {
            return;
        };
        let clone = self.is_clone(ty).then(|| match ty {
            Type::Nullable(_) => format!("{}?.clone()", expr),
            _ => format!("{}.clone()", expr),
        });
        // A safe navigation is not a place, so borrowing it would move the field too; a default
        // value's input is already borrowed.
        let is_borrowed = borrowed
            || matches!(
                expr.kind,
                ExprKind::MemberAccess {
                    is_safe_nav: true,
                    ..
                }
            );
        // A field of a whole owned struct local can be taken out by destructuring it (D7 of
        // `payload-patterns`).
        let destructure = match &expr.kind {
            ExprKind::MemberAccess {
                target,
                member,
                is_safe_nav: false,
            } => self
                .destructurable_local(target)
                .map(|local| format!("val ({}) = {}", member, local)),
            _ => None,
        };
        let captured = match &expr.kind {
            ExprKind::Ident(name) => !self.is_default_input(name) && self.is_capture(name),
            ExprKind::This => !self.is_default_input(THIS) && self.is_capture(THIS),
            _ => false,
        };
        // An element of a list is taken out by `removeAt` (D7 of `collections`); one a `get`
        // operator reaches is not a list's.
        let remove = match &expr.kind {
            ExprKind::Index { target, indices }
                if indices.len() == 1
                    && !self.builder.accessor_index_spans.contains(&expr.span) =>
            {
                Some(format!("{}.removeAt({})", target, indices[0]))
            }
            _ => None,
        };
        self.errors.push(TypeError::CannotMoveOut {
            source,
            ty: ty.clone(),
            borrow: (!is_borrowed).then(|| format!("&{}", expr)),
            clone,
            destructure,
            unbox: None,
            remove,
            captured,
            span: expr.span,
        });
    }

    /// The name of the whole owned local of struct type that `expr` names, when a destructuring
    /// declaration could take it apart: a local or by-value parameter that no closure or default
    /// value borrows, or `this` of a `consuming fun`.
    fn destructurable_local(&self, expr: &Expr) -> Option<String> {
        let name = match &expr.kind {
            ExprKind::Ident(name) => name.as_str(),
            ExprKind::This => THIS,
            _ => return None,
        };
        let sym = self.env.lookup(name)?;
        // A struct with a drop hook is never taken apart (D5 of `drop-and-clone-hooks`), so it
        // gets no such help.
        let is_struct_local = matches!(
            &sym.kind,
            SymbolKind::Variable {
                ty: Type::Struct { id, .. },
                local: Some(_),
                ..
            } if !self.types.has_drop_hook(id)
        );
        let borrowed = self.is_default_input(name) || self.is_capture(name);
        (is_struct_local && !borrowed).then(|| name.to_string())
    }

    /// What a move or a take-apart of `expr` would take a value out of, when that is not a whole
    /// owned value: its description, and whether it is already a borrow (so that borrowing it
    /// is no fix). `None` for a whole local or parameter, a temporary, or a pass-through form,
    /// whose children are checked instead.
    pub(super) fn move_source(&self, expr: &Expr) -> Option<(String, bool)> {
        let source = match &expr.kind {
            ExprKind::Ident(name) if self.is_default_input(name) => (
                format!(
                    "{} '{}', which a default value borrows",
                    if self.in_field_defaults {
                        "field"
                    } else {
                        "parameter"
                    },
                    name
                ),
                true,
            ),
            ExprKind::This if self.is_default_input(THIS) => {
                ("'this', which a default value borrows".to_string(), true)
            }
            ExprKind::Ident(name) if self.is_capture(name) => {
                (format!("captured variable '{}'", name), true)
            }
            ExprKind::This if self.is_capture(THIS) => ("captured 'this'".to_string(), true),
            ExprKind::Ident(name) if self.is_top_level_value(name) => {
                (format!("top-level value '{}'", name), false)
            }
            // `Color.Red` names a variant: a fresh value, not a field. A property read is a call,
            // whose result is a temporary (D6 of `core-library-in-prism`).
            ExprKind::MemberAccess { target, .. }
                if self.type_name_symbol(target).is_some()
                    || self.builder.property_read_spans.contains(&expr.span) =>
            {
                return None
            }
            ExprKind::MemberAccess { target, member, .. } => {
                (format!("field '{}' of '{}'", member, target), false)
            }
            ExprKind::Index { target, .. } => (format!("an element of '{}'", target), false),
            _ => return None,
        };
        Some(source)
    }

    /// Whether `name` resolves to a binding that the default value being checked borrows (`this`
    /// or an earlier parameter of its function), outside any closure of the default.
    fn is_default_input(&self, name: &str) -> bool {
        let Some((inputs, depth)) = &self.default_inputs else {
            return false;
        };
        if self.builder.closure_depth() != *depth {
            return false;
        }
        self.env
            .lookup(name)
            .and_then(Self::local_of)
            .is_some_and(|local| inputs.contains(&local))
    }

    /// Whether `name` resolves to a binding that the innermost open closure captures, and so
    /// borrows (D11 of `borrowck-exclusivity`).
    fn is_capture(&self, name: &str) -> bool {
        self.env
            .lookup(name)
            .and_then(Self::local_of)
            .is_some_and(|local| self.builder.is_capture(local))
    }

    /// Whether `name` currently resolves to a top-level `val`, declared in this file or imported,
    /// rather than to a local, a parameter, a function or a payload-free enum variant.
    fn is_top_level_value(&self, name: &str) -> bool {
        let is_variable = matches!(
            self.env.lookup(name).map(|sym| &sym.kind),
            Some(SymbolKind::Variable { .. })
        );
        is_variable && !self.env.resolves_to_local(name) && !self.variant_owners.contains_key(name)
    }

    /// Types a call to the built-in `clone()` member, `receiver.clone()` or `receiver?.clone()`
    /// (the `ownership` spec, "Explicit Clone"). The receiver is read in place, through any
    /// `&`/`&mut`, and the result is an owned value of the borrowed type. The call is a call of
    /// the built-in clone function with a shared receiver borrow (D8 of `typed-tree`).
    pub(super) fn infer_clone_call(
        &mut self,
        receiver: ExpressionId,
        is_safe_nav: bool,
        args: &[CallArg],
        span: Span,
    ) -> ExpressionId {
        let receiver_ty = self.ty(receiver);
        let mut children = vec![receiver];
        for arg in args {
            children.push(self.infer_expr(&arg.value));
        }
        if !args.is_empty() {
            self.errors.push(TypeError::CallSignatureMismatch {
                message: format!("'clone()' takes no arguments, found {}", args.len()),
                span,
            });
        }
        let (cloned, nullable) = clone_target(&receiver_ty, is_safe_nav);
        if cloned == Type::Error {
            return self.error_node(children, span);
        }
        if !self.is_clone(&cloned) {
            self.errors
                .push(TypeError::NotCloneable { ty: cloned, span });
            return self.error_node(children, span);
        }
        if !args.is_empty() {
            return self.error_node(children, span);
        }
        let (joined, base) = if nullable {
            self.open_chain(receiver)
        } else {
            (None, receiver)
        };
        let place = self.peel_reference_nodes(base);
        // `.clone()` of a class value or a function value is the share a consuming use takes
        // (D4 of `classes`, D3 of `shared-function-values`).
        if cloned.is_object_type() || cloned.is_function_value() {
            let shared = self.consume(place);
            return if nullable {
                self.close_chain(joined, shared, SafeNavigationOrigin::Written, span)
            } else {
                shared
            };
        }
        let borrow = self.borrow(false, BorrowOrigin::Receiver, place);
        let borrow_ty = self.ty(borrow);
        let call = Call {
            callee: Callee::Builtin(BuiltinFunction::Clone),
            arguments: vec![Argument::Written(borrow)],
            parameters: vec![(Some(THIS.to_string()), borrow_ty)],
            parameter_kinds: vec![ParameterKind::Plain],
            inline_parameters: prism_typed_tree::InlineParameters::NONE,
            type_arguments: Vec::new(),
            evaluation_order: vec![0],
            has_receiver: true,
            has_context: false,
            is_compose: false,
            operator: None,
            keeps: Vec::new(),
        };
        let call = self.add(ExpressionKind::Call(call), cloned, span);
        if nullable {
            self.close_chain(joined, call, SafeNavigationOrigin::Written, span)
        } else {
            call
        }
    }
}

/// The implicit borrow that passes an argument of type `found` to a reference parameter of type
/// `expected` (D1, D2 and D8 of `reference-access`): a place is borrowed where it lives and must
/// have exactly the referent's type, while any other argument is a temporary of a type
/// assignable to it. `&mut` is never borrowed implicitly.
fn implicit_borrow(found: &Type, expected: &Type, is_place: bool) -> Option<Adjustment> {
    if matches!(found, Type::Reference { .. }) {
        return None;
    }
    let shared = |ty: &Type| Type::Reference {
        mutable: false,
        inner: Box::new(ty.clone()),
    };
    match expected {
        Type::Reference {
            mutable: false,
            inner,
        } => {
            let fits = if is_place {
                shared(found).is_assignable_to(expected)
            } else {
                found.is_assignable_to(inner)
            };
            fits.then_some(if is_place {
                Adjustment::Borrow
            } else {
                Adjustment::BorrowTemporary
            })
        }
        // `(&T)?`: a `T?` place lends its contents; a temporary is converted, then borrowed.
        Type::Nullable(inner) => match inner.as_ref() {
            Type::Reference {
                mutable: false,
                inner: referent,
            } => {
                if is_place {
                    match found {
                        Type::Nullable(contents) => shared(contents)
                            .is_assignable_to(inner)
                            .then_some(Adjustment::BorrowContents),
                        other => shared(other)
                            .is_assignable_to(inner)
                            .then_some(Adjustment::Borrow),
                    }
                } else {
                    found
                        .is_assignable_to(&referent.clone().nullable())
                        .then_some(Adjustment::BorrowTemporary)
                }
            }
            _ => None,
        },
        _ => None,
    }
}

/// How a box's contents are borrowed to fit `expected`, a reference or optional reference, when
/// `found` holds a `Heap<T>` (D4 of `heap-boxes`): the steps through the references, boxes and at
/// most one nullable of `found` that reach a place of the referent's exact type, with at least
/// one box among them. An owned box (or nullable box) lends its contents only to a shared
/// reference parameter; a borrowed one converts anywhere, mutably only through `&mut` layers.
fn box_contents(found: &Type, expected: &Type, site: Site) -> Option<Adjustment> {
    let (target, nullable) = match expected {
        Type::Reference { .. } => (expected, false),
        Type::Nullable(inner) if matches!(**inner, Type::Reference { .. }) => {
            (inner.as_ref(), true)
        }
        _ => return None,
    };
    let Type::Reference { mutable, .. } = target else {
        return None;
    };
    let argument = matches!(site, Site::Argument { .. });
    let owned = !matches!(found, Type::Reference { .. });
    if owned && (*mutable || !argument) {
        return None;
    }
    let (mut ty, mut steps) = (found, 0);
    let (mut saw_box, mut entered_nullable, mut writable) = (false, false, true);
    loop {
        if saw_box && entered_nullable == nullable && (!*mutable || writable) {
            let reference = Type::Reference {
                mutable: *mutable,
                inner: Box::new(ty.clone()),
            };
            if reference.is_assignable_to(target) {
                return Some(Adjustment::BoxContents {
                    steps,
                    through_nullable: nullable,
                    mutable: *mutable,
                    origin: if argument {
                        BorrowOrigin::Argument
                    } else {
                        BorrowOrigin::Conversion
                    },
                });
            }
        }
        ty = match ty {
            Type::Reference { mutable, inner } => {
                writable &= *mutable;
                inner
            }
            Type::Heap(inner) => {
                saw_box = true;
                inner
            }
            // A share lends its contents as a box does, shared only (D2 of
            // `shared-references`).
            Type::Rc(inner) => {
                saw_box = true;
                writable = false;
                inner
            }
            Type::Nullable(inner) if nullable && !entered_nullable => {
                entered_nullable = true;
                inner
            }
            _ => return None,
        };
        steps += 1;
    }
}

/// The help of writing the contents of the box `reference` from a place that may not be
/// written (D5 of `heap-boxes`).
fn box_write_help(reference: &Expr, behind_reference: bool) -> String {
    match &reference.kind {
        _ if behind_reference => {
            "reach the box through a mutable borrow '&mut', 'var' bindings and 'var' fields"
                .to_string()
        }
        ExprKind::Ident(name) => format!(
            "declare '{}' with 'var', or move it into a 'var' binding, as in 'var m = {}'",
            name, name
        ),
        ExprKind::MemberAccess { member, .. } => format!(
            "declare the field '{}' with 'var', and reach it through 'var' bindings or '&mut' borrows",
            member
        ),
        _ => "write the contents through a 'var' binding holding the box".to_string(),
    }
}

/// The help of a box given for a box of other contents (D8 of `heap-boxes`): boxes are
/// invariant, so the contents must be converted when the box is built.
pub(super) fn invariant_box_help(found: &Type, expected: &Type) -> Option<String> {
    let expected = match expected {
        Type::Nullable(inner) => inner.as_ref(),
        other => other,
    };
    match (found, expected) {
        (Type::Heap(_), Type::Heap(contents)) => Some(format!(
            "'Heap' is invariant: build the box as a '{}' of the expected contents, as in 'Heap<{}>(...)'",
            expected, contents
        )),
        (Type::Rc(_), Type::Rc(contents)) => Some(format!(
            "'Rc' is invariant: build the share as a '{}' of the expected contents, as in 'Rc<{}>(...)'",
            expected, contents
        )),
        _ => None,
    }
}

/// `ty` without its `Heap<T>` layers.
fn peel_boxes(mut ty: &Type) -> &Type {
    while let Type::Heap(inner) = ty {
        ty = inner;
    }
    ty
}

/// The borrow to suggest when `expr`, of type `found`, does not fit the reference `expected`
/// but its referent would: a written `&` outside arguments (D1 of `reference-access`), and a
/// written `&mut` everywhere, since a mutable borrow is never implicit.
pub(super) fn borrow_help(
    expr: &Expr,
    found: &Type,
    expected: &Type,
    site: Site,
) -> Option<String> {
    let Type::Reference { mutable, inner } = expected else {
        return None;
    };
    // A box is borrowed at its contents too (D4 of `heap-boxes`).
    if matches!(found, Type::Reference { .. }) || !peel_boxes(found).is_assignable_to(inner) {
        return None;
    }
    match (mutable, site) {
        (true, _) => Some(format!("pass a mutable borrow: '&mut {}'", expr)),
        (false, Site::Value) => Some(format!("borrow it: '&{}'", expr)),
        (false, Site::Argument { .. }) => None,
    }
}

/// Whether a parameter of type `ty` takes a reference: `&T`, `&mut T`, `(&T)?` or `(&mut T)?`.
pub(super) fn is_reference_parameter(ty: &Type) -> bool {
    match ty {
        Type::Nullable(inner) => matches!(**inner, Type::Reference { .. }),
        other => matches!(other, Type::Reference { .. }),
    }
}

/// The type a reference parameter refers to: `T` for `&T` or `&mut T`, and `T?` for `(&T)?`.
/// The type an argument temporary of type `found` is converted to before it is lent to a
/// parameter of type `expected` (`&T` or `(&T)?`): `T`, or `T?` for a nullable temporary lent
/// as an optional borrow, which lends its payload.
pub(super) fn temporary_referent(found: &Type, expected: &Type) -> Type {
    match (found, expected) {
        (Type::Nullable(_), _) | (_, Type::Reference { .. }) => {
            referent_of_reference_parameter(expected)
        }
        (_, Type::Nullable(inner)) => referent_of_reference_parameter(inner),
        _ => found.clone(),
    }
}

/// Whether `ty` is the type of `null`, `Nothing?`.
fn is_null_type(ty: &Type) -> bool {
    matches!(ty, Type::Nullable(inner) if **inner == Type::Nothing)
}

pub(super) fn referent_of_reference_parameter(ty: &Type) -> Type {
    match ty {
        Type::Nullable(inner) => referent_of_reference_parameter(inner).nullable(),
        Type::Reference { inner, .. } => inner.as_ref().clone(),
        other => other.clone(),
    }
}

/// The optional borrow `(&T)?` (or `(&mut T)?`) that a borrowed nullable `&(T?)` (or
/// `&mut (T?)`) can be read as, or `None` for any other type.
pub(super) fn nullable_view(ty: &Type) -> Option<Type> {
    match ty {
        Type::Reference { mutable, inner } => match inner.as_ref() {
            Type::Nullable(contents) => Some(
                Type::Reference {
                    mutable: *mutable,
                    inner: contents.clone(),
                }
                .nullable(),
            ),
            _ => None,
        },
        _ => None,
    }
}

/// The type the built-in `clone()` copies when called on a receiver of type `receiver_ty`, and
/// whether the call is a safe call on a nullable: the receiver behind its references, or for
/// `?.` on a nullable, its payload behind references.
/// Whether `ty` is a reference (`&T` or `&mut T`), possibly behind nullables, whose referent is a
/// function type (or nullable/nested reference to one): `&F`, `&mut F`, `(&F)?`, `&&F`, `&F?`.
pub(super) fn is_reference_to_function(ty: &Type) -> bool {
    fn refers_to_fn(ty: &Type) -> bool {
        match ty {
            Type::Fn { .. } => true,
            Type::Reference { inner, .. } | Type::Nullable(inner) => refers_to_fn(inner),
            _ => false,
        }
    }
    match ty {
        Type::Reference { inner, .. } => refers_to_fn(inner),
        Type::Nullable(inner) => is_reference_to_function(inner),
        _ => false,
    }
}

/// Whether a declared generic parameter type `ty` borrows a type parameter (`&T`, `&mut T`,
/// `(&T)?`, `&&T`, `&T?`), so forwarding an existing `&F` reference would let the generic callee
/// clone or share an owned `F` out of the reference.
pub(super) fn declared_ref_to_type_parameter(ty: &Type) -> bool {
    fn mentions_param(ty: &Type) -> bool {
        match ty {
            Type::Parameter(_) => true,
            Type::Reference { inner, .. } | Type::Nullable(inner) => mentions_param(inner),
            _ => false,
        }
    }
    match ty {
        Type::Reference { inner, .. } => mentions_param(inner),
        Type::Nullable(inner) => declared_ref_to_type_parameter(inner),
        _ => false,
    }
}

impl TypeChecker {
    /// Whether `node` forwards an existing function reference (`&F`, `&mut F`, `(&F)?`, ...)
    /// rather than freshly borrowing an owned function value.
    pub(super) fn forwards_function_reference(&self, mut node: ExpressionId) -> bool {
        loop {
            match self.builder.kind(node) {
                ExpressionKind::Coerce { value, .. }
                | ExpressionKind::Temporary { value }
                | ExpressionKind::Copy { place: value }
                | ExpressionKind::Move { place: value }
                | ExpressionKind::Share { place: value }
                | ExpressionKind::SmartCast { place: value }
                | ExpressionKind::SafeNavigation { chain: value, .. } => node = *value,
                ExpressionKind::Borrow { place, .. } => match self.builder.kind(*place) {
                    ExpressionKind::Deref { pointer } => node = *pointer,
                    _ => return is_reference_to_function(&self.ty(*place)),
                },
                _ => return is_reference_to_function(&self.ty(node)),
            }
        }
    }

    /// Rejects promoting/forwarding an existing legacy `&F` function reference into a position
    /// (`.clone()`, generic `&T`) that could copy or share an owned `F` out of it, until Group 7
    /// removes `&F` and `CaptureMode::Pointer`.
    pub(super) fn reject_function_reference_escape(
        &mut self,
        source: String,
        ty: Type,
        span: Span,
    ) {
        self.errors.push(TypeError::CannotMoveOut {
            source,
            ty,
            borrow: None,
            clone: None,
            destructure: None,
            unbox: None,
            remove: None,
            captured: false,
            span,
        });
    }
}

pub(super) fn clone_target(receiver_ty: &Type, is_safe_nav: bool) -> (Type, bool) {
    match peel_references(receiver_ty) {
        Type::Nullable(inner) if is_safe_nav => (peel_references(inner).clone(), true),
        other => (other.clone(), false),
    }
}

/// The name of the built-in `unbox()` of `Heap<T>` (D6 of `heap-boxes`).
pub(super) const UNBOX: &str = "unbox";

/// Whether `expr` is a leaf whose move [`TypeChecker::check_move_source`] checks: a name, a field
/// access (safe or not) or an index.
pub(super) fn is_move_leaf(expr: &Expr) -> bool {
    matches!(
        expr.kind,
        ExprKind::Ident(_) | ExprKind::MemberAccess { .. } | ExprKind::Index { .. }
    )
}

/// Whether the value behind a place of type `ty` may be mutated, given whether the place itself
/// is writable. The first reference layer decides (`&mut` grants, `&` denies), and every further
/// reference layer must also be `&mut`. `Heap<T>` owns its contents, so it is transparent.
pub(super) fn contents_writable(mut ty: &Type, place_writable: bool) -> bool {
    let mut writable = place_writable;
    let mut behind_reference = false;
    loop {
        match ty {
            Type::Reference { mutable, inner } => {
                writable = if behind_reference {
                    writable && *mutable
                } else {
                    *mutable
                };
                behind_reference = true;
                ty = inner;
            }
            Type::Heap(inner) => ty = inner,
            // A share's contents are reached like a shared reference's referent (D2 of
            // `shared-references`).
            Type::Rc(inner) => {
                writable = false;
                behind_reference = true;
                ty = inner;
            }
            Type::Nullable(inner) => ty = inner,
            _ => return writable,
        }
    }
}
