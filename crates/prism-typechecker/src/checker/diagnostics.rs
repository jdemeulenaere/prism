//! Diagnostics helpers shared by the checker's modules: a mismatch reported with the code of
//! its expectation's origin, error nodes, and how a diagnostic names a parameter.

use super::{Origin, TypeChecker};
use crate::error::TypeError;
use crate::types::Type;
use prism_ast::Span;
use prism_typed_tree::{ExpressionId, ExpressionKind};

/// Names parameter `index` of a callee in a diagnostic: `'content'` for a declared function, or
/// `parameter 2` (counting from 1) for a function-typed value or variant, whose parameters have
/// no names.
pub(super) fn describe_parameter(param_names: &[String], index: usize) -> String {
    match param_names.get(index) {
        Some(name) => format!("'{}'", name),
        None => format!("parameter {}", index + 1),
    }
}

impl TypeChecker {
    /// An error node keeping `children`, the nodes checked before checking gave up (D12).
    pub(super) fn error_node(&mut self, children: Vec<ExpressionId>, span: Span) -> ExpressionId {
        self.add(ExpressionKind::Error { children }, Type::Error, span)
    }

    /// An error node around `id`, for a value that does not fit where it is used.
    pub(super) fn wrap_error(&mut self, id: ExpressionId) -> ExpressionId {
        let span = self.builder.span_of(id);
        self.error_node(vec![id], span)
    }

    /// Reports that `found` is not assignable to `expected`, with the code of the current
    /// expectation origin.
    pub(super) fn report_mismatch(&mut self, expected: &Type, found: Type, span: Span) {
        self.report_mismatch_with_help(expected, found, span, None);
    }

    /// Like [`Self::report_mismatch`], with a fix to suggest.
    pub(super) fn report_mismatch_with_help(
        &mut self,
        expected: &Type,
        found: Type,
        span: Span,
        help: Option<String>,
    ) {
        let expected = expected.clone();
        self.errors.push(match self.origin {
            Origin::Value => TypeError::TypeMismatch {
                expected,
                found,
                span,
                help: help.clone(),
            },
            Origin::Return => TypeError::ReturnTypeMismatch {
                expected,
                found,
                span,
                help: help.clone(),
            },
            Origin::Argument => TypeError::ArgumentTypeMismatch {
                expected,
                found,
                span,
                help: help.clone(),
            },
        });
    }
}
