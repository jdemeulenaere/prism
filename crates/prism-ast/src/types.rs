//! Type representation in Prism AST.

use crate::decl::Annotation;
use crate::span::Span;
use std::fmt;

/// The structural kind of a type expression.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TypeKind {
    /// A named type, optionally with generic type arguments, e.g. `Int`, `String`, `Heap<Expr>`, `Vector<String>`.
    Named { name: String, type_args: Vec<Type> },
    /// A nullable type suffix `T?`, e.g. `String?` or `&String?`.
    Nullable(Box<Type>),
    /// A stack-scoped borrowed reference: `&T` or `&mut T`.
    Reference { mutable: bool, inner: Box<Type> },
    /// The unit type `()`.
    Unit,
    /// A function type, e.g. `(Int, String) -> Bool`, `compose () -> Unit` or, with a receiver,
    /// `mut Builder.(String) -> Unit`.
    Function {
        is_compose: bool,
        /// The receiver written before the parameter list (`ColumnScope` in
        /// `ColumnScope.() -> Unit`); `params` holds the written parameters only.
        receiver: Option<Box<FunctionTypeReceiver>>,
        params: Vec<Type>,
        /// How each parameter is written, one kind per parameter: plain, or `escaping` as in
        /// `(escaping () -> Unit) -> Unit`.
        parameter_kinds: Vec<ParameterKind>,
        return_type: Box<Type>,
    },
    /// A star projection `*`, written only as a type argument (`Box<*>`, D8 of
    /// `generic-classes`).
    Star,
}

/// The name the compiler prints and keys a built-in type by, for a name the source may write
/// (D3 of `kotlin-spellings`): `Boolean` for `Bool`, and any other name itself. The two spellings
/// are one type. `Float` is its own type (D1 of `numeric-tower`).
pub fn canonical_type_name(name: &str) -> &str {
    match name {
        "Bool" => "Boolean",
        other => other,
    }
}

/// How a callee may keep the function value given for a parameter of function type: plain
/// (it keeps nothing) or `escaping` (it may keep it anywhere).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub enum ParameterKind {
    #[default]
    Plain,
    Escaping,
}

impl ParameterKind {
    /// The kind written as `escaping` when `escaping` holds, else plain.
    pub fn escaping_if(escaping: bool) -> Self {
        if escaping {
            ParameterKind::Escaping
        } else {
            ParameterKind::Plain
        }
    }

    /// Whether the parameter is `escaping`.
    pub fn is_escaping(self) -> bool {
        self == ParameterKind::Escaping
    }

    /// Whether the callee may keep the value past the call: `escaping`.
    pub fn keeps(self) -> bool {
        self != ParameterKind::Plain
    }

    /// The modifier written before the parameter's type, if any.
    pub fn modifier(self) -> Option<&'static str> {
        match self {
            ParameterKind::Plain => None,
            ParameterKind::Escaping => Some("escaping"),
        }
    }

    /// Whether a function value whose parameter has this kind converts in place to one whose
    /// parameter has the kind `target` (contravariance): a callee that keeps nothing accepts
    /// anything.
    pub fn converts_to(self, target: ParameterKind) -> bool {
        matches!(
            (self, target),
            (ParameterKind::Plain, _) | (ParameterKind::Escaping, ParameterKind::Escaping)
        )
    }
}

impl fmt::Display for ParameterKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(modifier) = self.modifier() {
            write!(f, "{} ", modifier)?;
        }
        Ok(())
    }
}

/// The receiver of a function type: `ColumnScope` in `ColumnScope.() -> Unit`, or `Builder` in
/// `mut Builder.(String) -> Unit`, whose `mut` makes the receiver a mutable borrow.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FunctionTypeReceiver {
    pub mutable: bool,
    pub ty: Type,
}

/// A resolved or parsed type with its source span.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Type {
    pub kind: TypeKind,
    pub span: Span,
    /// The annotations written before the type (`@Composable () -> Unit`), in order; empty for
    /// nearly every type. They say nothing of the type: `@Composable` is the `is_compose` flag
    /// of the function type it marks, and the others are ignored. Only the formatter prints
    /// them, and the type's text ([`fmt::Display`]) leaves them out.
    pub annotations: Vec<Annotation>,
}

impl Type {
    pub fn new(kind: TypeKind, span: Span) -> Self {
        Self {
            kind,
            span,
            annotations: Vec::new(),
        }
    }

    /// Helper for a simple named type without arguments (e.g., `Int`).
    pub fn named(name: impl Into<String>, span: Span) -> Self {
        Self::new(
            TypeKind::Named {
                name: name.into(),
                type_args: Vec::new(),
            },
            span,
        )
    }

    /// Helper for a generic named type (e.g., `Heap<T>`).
    pub fn generic(name: impl Into<String>, type_args: Vec<Type>, span: Span) -> Self {
        Self::new(
            TypeKind::Named {
                name: name.into(),
                type_args,
            },
            span,
        )
    }

    /// Helper for a nullable type `T?`.
    pub fn nullable(inner: Type, span: Span) -> Self {
        Self::new(TypeKind::Nullable(Box::new(inner)), span)
    }

    /// Helper for an immutable reference `&T`.
    pub fn reference(inner: Type, span: Span) -> Self {
        Self::new(
            TypeKind::Reference {
                mutable: false,
                inner: Box::new(inner),
            },
            span,
        )
    }

    /// Helper for a mutable reference `&mut T`.
    pub fn reference_mut(inner: Type, span: Span) -> Self {
        Self::new(
            TypeKind::Reference {
                mutable: true,
                inner: Box::new(inner),
            },
            span,
        )
    }

    /// Helper for unit `()`.
    pub fn unit(span: Span) -> Self {
        Self::new(TypeKind::Unit, span)
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            // A built-in type prints under one name, whichever the source wrote (D2 and D3 of
            // `kotlin-spellings`): this text is hashed and compared, and shown in messages.
            TypeKind::Named { name, type_args } => {
                write!(f, "{}", canonical_type_name(name))?;
                if !type_args.is_empty() {
                    write!(f, "<")?;
                    for (i, arg) in type_args.iter().enumerate() {
                        if i > 0 {
                            write!(f, ", ")?;
                        }
                        write!(f, "{}", arg)?;
                    }
                    write!(f, ">")?;
                }
                Ok(())
            }
            // `(() -> Unit)?`: without parentheses the `?` would bind to the return type, and
            // `(&T)?` would read as a reference to a `T?`.
            TypeKind::Nullable(inner)
                if matches!(
                    inner.kind,
                    TypeKind::Function { .. } | TypeKind::Reference { .. }
                ) =>
            {
                write!(f, "({})?", inner)
            }
            TypeKind::Nullable(inner) => write!(f, "{}?", inner),
            TypeKind::Reference { mutable, inner } => {
                let prefix = if *mutable { "&mut " } else { "&" };
                // `&(User.() -> Unit)`: without parentheses the reference would read as the
                // function type's receiver.
                match &inner.kind {
                    TypeKind::Function {
                        receiver: Some(_), ..
                    } => write!(f, "{}({})", prefix, inner),
                    _ => write!(f, "{}{}", prefix, inner),
                }
            }
            TypeKind::Unit => write!(f, "()"),
            TypeKind::Function {
                is_compose,
                receiver,
                params,
                parameter_kinds,
                return_type,
            } => {
                // Kotlin's spelling, whichever the source wrote (D2 of `kotlin-spellings`).
                if *is_compose {
                    write!(f, "@Composable ")?;
                }
                if let Some(receiver) = receiver {
                    if receiver.mutable {
                        write!(f, "mut ")?;
                    }
                    write!(f, "{}.", receiver.ty)?;
                }
                write!(f, "(")?;
                for (i, p) in params.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    let kind = parameter_kinds.get(i).copied().unwrap_or_default();
                    write!(f, "{}{}", kind, p)?;
                }
                write!(f, ") -> {}", return_type)
            }
            TypeKind::Star => write!(f, "*"),
        }
    }
}
