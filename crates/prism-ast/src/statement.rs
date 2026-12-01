//! Statement syntax trees and blocks for Prism.

use crate::decl::Annotation;
use crate::expr::{BinaryOp, Expr};
use crate::span::Span;
use crate::types::Type;
use std::fmt;

/// A block: statements followed by an optional tail expression, which gives the block its
/// value. A block without a tail (empty, or ending in a declaration, an assignment or a loop)
/// has the value `Unit`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Block {
    pub statements: Vec<Statement>,
    pub tail: Option<Box<Expr>>,
    pub span: Span,
    /// The span of the block's closing `}`, where control leaves it when it falls through. An
    /// unbraced block (a branch or loop body written without braces) has its whole span.
    pub close_brace: Span,
}

impl Block {
    /// A short description for diagnostics and debug output, such as `... (2 statements)`.
    pub fn summary(&self) -> String {
        let tail = if self.tail.is_some() { ", tail" } else { "" };
        format!("... ({} statements{})", self.statements.len(), tail)
    }
}

impl fmt::Display for Block {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{{ {} }}", self.summary())
    }
}

/// The specific kind of a statement.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum StatementKind {
    /// A local `val`/`var` declaration, initialized with `=` or delegated with `by`
    /// (`property-delegation` D1).
    Local {
        is_var: bool,
        name: String,
        ty: Option<Type>,
        initializer: Expr,
        /// When `Some`, the declaration is `val`/`var name by expr`, `initializer` is the
        /// delegate expression, and this is the span of `by`.
        delegate: Option<Span>,
    },
    /// A destructuring declaration `val (name, email as address) = user` (D13 of
    /// `payload-patterns`): one local per entry, each bound to the field the entry names.
    Destructure {
        is_var: bool,
        entries: Vec<DestructureEntry>,
        initializer: Expr,
    },
    /// An assignment `target = value`. Assignments are statements, never expressions.
    Assign { target: Expr, value: Expr },
    /// A compound assignment `target op= value` (`x += 1`), which means `target = target op
    /// value` with the target evaluated once. `operator` is one of the arithmetic operators
    /// (`Add`, `Sub`, `Mul`, `Div`, `Mod`).
    CompoundAssign {
        operator: BinaryOp,
        target: Expr,
        value: Expr,
    },
    /// An expression whose value is discarded.
    Expression(Expr),
    /// `while (condition) body`.
    While { condition: Expr, body: Block },
    /// `do body while (condition)`. The condition can see the body's top-level locals.
    DoWhile { body: Block, condition: Expr },
    /// `for (variable in iterable) body`. The variable is a fresh `val` in each iteration.
    For {
        variable: String,
        variable_span: Span,
        iterable: Expr,
        body: Block,
        /// The entries of `for ((a, b) in xs)` (D7 of `data-enum-sealed`): the variable then
        /// has a name no source spells, and the body starts with the destructuring declaration
        /// of these entries from it, which the parser wrote and the formatter leaves out.
        destructured: Option<Vec<DestructureEntry>>,
    },
}

/// An entry `field` or `field as name` of a destructuring declaration, or, by position
/// (D7 of `data-enum-sealed`), `name`, `name: Type` or `_`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DestructureEntry {
    pub field: String,
    pub field_span: Span,
    /// The local's name: the field's, or the one after `as`; `_` binds nothing.
    pub name: String,
    pub name_span: Span,
    /// The type written after `:`, checked against the component's.
    pub ty: Option<crate::types::Type>,
}

impl DestructureEntry {
    /// Whether the entry is `_`, which binds nothing and calls nothing.
    pub fn is_skipped(&self) -> bool {
        self.name == "_"
    }
}

impl fmt::Display for DestructureEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.field == self.name && self.field_span == self.name_span {
            write!(f, "{}", self.field)?;
        } else {
            write!(f, "{} as {}", self.field, self.name)?;
        }
        if let Some(ty) = &self.ty {
            write!(f, ": {}", ty)?;
        }
        Ok(())
    }
}

/// A statement node with its source span.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Statement {
    pub kind: StatementKind,
    pub span: Span,
    /// The annotations written before a local declaration
    /// (`@Suppress("UNUSED_VARIABLE") val x = 1`), in order; empty for every other statement,
    /// whose leading annotations belong to its first expression.
    pub annotations: Vec<Annotation>,
}

impl Statement {
    pub fn new(kind: StatementKind, span: Span) -> Self {
        Self {
            kind,
            span,
            annotations: Vec::new(),
        }
    }
}

impl fmt::Display for Statement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            StatementKind::Local {
                is_var,
                name,
                ty,
                initializer,
                delegate,
            } => {
                let keyword = if *is_var { "var" } else { "val" };
                let op = if delegate.is_some() { "by" } else { "=" };
                match ty {
                    Some(t) => write!(f, "{} {}: {} {} {}", keyword, name, t, op, initializer),
                    None => write!(f, "{} {} {} {}", keyword, name, op, initializer),
                }
            }
            StatementKind::Destructure {
                is_var,
                entries,
                initializer,
            } => {
                let keyword = if *is_var { "var" } else { "val" };
                let entries: Vec<String> = entries.iter().map(|e| e.to_string()).collect();
                write!(f, "{} ({}) = {}", keyword, entries.join(", "), initializer)
            }
            StatementKind::Assign { target, value } => write!(f, "{} = {}", target, value),
            StatementKind::CompoundAssign {
                operator,
                target,
                value,
            } => write!(f, "{} {}= {}", target, operator.as_str(), value),
            StatementKind::Expression(expr) => write!(f, "{}", expr),
            StatementKind::While { condition, body } => {
                write!(f, "while ({}) {}", condition, body)
            }
            StatementKind::DoWhile { body, condition } => {
                write!(f, "do {} while ({})", body, condition)
            }
            StatementKind::For {
                variable,
                iterable,
                body,
                ..
            } => write!(f, "for ({} in {}) {}", variable, iterable, body),
        }
    }
}
