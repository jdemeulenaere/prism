//! Coercions: making a value fit the type its position expects.
//!
//! [`TypeChecker::fit`] is where a value that was inferred meets its expected type: it reports
//! a mismatch, or wraps the value in the nodes that make it fit. Assignability itself is
//! [`crate::types::TypeRelations`]; this module records it in the tree
//! ([`TypeChecker::coerce_to`]), keeps function values in their representation, and builds
//! the chains of safe navigation that nullable values are read through.

use super::ownership::{
    borrow_help, invariant_box_help, temporary_referent, Adjustment, Coercion, Site,
};
use super::TypeChecker;
use crate::error::TypeError;
use crate::types::{Type, TypeRelations};
use prism_ast::expr::Expr;
use prism_ast::Span;
use prism_typed_tree::{CoercionKind, ExpressionId, ExpressionKind, SafeNavigationOrigin};

/// The conversion of a class or interface value of type `found` to `expected` up its
/// hierarchy, both or neither nullable, which the caller found assignable.
fn object_conversion(found: &Type, expected: &Type) -> Option<CoercionKind> {
    // A type parameter whose bound is nullable (`T : Comparable<T>?`) may stand for a nullable
    // value, so converting it to a nullable interface boxes directly (as for `Any?`), never
    // through a non-null interface.
    if let (Type::Parameter(parameter), Type::Nullable(inner)) = (found, expected) {
        if parameter
            .upper_bound
            .as_deref()
            .is_some_and(|bound| matches!(bound, Type::Nullable(_)))
            && matches!(inner.as_ref(), Type::Interface { .. })
        {
            return Some(
                if parameter.owner == prism_typed_tree::ParameterOwner::Class {
                    CoercionKind::Upcast
                } else {
                    CoercionKind::Box
                },
            );
        }
    }
    let (found, expected) = match (found, expected) {
        (Type::Nullable(found), Type::Nullable(expected)) => (found.as_ref(), expected.as_ref()),
        (Type::Nullable(_), _) | (_, Type::Nullable(_)) => return None,
        pair => pair,
    };
    match (found, expected) {
        (Type::Class { .. }, Type::Class { .. }) => Some(CoercionKind::Upcast),
        (Type::Class { .. }, Type::Interface { .. }) => Some(CoercionKind::Box),
        (Type::Interface { .. }, Type::Interface { .. } | Type::Any) => Some(CoercionKind::Upcast),
        // A generic class's type parameter is already a word (`Upcast`); a generic function's
        // type parameter may instantiate to a scalar or class and must box into the interface
        // word (`Box`, which is a no-op when instantiated to an interface or `Any`).
        (Type::Parameter(parameter), Type::Interface { .. }) => Some(
            if parameter.owner == prism_typed_tree::ParameterOwner::Class {
                CoercionKind::Upcast
            } else {
                CoercionKind::Box
            },
        ),
        (found, Type::Interface { id, .. })
            if found.is_comparable_builtin() && id.is_comparable() =>
        {
            Some(CoercionKind::Box)
        }
        _ => None,
    }
}

/// Whether `ty` is a value of a word type parameter bounded by a class (`T : Animal`), or the
/// nullable of one.
fn is_class_bounded_word(ty: &Type) -> bool {
    match ty {
        Type::Parameter(parameter) => {
            parameter.is_word
                && matches!(
                    parameter.upper_bound.as_deref(),
                    Some(Type::Class { .. }) | Some(Type::Nullable(_))
                )
                && is_class_or_nullable_class(parameter.upper_bound.as_deref().unwrap())
        }
        Type::Nullable(inner) => is_class_bounded_word(inner),
        _ => false,
    }
}

/// Whether `ty` is a class type or the nullable of one.
fn is_class_or_nullable_class(ty: &Type) -> bool {
    match ty {
        Type::Class { .. } => true,
        Type::Nullable(inner) => matches!(inner.as_ref(), Type::Class { .. }),
        _ => false,
    }
}

impl TypeChecker {
    /// The payload of `id` reached through its references, when it is a nullable (D7): the
    /// projection that leaves the enclosing chain with `null`.
    pub(super) fn non_null(&mut self, id: ExpressionId) -> ExpressionId {
        let id = self.peel_reference_nodes(id);
        match self.builder.type_of(id) {
            Type::Nullable(inner) => {
                let (inner, span) = (inner.as_ref().clone(), self.builder.span_of(id));
                self.add(ExpressionKind::NonNullPayload { nullable: id }, inner, span)
            }
            _ => id,
        }
    }

    /// Opens a safe navigation over `id`: returns the written chain `id` is, which the new
    /// navigation joins (D7), and the payload the navigation reads.
    pub(super) fn open_chain(&mut self, id: ExpressionId) -> (Option<ExpressionId>, ExpressionId) {
        match self.builder.kind(id) {
            ExpressionKind::SafeNavigation {
                chain,
                origin: SafeNavigationOrigin::Written,
            } => {
                let chain = chain.to_owned();
                (Some(id), self.non_null(chain))
            }
            _ => (None, self.non_null(id)),
        }
    }

    /// Closes a safe navigation whose body is `body`: re-points the joined chain `joined` at
    /// it, or makes a new chain.
    pub(super) fn close_chain(
        &mut self,
        joined: Option<ExpressionId>,
        body: ExpressionId,
        origin: SafeNavigationOrigin,
        span: Span,
    ) -> ExpressionId {
        let ty = self.ty(body).nullable();
        let kind = ExpressionKind::SafeNavigation {
            chain: body,
            origin,
        };
        match joined {
            Some(chain) => {
                self.builder.replace(chain, kind, ty, span);
                chain
            }
            None => self.add(kind, ty, span),
        }
    }

    /// Wraps `id` in a coercion to `expected` when it fits only by assignability (D6), so its
    /// type is the one its position expects.
    pub(super) fn coerce_to(&mut self, id: ExpressionId, expected: &Type) -> ExpressionId {
        let found = self.ty(id);
        if &found == expected
            || found == Type::Error
            || expected == &Type::Error
            || !found.is_assignable_in(expected, &self.types)
        {
            return id;
        }
        let span = self.builder.span_of(id);
        if found == Type::Nothing {
            let kind = ExpressionKind::Coerce {
                value: id,
                kind: CoercionKind::Diverge,
            };
            return self.add(kind, expected.clone(), span);
        }
        // A value of a word type parameter given for the class that bounds it, or for one of
        // that class's superclasses: the checked unbox, as a member of the bound is called on
        // it (D6 of `generic-classes`). The word may hold anything an unchecked cast let in
        // (`as Base<Int>` of a `Sub<T : Animal>`), and a class value is read at its offsets.
        if is_class_bounded_word(&found) && is_class_or_nullable_class(expected) {
            let word = self.word_value(id);
            let kind = ExpressionKind::Coerce {
                value: word,
                kind: CoercionKind::Unbox,
            };
            return self.add(kind, expected.clone(), span);
        }
        // Up a hierarchy (D2 of `interfaces-and-inheritance`): a class to a superclass is an
        // upcast, which changes no bit; a class to an interface is the box of a reference,
        // the reference itself; an interface to a super-interface or to `Any` is the word.
        if let Some(kind) = object_conversion(&found, expected) {
            let kind = ExpressionKind::Coerce { value: id, kind };
            return self.add(kind, expected.clone(), span);
        }
        // A value with a word form given for a word is boxed (D6 of `uniform-words`): a `T`
        // for an `Any`, a `T?` for an `Any?`. A `T` for an `Any?` is boxed to `Any` and wrapped,
        // by the arm below, and `null` alone is the null word, by the last one.
        let found_payload = match &found {
            Type::Nullable(inner) => inner.as_ref(),
            other => other,
        };
        // A type parameter that may stand for a nullable (bounded by `Any?`, or by nothing) is
        // boxed to `Any?` as it is: its instance at `Int?` boxes an `Int?`, never into an `Any`.
        let nullable_parameter = matches!(
            &found,
            Type::Parameter(parameter)
                if parameter.upper_bound.as_deref().is_none_or(|bound| matches!(bound, Type::Nullable(_)))
        ) && matches!(expected, Type::Nullable(_));
        let boxes = expected.is_word()
            && !found_payload.is_word()
            && *found_payload != Type::Nothing
            && (nullable_parameter
                || matches!(found, Type::Nullable(_)) == matches!(expected, Type::Nullable(_)));
        if boxes {
            // What the type alone does not say: a share whose contents may carry loans has no
            // word form, since an `Any` holds no borrow (D4 and D5).
            if !self.types.has_word_form(&found) {
                let help = Some(format!(
                    "a '{}' may hold borrows, which an 'Any' cannot hold",
                    found
                ));
                self.report_mismatch_with_help(expected, found, span, help);
                return self.wrap_error(id);
            }
            let kind = ExpressionKind::Coerce {
                value: id,
                kind: CoercionKind::Box,
            };
            return self.add(kind, expected.clone(), span);
        }
        match expected {
            Type::Nullable(inner) if !matches!(found, Type::Nullable(_)) => {
                let value = self.coerce_to(id, inner);
                let kind = ExpressionKind::Coerce {
                    value,
                    kind: CoercionKind::WrapNullable,
                };
                self.add(kind, expected.clone(), span)
            }
            _ => {
                // A join of branches that would change a function value's representation (D8
                // of `closures`); `fit` reports the other sites with their own codes.
                if !self.converts_function_value(id, &found, expected) {
                    self.errors.push(TypeError::TypeMismatch {
                        expected: expected.clone(),
                        found,
                        span,
                        help: None,
                    });
                    return self.wrap_error(id);
                }
                let kind = ExpressionKind::Coerce {
                    value: id,
                    kind: CoercionKind::Subtype,
                };
                self.add(kind, expected.clone(), span)
            }
        }
    }

    /// Whether the node `id`, of the function type (or nullable of one) `found`, may be used as
    /// an `expected` (D8 of `closures`). Any value converts in place. A named function or
    /// variant constructor, which MIR lowers as an adapter closure, converts its own parameters
    /// and result through any step, except those of function type, which the adapter would
    /// have to convert as values. Values of other types are not this rule's.
    fn converts_function_value(&self, id: ExpressionId, found: &Type, expected: &Type) -> bool {
        // Wrapping a value into a nullable keeps the value as it is, as the payload.
        let expected = match (found, expected) {
            (Type::Fn { .. }, Type::Nullable(inner)) => inner.as_ref(),
            _ => expected,
        };
        if !found.is_function_value() || expected.is_word() || found.converts_in_place(expected) {
            return true;
        }
        if !matches!(
            self.builder.kind(id),
            ExpressionKind::FunctionReference(_) | ExpressionKind::VariantConstructor { .. }
        ) {
            return false;
        }
        let (
            Type::Fn { params, ret, .. },
            Type::Fn {
                params: expected_params,
                ret: expected_ret,
                ..
            },
        ) = (found, expected)
        else {
            return true;
        };
        // A step that boxes follows the rule of every conversion to a word: a share that may
        // carry loans has no word form (D5 of `uniform-words`), in an adapter as where a
        // conversion is written.
        let boxes_a_loan_carrier = |from: &Type, to: &Type| {
            let payload = match from {
                Type::Nullable(inner) => inner.as_ref(),
                other => other,
            };
            to.is_word()
                && !payload.is_word()
                && *payload != Type::Nothing
                && !self.types.has_word_form(payload)
        };
        let adapts = |from: &Type, to: &Type| {
            (!(from.is_function_value() || to.is_function_value()) || from.converts_in_place(to))
                && !boxes_a_loan_carrier(from, to)
        };
        expected_params
            .iter()
            .zip(params)
            .all(|(from, to)| adapts(from, to))
            && adapts(ret, expected_ret)
    }

    // Also ownership: the adjustment `coerce` chooses, deferred moves and moves out of borrows.
    /// Checks `expr`, already inferred as the node `found_id`, against `expected` at `site`,
    /// reporting what does not fit, and returns the node that fits: wrapped in the adjustment,
    /// move, copy or coercion that makes it fit (D5 and D6 of `typed-tree`), or in an error
    /// node. `deferred_move` is set when `expr` is a place whose move check was held back until
    /// the coercion is known: a borrow or copy-out moves nothing, and a value that does not fit
    /// reports only the mismatch.
    pub(super) fn fit(
        &mut self,
        expr: &Expr,
        found_id: ExpressionId,
        expected: &Type,
        site: Site,
        deferred_move: bool,
    ) -> ExpressionId {
        let found = self.ty(found_id);
        let coercion = self.coerce(&found, expected, site);
        // A function value keeps its representation when converted (D8 of `closures`). Only a
        // value used as it is, or a temporary converted before it is lent, converts: a place
        // is lent unchanged, since references are invariant.
        let converted_to = match coercion {
            Coercion::Fits(Adjustment::None) => Some(expected.clone()),
            Coercion::Fits(Adjustment::BorrowTemporary) => {
                Some(temporary_referent(&found, expected))
            }
            _ => None,
        };
        if let Some(to) =
            converted_to.filter(|to| !self.converts_function_value(found_id, &found, to))
        {
            // A named function's own conversions are its adapter's, so a closure calling it
            // would not help.
            let help = (!matches!(
                self.builder.kind(found_id),
                ExpressionKind::FunctionReference(_) | ExpressionKind::VariantConstructor { .. }
            ))
            .then(|| closure_call_help(expr, &to));
            self.report_mismatch_with_help(expected, found, expr.span, help);
            return self.wrap_error(found_id);
        }
        match coercion {
            Coercion::Fits(Adjustment::None) => {
                let id = if deferred_move {
                    // A value read out of a word is a temporary, not a place moved from (D3 of
                    // `generic-classes`).
                    if !self.is_word_read(found_id) {
                        self.check_move_source(expr, &found);
                    }
                    self.consume(found_id)
                } else if matches!(site, Site::Argument { is_place: true }) && self.is_copy(&found)
                {
                    // A shared borrow passed on is copied.
                    self.consume(found_id)
                } else {
                    found_id
                };
                self.coerce_to(id, expected)
            }
            // A mutable reborrow of a guard's binding would mutate it (D9 of `payload-patterns`).
            Coercion::Fits(Adjustment::Reborrow)
                if matches!(expected, Type::Reference { mutable: true, .. })
                    && self.reject_guard_mutation(expr, expr.span) =>
            {
                self.wrap_error(found_id)
            }
            Coercion::Fits(adjustment) => self.apply_adjustment(found_id, adjustment, expected),
            // The contents of a box move out only through `unbox()` (D6 of `heap-boxes`).
            Coercion::MovesOutOfBorrow {
                ty,
                through_box: true,
                ..
            } => {
                self.errors.push(TypeError::CannotMoveOut {
                    source: format!("the contents of 'Heap' '{}'", expr),
                    ty,
                    borrow: None,
                    clone: None,
                    destructure: None,
                    unbox: Some(format!("{}.unbox()", expr)),
                    remove: None,
                    captured: false,
                    span: expr.span,
                });
                self.wrap_error(found_id)
            }
            // The contents of a share are never moved out (D2 of `shared-references`): borrow
            // them, or clone them through a borrow.
            Coercion::MovesOutOfBorrow {
                ty,
                through_share: true,
                ..
            } => {
                let clone = self
                    .is_clone(&ty)
                    .then(|| format!("val value: &{} = &{}; value.clone()", ty, expr));
                self.errors.push(TypeError::CannotMoveOut {
                    source: format!("the contents of 'Rc' '{}'", expr),
                    ty,
                    borrow: None,
                    clone,
                    destructure: None,
                    unbox: None,
                    remove: None,
                    captured: false,
                    span: expr.span,
                });
                self.wrap_error(found_id)
            }
            Coercion::MovesOutOfBorrow { ty, nullable, .. } => {
                let clone =
                    (!ty.is_function_value() && self.is_clone(&ty)).then(|| match nullable {
                        true => format!("{}?.clone()", expr),
                        false => format!("{}.clone()", expr),
                    });
                self.errors.push(TypeError::CannotMoveOut {
                    source: format!("borrow '{}'", expr),
                    ty: if nullable { ty.nullable() } else { ty },
                    borrow: None,
                    clone,
                    destructure: None,
                    unbox: None,
                    remove: None,
                    captured: false,
                    span: expr.span,
                });
                self.wrap_error(found_id)
            }
            Coercion::NoFit => {
                if found == Type::Error {
                    return found_id;
                }
                // A value whose type has no word form given for a word says so (D5 of
                // `uniform-words`); a value that may be `null` where one that is not is
                // needed says how to narrow it (D12 of `smart-casts`).
                let help = super::numbers::conversion_help(expr, &found, expected)
                    .or_else(|| word_form_help(expr, &found, expected, &self.types))
                    .or_else(|| word_cast_help(expr, &found, expected))
                    .or_else(|| self.nullable_mismatch_help(found_id, &found, expected))
                    .or_else(|| borrow_help(expr, &found, expected, site))
                    .or_else(|| invariant_box_help(&found, expected));
                self.report_mismatch_with_help(expected, found, expr.span, help);
                self.wrap_error(found_id)
            }
        }
    }
}

/// The help for a value given for an `Any` or an `Any?` whose type has no word form (D5 of
/// `uniform-words`): a string, a struct, an enum, a list or a box is not an object yet, and
/// can be shared; a reference and a type parameter have no such form; and a function value or
/// a keeper may hold borrows, so a share of one has no word form either and none is
/// suggested. None when the mismatch is about something else (an `Any?` given for an `Any`).
fn word_form_help(
    expr: &Expr,
    found: &Type,
    expected: &Type,
    types: &prism_typed_tree::TypeTable,
) -> Option<String> {
    if !expected.is_word() {
        return None;
    }
    let payload = match found {
        Type::Nullable(inner) => inner.as_ref(),
        other => other,
    };
    match payload {
        _ if payload.has_word_form() => None,
        Type::Parameter(parameter) => Some(format!(
            "a '{}' is not known to have a word form, so it cannot be given for an 'Any'",
            parameter.name
        )),
        Type::Reference { .. } => Some(format!(
            "a '{}' has no word form: an 'Any' holds a value, never a borrow of one",
            found
        )),
        Type::Unit | Type::Nothing => Some(format!("a '{}' has no word form", found)),
        _ if types.carries_loans(payload) => Some(format!(
            "a '{}' may hold borrows, which an 'Any' cannot hold",
            found
        )),
        _ => Some(format!(
            "a '{}' is not an object yet, so it cannot be given for an 'Any'; share it: 'Rc({})'",
            found, expr
        )),
    }
}

/// The help for an `Any` or an `Any?` given where a value of a type with a word form is
/// expected (D7 of `uniform-words`): only a cast reads a word as a value of a type.
fn word_cast_help(expr: &Expr, found: &Type, expected: &Type) -> Option<String> {
    let mut word = found;
    while let Type::Reference { inner, .. } = word {
        word = inner;
    }
    let payload = |ty: &Type| match ty {
        Type::Nullable(inner) => inner.as_ref().clone(),
        other => other.clone(),
    };
    // A supertype's value is read as a subtype's by a cast too (D16 of
    // `interfaces-and-inheritance`).
    let object = payload(word).is_object_type() && payload(expected).is_object_type();
    if !(word.is_word() || object) || expected.is_word() || !expected.has_word_form() {
        return None;
    }
    let article = if word.is_word() { "an" } else { "a" };
    Some(format!(
        "{} '{}' is read as a '{}' by a cast, checked when the program runs: '{} as {}'",
        article, word, expected, expr, expected
    ))
}

/// The help for a function value that would change representation when converted (D8 of
/// `closures`): a closure literal calling it, with one parameter per parameter of `expected`.
fn closure_call_help(expr: &Expr, expected: &Type) -> String {
    let arity = match expected {
        Type::Fn { params, .. } => params.len(),
        Type::Nullable(inner) => match inner.as_ref() {
            Type::Fn { params, .. } => params.len(),
            _ => 0,
        },
        _ => 0,
    };
    const NAMES: [&str; 6] = ["x", "y", "z", "a", "b", "c"];
    let names: Vec<String> = (0..arity)
        .map(|i| match NAMES.get(i) {
            Some(name) => name.to_string(),
            None => format!("p{}", i + 1),
        })
        .collect();
    let call = format!("{}({})", expr, names.join(", "));
    let closure = if names.is_empty() {
        format!("{{ {} }}", call)
    } else {
        format!("{{ {} -> {} }}", names.join(", "), call)
    };
    format!("wrap it in a closure that calls it: '{}'", closure)
}
