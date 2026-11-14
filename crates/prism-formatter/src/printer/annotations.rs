//! Annotations and the other spellings of `kotlin-spellings` (D11): each is printed as the
//! source wrote it. A declaration's annotations go on their own lines (`declarations.rs`); every
//! other annotation stays inline, followed by one space, which is what this module prints.

use super::Printer;
use crate::document::*;
use prism_ast::*;

/// `annotations` as written, each followed by one space: the prefix of what they annotate.
pub(crate) fn inline_annotations(annotations: &[Annotation]) -> String {
    annotations
        .iter()
        .map(|annotation| format!("{} ", annotation))
        .collect()
}

/// Whether `annotations` spell the composable flag, `@Composable`: what they mark is then
/// printed without `compose`, so that neither spelling is ever turned into the other.
pub(crate) fn spells_composable(annotations: &[Annotation]) -> bool {
    has_annotation(annotations, COMPOSABLE_ANNOTATION)
}

/// Clears the composable flag of the function type `ty` is, or is the nullable of, for a type
/// whose `@Composable` annotation is printed instead.
fn clear_compose(ty: &mut Type) {
    match &mut ty.kind {
        TypeKind::Function { is_compose, .. } => *is_compose = false,
        TypeKind::Nullable(inner) => clear_compose(inner),
        _ => {}
    }
}

impl Printer<'_> {
    /// A type with annotations before it: the annotations inline, then the type, without the
    /// `compose` its `@Composable` stands for.
    pub(crate) fn annotated_type(&mut self, ty: &Type) -> Document {
        let leading = self.comments_before(ty.span.start);
        let mut rest = ty.clone();
        let annotations = std::mem::take(&mut rest.annotations);
        if spells_composable(&annotations) {
            clear_compose(&mut rest);
        }
        concat(vec![
            leading,
            text(inline_annotations(&annotations)),
            self.ty(&rest),
        ])
    }

    /// `x++`, `--x`: the operator directly beside its target.
    pub(crate) fn increment(&mut self, target: &Expr, decrement: bool, prefix: bool) -> Document {
        let operator = text(ExprKind::increment_operator(decrement));
        let target = self.expression(target);
        if prefix {
            concat(vec![operator, target])
        } else {
            concat(vec![target, operator])
        }
    }
}
