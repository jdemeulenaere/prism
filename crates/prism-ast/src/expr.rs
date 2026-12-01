//! Expression syntax trees for Prism.

use crate::decl::Annotation;
use crate::span::Span;
use crate::statement::Block;
use crate::types::Type;
use std::fmt;

/// Literal values in Prism source code.
#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    /// An integer literal without a suffix: an `Int`, a `Long` when it does not fit one, or
    /// the integer type it is expected to be (D3 of `numeric-tower`). Its value is at most
    /// the largest `Long`.
    Int(i64),
    /// An integer literal ending in `L`.
    Long(i64),
    /// A literal with a fraction or an exponent.
    Double(f64),
    /// A literal ending in `f` or `F`.
    Float(f32),
    String(String),
    /// One UTF-16 unit (D9 of `strings-as-objects`).
    Char(u16),
    Bool(bool),
    Null,
}

impl Eq for Literal {}

/// The smallest and largest `Int` (D3 of `numeric-tower`): an integer literal without a suffix
/// whose value is outside them is a `Long`, unless an integer type is expected. Every rule that
/// asks whether a literal fits an `Int` reads them.
pub const INT_MIN: i64 = i32::MIN as i64;
pub const INT_MAX: i64 = i32::MAX as i64;

/// Whether `value` is an `Int`.
pub fn fits_int(value: i64) -> bool {
    (INT_MIN..=INT_MAX).contains(&value)
}

/// `value` wrapped to an `Int`: its low 32 bits, sign-extended (D2 of `numeric-tower`).
pub fn wrap_int(value: i64) -> i64 {
    value as i32 as i64
}

impl std::hash::Hash for Literal {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            Literal::Int(v) => {
                0u8.hash(state);
                v.hash(state);
            }
            Literal::Double(v) => {
                1u8.hash(state);
                v.to_bits().hash(state);
            }
            Literal::String(v) => {
                2u8.hash(state);
                v.hash(state);
            }
            Literal::Char(v) => {
                3u8.hash(state);
                v.hash(state);
            }
            Literal::Bool(v) => {
                4u8.hash(state);
                v.hash(state);
            }
            Literal::Null => {
                5u8.hash(state);
            }
            Literal::Long(v) => {
                6u8.hash(state);
                v.hash(state);
            }
            Literal::Float(v) => {
                7u8.hash(state);
                v.to_bits().hash(state);
            }
        }
    }
}

/// Binary operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinaryOp {
    // Arithmetic
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    // Comparison
    Eq,
    NotEq,
    /// `a === b`: identity (D1 and D16 of `classes`).
    Identical,
    /// `a !== b`: the negated identity test.
    NotIdentical,
    Lt,
    LtEq,
    Gt,
    GtEq,
    // Logical
    And,
    Or,
    // Prism specifics
    Elvis,         // ?:
    Range,         // ..
    HalfOpenRange, // ..<
    /// `a in b`: membership, `b.contains(a)` (D8 of `operator-conventions`).
    In,
    /// `a !in b`: the negated membership test.
    NotIn,
}

impl BinaryOp {
    pub fn as_str(&self) -> &'static str {
        match self {
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Mod => "%",
            BinaryOp::Eq => "==",
            BinaryOp::NotEq => "!=",
            BinaryOp::Identical => "===",
            BinaryOp::NotIdentical => "!==",
            BinaryOp::Lt => "<",
            BinaryOp::LtEq => "<=",
            BinaryOp::Gt => ">",
            BinaryOp::GtEq => ">=",
            BinaryOp::And => "&&",
            BinaryOp::Or => "||",
            BinaryOp::Elvis => "?:",
            BinaryOp::Range => "..",
            BinaryOp::HalfOpenRange => "..<",
            BinaryOp::In => "in",
            BinaryOp::NotIn => "!in",
        }
    }
}

/// Unary operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnaryOp {
    Neg,       // -
    Not,       // !
    Borrow,    // &
    BorrowMut, // &mut
    /// `*`: names the referent of a reference. The parser produces it only at the top of an
    /// assignment target (`*r = v`), since reads through references are implicit.
    Deref,
}

impl UnaryOp {
    pub fn as_str(&self) -> &'static str {
        match self {
            UnaryOp::Neg => "-",
            UnaryOp::Not => "!",
            UnaryOp::Borrow => "&",
            UnaryOp::BorrowMut => "&mut ",
            UnaryOp::Deref => "*",
        }
    }
}

/// A call argument, optionally named (e.g. `padding = 16`), or the trailing lambda written
/// after the argument list (`Button(onClick = handler) { Text("Click") }`), which is always the
/// call's last argument and binds to the callee's last parameter.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CallArg {
    pub name: Option<String>,
    pub value: Expr,
    pub span: Span,
    /// Whether the argument is the trailing lambda, written after the parentheses.
    pub is_trailing_lambda: bool,
    /// Whether the argument is a spread `*value`, passing a whole list to a vararg parameter
    /// (D5 of `vararg`).
    pub is_spread: bool,
}

/// A pattern of a `when` branch (D1 of `payload-patterns`): it mirrors how the matched value is
/// built.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Pattern {
    pub kind: PatternKind,
    pub span: Span,
}

/// The specific kind of a pattern.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PatternKind {
    /// `_`: matches anything.
    Wildcard,
    /// `val name` or `var name`: matches anything and binds it.
    Binding { is_var: bool, name: String },
    /// `Callee(p1, ..., pn)`: a variant or struct matched by its parts, whose callee is a dotted
    /// name (`Shape.Circle`, `Point`). The type checker resolves it; a callee that is neither a
    /// variant nor a struct is the value [`Pattern::to_expression`] spells (D2).
    Constructor {
        callee: Expr,
        arguments: Vec<PatternArgument>,
    },
    /// A value compared with the matched part by `==`. A bare variant name (`Red`,
    /// `Shape.Circle`) is one too, which the type checker resolves to a variant pattern.
    Value(Expr),
    /// Range pattern: `in start..end`, or `in start..<end`, which excludes `end`.
    InRange {
        start: Expr,
        end: Expr,
        end_inclusive: bool,
    },
    /// Kotlin's type test of the subject, `is T`, or `!is T` when `negated` (D12 of
    /// `data-enum-sealed`): only at the top of a branch of a `when` with a subject.
    IsType {
        ty: crate::types::Type,
        negated: bool,
    },
    /// Kotlin's membership test of the subject, `in e`, or `!in e` when `negated`: true when
    /// `e.contains(subject)` is (D12 of `data-enum-sealed`). `in a..b` is [`Self::InRange`].
    In { collection: Expr, negated: bool },
}

/// A sub-pattern of a constructor pattern, optionally naming a struct field (`y = val y`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PatternArgument {
    pub name: Option<String>,
    pub pattern: Pattern,
    pub span: Span,
}

impl Pattern {
    pub fn new(kind: PatternKind, span: Span) -> Self {
        Self { kind, span }
    }

    /// The value expression the pattern spells, when it is a value or a constructor pattern
    /// whose sub-patterns all spell values: `g(3)` for the constructor pattern `g(3)`. A
    /// constructor pattern whose callee is a function is this value (D2 of `payload-patterns`).
    pub fn to_expression(&self) -> Option<Expr> {
        match &self.kind {
            PatternKind::Value(expr) => Some(expr.clone()),
            PatternKind::Constructor { callee, arguments } => {
                let args = arguments
                    .iter()
                    .map(|argument| {
                        argument.pattern.to_expression().map(|value| CallArg {
                            name: argument.name.clone(),
                            value,
                            span: argument.span,
                            is_trailing_lambda: false,
                            is_spread: false,
                        })
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some(Expr::new(
                    ExprKind::Call {
                        callee: Box::new(callee.clone()),
                        type_arguments: Vec::new(),
                        args,
                    },
                    self.span,
                ))
            }
            PatternKind::Wildcard
            | PatternKind::Binding { .. }
            | PatternKind::InRange { .. }
            | PatternKind::IsType { .. }
            | PatternKind::In { .. } => None,
        }
    }
}

impl fmt::Display for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            PatternKind::Wildcard => write!(f, "_"),
            PatternKind::Binding { is_var, name } => {
                write!(f, "{} {}", if *is_var { "var" } else { "val" }, name)
            }
            PatternKind::Constructor { callee, arguments } => {
                write!(f, "{}(", callee)?;
                for (i, argument) in arguments.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    if let Some(name) = &argument.name {
                        write!(f, "{} = ", name)?;
                    }
                    write!(f, "{}", argument.pattern)?;
                }
                write!(f, ")")
            }
            PatternKind::Value(expr) => write!(f, "{}", expr),
            PatternKind::InRange {
                start,
                end,
                end_inclusive,
            } => {
                let operator = if *end_inclusive { ".." } else { "..<" };
                write!(f, "in {}{}{}", start, operator, end)
            }
            PatternKind::IsType { ty, negated } => {
                write!(f, "{} {}", if *negated { "!is" } else { "is" }, ty)
            }
            PatternKind::In {
                collection,
                negated,
            } => write!(f, "{} {}", if *negated { "!in" } else { "in" }, collection),
        }
    }
}

/// Pattern in a `when` branch.
// `Else` is the rare case; boxing every pattern for it would cost more than its size.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum WhenPattern {
    /// A pattern: without a subject, a condition (always a [`PatternKind::Value`] or, rejected
    /// by the type checker, a range).
    Pattern(Pattern),
    /// Fallback `else` branch.
    Else,
}

/// The declaration of a `when`'s subject, `val name` or `val name: Type` before the `=` of
/// `when (val name = expression)` (`smart-casts` D9): a `val` scoped to the `when`, which its
/// branches match and narrow.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WhenSubject {
    pub name: String,
    pub ty: Option<crate::types::Type>,
    /// The span of the name.
    pub span: Span,
}

/// A single branch in a `when` expression.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WhenBranch {
    pub patterns: Vec<WhenPattern>,
    /// `if condition` after the patterns (D9 of `payload-patterns`), only with a subject.
    pub guard: Option<Expr>,
    pub body: Expr,
    pub span: Span,
}

/// A single `catch (name: Type) { ... }` clause of a `try` expression.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CatchClause {
    pub name: String,
    pub name_span: Span,
    pub ty: Type,
    pub body: Block,
    pub span: Span,
}

/// The specific kind of an expression.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ExprKind {
    Literal(Literal),
    Ident(String),
    /// `this`: the receiver inside an extension function.
    This,
    /// `super` or `super<Name>`, only as the target of a member access in the body of a class,
    /// an interface or an object expression (D1 of `interfaces-and-inheritance`): the member
    /// the class inherits, called without dispatch.
    Super {
        /// The supertype written in angle brackets, with its span.
        qualifier: Option<(String, Span)>,
    },
    /// `object : Supertypes { members }` (D18 of `interfaces-and-inheritance`).
    Object(Box<crate::class::ObjectExpr>),
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        /// The explicit type arguments written after the callee (`id<Int>(1)`), empty when none
        /// are written.
        type_arguments: Vec<Type>,
        args: Vec<CallArg>,
    },
    MemberAccess {
        target: Box<Expr>,
        member: String,
        is_safe_nav: bool, // true for `?.`, false for `.`
    },
    /// A block in block position: a function body, a branch body, or a statement-position
    /// scope. Its value is its tail expression.
    Block(Block),
    If {
        cond: Box<Expr>,
        then_branch: Box<Expr>,
        else_branch: Option<Box<Expr>>,
    },
    When {
        /// The declaration of the subject, when the `when` declares it: `target` is then its
        /// initializer. Boxed, so that the rare declaration does not grow every expression.
        subject: Option<Box<WhenSubject>>,
        target: Option<Box<Expr>>,
        branches: Vec<WhenBranch>,
    },
    /// `return`, `return value`, `return@label` and `return@label value`. The label names the
    /// lambda the `return` leaves, by the function the lambda is passed to (`return@forEach`).
    /// Boxed, so that the rare label does not grow every expression.
    Return(Option<Box<ReturnLabel>>, Option<Box<Expr>>),
    /// `throw value`: raises an exception object of a class under `Throwable`. Has type `Nothing`.
    Throw(Box<Expr>),
    /// `try { ... } catch (e: T) { ... }* [finally { ... }]` or `try { ... } finally { ... }`.
    Try {
        body: Box<Block>,
        catches: Vec<CatchClause>,
        finally: Option<Box<Block>>,
    },
    /// `break`: leaves the innermost enclosing loop. It has type `Nothing`.
    Break,
    /// `continue`: starts the next iteration of the innermost enclosing loop. It has type
    /// `Nothing`.
    Continue,
    /// A closure `{ a, b -> ... }`, `{ -> ... }` declaring no parameters, or `{ ... }` with
    /// no header, which the type checker may give the implicit parameter `it` (D1 of
    /// `implicit-it`). The body is always a block, whatever the number of statements.
    Closure {
        params: Vec<ClosureParameter>,
        /// The `->` ending the parameter header, `None` when the closure has no header.
        arrow: Option<Span>,
        body: Block,
    },
    /// `target[i]` or `target[i, j]`: one or more indices, in order (D9 of
    /// `operator-conventions`).
    Index {
        target: Box<Expr>,
        indices: Vec<Expr>,
    },
    /// A string template, `"Count: $count, ${a + b}"`: its text runs and parts in source order
    /// (D5 of `string-templates`). A `$name` part is an `Ident` (or `This`) spanning the name
    /// without its `$`, so `"$x"` and `"${x}"` are the same tree.
    Template(Vec<TemplatePart>),
    /// `x++`, `++x`, `x--` or `--x` (D10 of `kotlin-spellings`): the target changes by one,
    /// and the expression is its value before the change (postfix) or after it (prefix). The
    /// target is one an assignment accepts.
    Increment {
        target: Box<Expr>,
        /// `--` rather than `++`.
        decrement: bool,
        /// The operator is written before its target.
        prefix: bool,
    },
    /// `expr is ty`, or `expr !is ty` when `negated` (D8 of `uniform-words`): whether the
    /// value holds a value of the type.
    TypeTest {
        expr: Box<Expr>,
        ty: Type,
        negated: bool,
    },
    /// `expr as ty`, or `expr as? ty` when `safe` (D7 of `uniform-words`): the value read as a
    /// value of the type, which fails, or gives `null`, when it holds none.
    Cast {
        expr: Box<Expr>,
        ty: Type,
        safe: bool,
    },
}

impl ExprKind {
    /// The token of an increment or a decrement.
    pub fn increment_operator(decrement: bool) -> &'static str {
        if decrement {
            "--"
        } else {
            "++"
        }
    }
}

/// A part of a string template.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TemplatePart {
    /// A run of text, its escapes decoded.
    Text(String),
    /// A `$name` or `${...}` part.
    Expression(Expr),
}

/// The label of a `return@label`: its name and where it is written, `@` included.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReturnLabel {
    pub name: String,
    pub span: Span,
}

/// A parameter of a closure `{ a, b -> ... }`: its name and where it is declared.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClosureParameter {
    pub name: String,
    /// The type the parameter writes, as in `{ x: Int -> x + 1 }` (D11 of `overloads`);
    /// `None` when it takes its type from the function type the lambda is checked against.
    pub ty: Option<crate::types::Type>,
    pub span: Span,
    /// The entries of a destructuring parameter `(a, b)` (D7 of `data-enum-sealed`): the
    /// parameter then has a name no source spells, and the body starts with the destructuring
    /// declaration of these entries from it, which the parser wrote and the formatter leaves
    /// out.
    pub destructured: Option<Vec<crate::statement::DestructureEntry>>,
}

impl fmt::Display for ClosureParameter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(entries) = &self.destructured {
            let entries: Vec<String> = entries.iter().map(ToString::to_string).collect();
            return write!(f, "({})", entries.join(", "));
        }
        match &self.ty {
            Some(ty) => write!(f, "{}: {}", self.name, ty),
            None => write!(f, "{}", self.name),
        }
    }
}

/// A complete expression node with its source span.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Expr {
    pub kind: ExprKind,
    /// The expression's own span, which starts after its annotations.
    pub span: Span,
    /// The annotations written before the expression (`@Suppress("x") value`,
    /// `@Composable { }`), which bind as a prefix operator does; `None` for nearly every
    /// expression (D5 of `kotlin-spellings`). They change nothing of the expression, so they
    /// are a field and not a node: what an expression is (a place, a name, a closure) reads
    /// the same with or without them. The exception is `@Composable` before a closure, which
    /// makes the closure composable whatever is expected of it (D6).
    pub annotations: Option<Box<[Annotation]>>,
}

impl Expr {
    /// Whether this is a call written infix (`a shl b`, D7 of `numeric-tower`): a method call
    /// whose callee's span starts after its receiver's, at the function's name, since the
    /// parser gives the callee of an infix call the name's span alone.
    pub fn is_infix_call(&self) -> bool {
        match &self.kind {
            ExprKind::Call {
                callee,
                type_arguments,
                args,
            } if type_arguments.is_empty() && args.len() == 1 => match &callee.kind {
                ExprKind::MemberAccess {
                    target,
                    is_safe_nav: false,
                    ..
                } => callee.span.start > target.span.start,
                _ => false,
            },
            _ => false,
        }
    }

    pub fn new(kind: ExprKind, span: Span) -> Self {
        Self {
            kind,
            span,
            annotations: None,
        }
    }

    /// The annotations written before the expression, in order.
    pub fn annotations(&self) -> &[Annotation] {
        self.annotations.as_deref().unwrap_or(&[])
    }

    /// Whether the expression is a closure written `@Composable { ... }`.
    pub fn is_composable_lambda(&self) -> bool {
        matches!(self.kind, ExprKind::Closure { .. })
            && crate::decl::has_annotation(self.annotations(), crate::decl::COMPOSABLE_ANNOTATION)
    }
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for annotation in self.annotations() {
            write!(f, "{} ", annotation)?;
        }
        match &self.kind {
            ExprKind::Literal(Literal::Int(v)) => write!(f, "{}", v),
            ExprKind::Literal(Literal::Long(v)) => write!(f, "{}L", v),
            ExprKind::Literal(Literal::Double(v)) => write!(f, "{}", v),
            ExprKind::Literal(Literal::Float(v)) => write!(f, "{}f", v),
            ExprKind::Literal(Literal::String(v)) => write!(f, "\"{}\"", v),
            ExprKind::Literal(Literal::Char(v)) => write!(f, "'{}'", char_text(*v)),
            ExprKind::Literal(Literal::Bool(v)) => write!(f, "{}", v),
            ExprKind::Literal(Literal::Null) => write!(f, "null"),
            ExprKind::Ident(id) => write!(f, "{}", id),
            ExprKind::This => write!(f, "this"),
            ExprKind::Super { qualifier: None } => write!(f, "super"),
            ExprKind::Super {
                qualifier: Some((name, _)),
            } => write!(f, "super<{}>", name),
            ExprKind::Object(_) => write!(f, "object {{ ... }}"),
            ExprKind::Binary { op, left, right } => {
                write!(f, "({} {} {})", left, op.as_str(), right)
            }
            ExprKind::Unary { op, expr } => write!(f, "({}{})", op.as_str(), expr),
            ExprKind::Call {
                callee,
                type_arguments,
                args,
            } => {
                write!(f, "{}", callee)?;
                if !type_arguments.is_empty() {
                    let written: Vec<String> =
                        type_arguments.iter().map(|ty| ty.to_string()).collect();
                    write!(f, "<{}>", written.join(", "))?;
                }
                let (trailing_lambda, regular) = match args.split_last() {
                    Some((last, regular)) if last.is_trailing_lambda => (Some(last), regular),
                    _ => (None, &args[..]),
                };
                write!(f, "(")?;
                for (i, arg) in regular.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    if let Some(name) = &arg.name {
                        write!(f, "{} = ", name)?;
                    }
                    write!(f, "{}", arg.value)?;
                }
                write!(f, ")")?;
                match trailing_lambda {
                    Some(lambda) => write!(f, " {}", lambda.value),
                    None => Ok(()),
                }
            }
            ExprKind::MemberAccess {
                target,
                member,
                is_safe_nav,
            } => {
                let sep = if *is_safe_nav { "?." } else { "." };
                write!(f, "{}{}{}", target, sep, member)
            }
            ExprKind::Block(block) => write!(f, "{}", block),
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                // A binary or unary condition is written parenthesized already.
                match cond.kind {
                    ExprKind::Binary { .. } | ExprKind::Unary { .. } => {
                        write!(f, "if {} {}", cond, then_branch)?
                    }
                    _ => write!(f, "if ({}) {}", cond, then_branch)?,
                }
                if let Some(els) = else_branch {
                    write!(f, " else {}", els)?;
                }
                Ok(())
            }
            ExprKind::When {
                subject,
                target,
                branches,
            } => {
                write!(f, "when ")?;
                if let Some(t) = target {
                    match subject.as_deref() {
                        Some(WhenSubject {
                            name, ty: Some(ty), ..
                        }) => write!(f, "(val {}: {} = {}) ", name, ty, t)?,
                        Some(WhenSubject { name, .. }) => write!(f, "(val {} = {}) ", name, t)?,
                        None => write!(f, "({}) ", t)?,
                    }
                }
                write!(f, "{{ ... {} branches }}", branches.len())
            }
            ExprKind::TypeTest { expr, ty, negated } => {
                write!(
                    f,
                    "({} {} {})",
                    expr,
                    if *negated { "!is" } else { "is" },
                    ty
                )
            }
            ExprKind::Cast { expr, ty, safe } => {
                write!(f, "({} {} {})", expr, if *safe { "as?" } else { "as" }, ty)
            }
            ExprKind::Return(label, value) => {
                write!(f, "return")?;
                if let Some(label) = label {
                    write!(f, "@{}", label.name)?;
                }
                match value {
                    Some(value) => write!(f, " {}", value),
                    None => Ok(()),
                }
            }
            ExprKind::Throw(value) => write!(f, "throw {}", value),
            ExprKind::Try {
                body,
                catches,
                finally,
            } => {
                write!(f, "try {}", body)?;
                for clause in catches {
                    write!(f, " catch ({}: {}) {}", clause.name, clause.ty, clause.body)?;
                }
                if let Some(finally_block) = finally {
                    write!(f, " finally {}", finally_block)?;
                }
                Ok(())
            }
            ExprKind::Break => write!(f, "break"),
            ExprKind::Continue => write!(f, "continue"),
            ExprKind::Closure {
                params,
                arrow,
                body,
            } => {
                write!(f, "{{ ")?;
                if params.is_empty() && arrow.is_some() {
                    write!(f, "-> ")?;
                } else if !params.is_empty() {
                    let names: Vec<String> = params.iter().map(|p| p.to_string()).collect();
                    write!(f, "{} -> ", names.join(", "))?;
                }
                write!(f, "{} }}", body.summary())
            }
            ExprKind::Index { target, indices } => {
                let written: Vec<String> = indices.iter().map(|index| index.to_string()).collect();
                write!(f, "{}[{}]", target, written.join(", "))
            }
            ExprKind::Template(parts) => {
                write!(f, "\"")?;
                for part in parts {
                    match part {
                        TemplatePart::Text(text) => write!(f, "{}", text.replace('$', "\\$"))?,
                        TemplatePart::Expression(expr) => write!(f, "${{{}}}", expr)?,
                    }
                }
                write!(f, "\"")
            }
            ExprKind::Increment {
                target,
                decrement,
                prefix,
            } => {
                let operator = ExprKind::increment_operator(*decrement);
                if *prefix {
                    write!(f, "{}{}", operator, target)
                } else {
                    write!(f, "{}{}", target, operator)
                }
            }
        }
    }
}

/// The text of a character literal's unit: the character, or `\uXXXX` for a surrogate.
pub fn char_text(unit: u16) -> String {
    match char::from_u32(u32::from(unit)) {
        Some(c) => c.to_string(),
        None => format!("\\u{:04X}", unit),
    }
}

/// The debug form of a character literal's unit, as dumps print it: `'a'`, or `'\u{d83d}'` for
/// a surrogate, as Rust prints a character.
pub fn char_debug(unit: u16) -> String {
    match char::from_u32(u32::from(unit)) {
        Some(c) => format!("{:?}", c),
        None => format!("'\\u{{{:x}}}'", unit),
    }
}
