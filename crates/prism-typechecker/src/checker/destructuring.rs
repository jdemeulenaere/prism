//! Destructuring through `componentN` (D7 of `data-enum-sealed`): `val (a, b) = e` on a value
//! that is not a struct declares one local per entry from `e.component1()`, `e.component2()`,
//! ..., in order, each an `operator` member or extension; `_` calls nothing, and an entry's
//! written type is checked against its component's. A struct keeps destructuring by field
//! name (`patterns`, "Destructuring a Struct Names Its Fields").
//!
//! The value is held in a local of its own unless it is a variable, and each entry is a local
//! initialized by a call: plain `let` statements of the typed tree, so no later stage knows of
//! destructuring. The block holding the declaration takes the statements before the last
//! (`TypeChecker::statements_before`).
//!
//! Compile-time cost: one call checked per entry.

use super::TypeChecker;
use crate::error::TypeError;
use crate::scope::{Mutability, SymbolKind};
use crate::types::Type;
use prism_ast::statement::DestructureEntry;
use prism_ast::{CallArg, Expr, ExprKind, Span};
use prism_typed_tree::{ExpressionId, LocalKind, StatementId, StatementKind as TreeStatementKind};

/// What a destructuring declaration's value is, for the way it is taken apart.
pub(super) enum DestructuredValue {
    /// A struct, or a reference to one, or an error: by field names, from the inferred value.
    Fields(ExpressionId),
    /// Anything else: by position, through `componentN`.
    Components,
}

impl TypeChecker {
    /// Whether the value of a destructuring declaration whose initializer is the variable
    /// `name` is taken apart by position: its type, read without checking anything, is neither
    /// a struct nor a reference to one.
    pub(super) fn destructures_by_position(&self, initializer: &Expr) -> Option<bool> {
        let ExprKind::Ident(name) = &initializer.kind else {
            return None;
        };
        let symbol = self.env.lookup(name)?;
        let SymbolKind::Variable { ty, .. } = &symbol.kind else {
            return None;
        };
        // Only an object is known by its declared type: a nullable may be narrowed to a struct,
        // which the value's inference says.
        Some(matches!(
            ty,
            Type::Class { .. } | Type::Interface { .. } | Type::Any | Type::Parameter(_)
        ))
        .filter(|by_position| *by_position)
    }

    /// Whether the inferred value `value` of a destructuring declaration is taken apart by
    /// position.
    pub(super) fn destructured_value(&mut self, value: ExpressionId) -> DestructuredValue {
        let mut ty = self.ty(value);
        while let Type::Reference { inner, .. } = ty {
            ty = *inner;
        }
        match ty {
            Type::Struct { .. } | Type::Error | Type::Enum { .. } => {
                DestructuredValue::Fields(value)
            }
            _ => DestructuredValue::Components,
        }
    }

    /// Checks `val (entries) = initializer` by position. `inferred` is the value when it was
    /// inferred already: a temporary is then held in a local of its own, and a place is read
    /// again by each call.
    pub(super) fn check_component_destructure(
        &mut self,
        is_var: bool,
        entries: &[DestructureEntry],
        initializer: &Expr,
        inferred: Option<ExpressionId>,
        span: Span,
    ) -> StatementId {
        let mut statements = Vec::new();
        let target = match inferred {
            // A variable, read by each call.
            None => initializer.clone(),
            // Any other value, held in a local of its own: a share of an object read in place,
            // or the temporary itself.
            Some(value) => {
                let ty = self.ty(value);
                if !self.is_word_read(value) {
                    self.check_move_source(initializer, &ty);
                }
                let value = self.consume(value);
                self.synthesized_names += 1;
                let name = format!("destructured#{}", self.synthesized_names);
                let ty = self.ty(value);
                let symbol = self.bind_local(&name, ty, Mutability::Val, LocalKind::Let, span);
                let local = Self::local_of(&symbol).expect("a bound local");
                self.define_local(symbol);
                statements.push(self.builder.add_statement(
                    TreeStatementKind::Let {
                        local,
                        initializer: value,
                    },
                    initializer.span,
                ));
                Expr::new(ExprKind::Ident(name), initializer.span)
            }
        };
        let target_type = match inferred {
            Some(value) => Some(self.ty(value)),
            None => match &initializer.kind {
                ExprKind::Ident(name) => self.env.lookup(name).map(|symbol| symbol.ty()),
                _ => None,
            },
        };
        let mut reported_nullable = false;
        for (index, entry) in entries.iter().enumerate() {
            if entry.is_skipped() {
                continue;
            }
            let component = format!("component{}", index + 1);
            // A data class's generated component is its property, read in place.
            let property = target_type
                .as_ref()
                .and_then(|ty| self.generated_component_property(ty, index + 1));
            let call = if let Some(property) = property {
                Expr::new(
                    ExprKind::MemberAccess {
                        target: Box::new(target.clone()),
                        member: property,
                        is_safe_nav: false,
                    },
                    entry.field_span,
                )
            } else {
                Expr::new(
                    ExprKind::Call {
                        callee: Box::new(Expr::new(
                            ExprKind::MemberAccess {
                                target: Box::new(target.clone()),
                                member: component.clone(),
                                is_safe_nav: false,
                            },
                            entry.field_span,
                        )),
                        type_arguments: Vec::new(),
                        args: Vec::<CallArg>::new(),
                    },
                    entry.field_span,
                )
            };
            let reported = self.errors.len();
            let statement = self.check_local(
                is_var,
                false,
                &entry.name,
                entry.ty.as_ref(),
                &call,
                entry.name_span,
            );
            // A missing component is Kotlin's error, at the entry (`E4024`).
            let missing = self.errors[reported..]
                .iter()
                .any(|error| matches!(error, TypeError::UnknownField { field_name, .. } if *field_name == component));
            let nullable = matches!(target_type, Some(Type::Nullable(_)));
            if missing && nullable {
                // Kotlin's error for a value that may be null, once for the declaration: its
                // components are its payload's, read after a test.
                self.errors.truncate(reported);
                if !reported_nullable {
                    reported_nullable = true;
                    let ty = target_type
                        .as_ref()
                        .map(ToString::to_string)
                        .unwrap_or_default();
                    self.errors.push(TypeError::InvalidPattern {
                        message: format!(
                            "not nullable value required to call '{}()' method on destructuring declaration initializer of type '{}'",
                            component, ty
                        ),
                        span: entry.field_span,
                        help: Some(format!(
                            "the value may be null: test it first ('if ({} != null)'), or give a default with '?:'",
                            initializer
                        )),
                    });
                }
            } else if missing {
                self.errors.truncate(reported);
                let ty = target_type
                    .clone()
                    .map_or_else(|| initializer.to_string(), |ty| ty.to_string());
                self.errors.push(TypeError::InvalidPattern {
                    message: format!(
                        "destructuring declaration initializer of type '{}' must have a '{}()' function",
                        ty, component
                    ),
                    span: entry.field_span,
                    help: Some(format!(
                        "declare 'operator fun {}()' on it, or destructure fewer entries",
                        component
                    )),
                });
            }
            statements.push(statement);
        }
        // Every entry `_` and a variable: nothing to declare but the value's read, which has
        // no effect.
        let last = match statements.pop() {
            Some(last) => last,
            None => {
                let value = self.infer_expr(initializer);
                self.builder
                    .add_statement(TreeStatementKind::Expression { value }, span)
            }
        };
        self.statements_before.append(&mut statements);
        last
    }
}
