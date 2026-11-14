//! Prism module / file representation.

use crate::decl::{Annotation, Declaration, ImportDecl, PackageDecl};
use crate::span::Span;

/// A use of an annotation somewhere in a file: its name and the span of the annotation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AnnotationUse {
    pub name: String,
    pub span: Span,
}

/// An entire parsed `.prism` source file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceFile {
    /// The file's annotations, written `@file:Name(...)` before everything else
    /// (`@file:JvmName("Utils")`), in order.
    pub annotations: Vec<Annotation>,
    /// Every annotation of the file, wherever it stands, by name and position, in source
    /// order: what the type checker resolves (D8 of `kotlin-spellings`). An annotation's name
    /// means the same at every depth of the file, so the checker reads this list instead of
    /// looking for annotations in each parameter, type, statement and expression.
    pub annotation_uses: Vec<AnnotationUse>,
    /// Optional package declaration (e.g. `package foo.bar`). If omitted, file is at workspace root.
    pub package: Option<PackageDecl>,
    /// List of imports at the top of the file.
    pub imports: Vec<ImportDecl>,
    /// All top-level declarations in the file.
    pub declarations: Vec<Declaration>,
    /// Source span of the entire file.
    pub span: Span,
}

impl SourceFile {
    pub fn new(
        package: Option<PackageDecl>,
        imports: Vec<ImportDecl>,
        declarations: Vec<Declaration>,
        span: Span,
    ) -> Self {
        Self {
            annotations: Vec::new(),
            annotation_uses: Vec::new(),
            package,
            imports,
            declarations,
            span,
        }
    }
}
