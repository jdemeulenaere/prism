//! The file structure, declarations and types.

use super::annotations::{inline_annotations, spells_composable};
use super::{BlankLine, CommaList, Printer};
use crate::document::*;
use prism_ast::*;
use prism_lexer::TokenKind;

/// An item of the top-level list.
enum TopLevelItem<'a> {
    /// A `@file:` annotation, above everything else (D11 of `kotlin-spellings`).
    Annotation(&'a Annotation),
    Package(&'a PackageDecl),
    /// An import line, printed at the place (the span) of the line that sorts there.
    Import(ImportLine<'a>, Span),
    Declaration(&'a Declaration),
}

impl TopLevelItem<'_> {
    fn span(&self) -> Span {
        match self {
            TopLevelItem::Annotation(annotation) => annotation.span,
            TopLevelItem::Package(package) => package.span,
            TopLevelItem::Import(_, place) => *place,
            TopLevelItem::Declaration(declaration) => declaration.span(),
        }
    }
}

/// An import line as written: one import, or the imports of one group, which the formatter
/// never merges or splits (D6 of `grouped-imports`).
struct ImportLine<'a> {
    /// The line's imports, in written order until sorted.
    imports: Vec<&'a ImportDecl>,
    /// The whole line: the import's span, or its group's.
    span: Span,
    /// Whether it is printed as a group: written as one, of two names or more, or of one name
    /// with a comment inside the braces, which a plain line would move (D3).
    grouped: bool,
}

impl ImportLine<'_> {
    /// The text the line is sorted by: an import's path, or a group's directory followed by
    /// `/{` and its names, so that a group follows the plain imports of its directory (D6).
    fn text(&self) -> String {
        match (self.grouped, self.imports.as_slice()) {
            (false, [import, ..]) => import_text(import),
            _ => format!(
                "{}{{{}}}",
                self.directory(),
                self.imports
                    .iter()
                    .map(|import| import.path.last().map_or("", String::as_str))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    /// The text before a group's `{`: `/`, the directory's segments each followed by `/`, or
    /// nothing for a group of the importer's own directory.
    fn directory(&self) -> String {
        let Some(first) = self.imports.first() else {
            return String::new();
        };
        let mut text = String::from(if first.is_root { "/" } else { "" });
        for segment in &first.path[..first.path.len().saturating_sub(1)] {
            text.push_str(segment);
            text.push('/');
        }
        text
    }
}

/// The text an import is printed and sorted by: its path, with a leading `/` when it is
/// root-anchored, so root-anchored imports sort before sibling ones (D9 of
/// `explicit-library`).
pub(crate) fn import_text(import: &ImportDecl) -> String {
    format!(
        "{}{}",
        if import.is_root { "/" } else { "" },
        import.path.join("/")
    )
}

impl<'a> Printer<'a> {
    pub(crate) fn source_file(&mut self, file: &SourceFile) -> Document {
        let mut items: Vec<TopLevelItem> = file
            .annotations
            .iter()
            .map(TopLevelItem::Annotation)
            .collect();
        if let Some(package) = &file.package {
            items.push(TopLevelItem::Package(package));
        }
        // The import lines sorted by their text, and the names of each group, each line printed
        // at the place of the line that sorts there, unless a comment lies among them, which
        // keeps them as written so that no comment moves relative to code (D9 of
        // `explicit-library`, D6 of `grouped-imports`).
        let mut lines = self.import_lines(&file.imports);
        let places: Vec<Span> = lines.iter().map(|line| line.span).collect();
        let sorted = !self.comment_among_imports(&places);
        if sorted {
            for line in &mut lines {
                line.imports
                    .sort_by(|a, b| a.path.last().cmp(&b.path.last()));
            }
            lines.sort_by_cached_key(ImportLine::text);
        }
        items.extend(
            lines
                .into_iter()
                .zip(places)
                .map(|(line, place)| TopLevelItem::Import(line, place)),
        );
        // The declarations an enum class stands for are no source (D9 of `data-enum-sealed`).
        items.extend(
            file.declarations
                .iter()
                .filter(|declaration| !declaration.is_generated())
                .map(TopLevelItem::Declaration),
        );
        // One blank line after the package declaration, after the last import, and between
        // two declarations unless both are top-level `val`s (D8 of `prism-fmt`). The imports
        // are one block, without blank lines, unless a comment among them keeps them as
        // written (D10 of `kotlin-format`).
        let blank_after: Vec<BlankLine> = (0..items.len())
            .map(|index| match (&items[index], items.get(index + 1)) {
                (_, None) => BlankLine::AsWritten,
                (TopLevelItem::Annotation(_), Some(TopLevelItem::Annotation(_))) => {
                    BlankLine::Never
                }
                (TopLevelItem::Annotation(_), _) => BlankLine::Always,
                (TopLevelItem::Package(_), _) => BlankLine::Always,
                (TopLevelItem::Import(..), Some(TopLevelItem::Import(..))) if sorted => {
                    BlankLine::Never
                }
                (TopLevelItem::Import(..), Some(TopLevelItem::Import(..))) => BlankLine::AsWritten,
                (TopLevelItem::Import(..), _) => BlankLine::Always,
                (
                    TopLevelItem::Declaration(Declaration::Var(_)),
                    Some(TopLevelItem::Declaration(Declaration::Var(_))),
                ) => BlankLine::AsWritten,
                (TopLevelItem::Declaration(_), _) => BlankLine::Always,
            })
            .collect();
        let source_length = self.source.len();
        self.vertical_list(
            &items,
            TopLevelItem::span,
            |printer, item| match item {
                TopLevelItem::Annotation(annotation) => text(annotation.to_string()),
                TopLevelItem::Package(package) => {
                    text(format!("package {}", package.path.join(".")))
                }
                TopLevelItem::Import(line, _) => printer.import_line(line),
                TopLevelItem::Declaration(declaration) => printer.declaration(declaration),
            },
            source_length,
            |index| blank_after[index],
        )
        .unwrap_or(Document::Empty)
    }

    /// The import lines of a file as written: a plain import is a line, and the imports of
    /// one group, which the parser records with the group's span, are one (D6 of
    /// `grouped-imports`).
    fn import_lines<'i>(&self, imports: &'i [ImportDecl]) -> Vec<ImportLine<'i>> {
        let mut lines: Vec<ImportLine> = Vec::new();
        for import in imports {
            match (import.group, lines.last_mut()) {
                (Some(group), Some(line)) if line.grouped && line.span == group => {
                    line.imports.push(import)
                }
                (group, _) => lines.push(ImportLine {
                    imports: vec![import],
                    span: group.unwrap_or(import.span),
                    grouped: group.is_some(),
                }),
            }
        }
        // A group of one is printed as a plain import (D3), unless a comment inside its braces
        // would have to move.
        for line in &mut lines {
            if line.grouped && line.imports.len() == 1 {
                line.grouped = self.comments.iter().any(|comment| {
                    comment.span.start > line.span.start && comment.span.start < line.span.end
                });
            }
        }
        lines
    }

    /// An import line: a plain import, or a group's directory and its names, filled (D9 of
    /// `grouped-imports`), or as a comma list of "Breaking Lists" when written with a trailing
    /// comma or with a comment inside the braces (D6).
    fn import_line(&mut self, line: &ImportLine) -> Document {
        match (line.grouped, line.imports.as_slice()) {
            (false, [import, ..]) => text(format!("import {}", import_text(import))),
            _ if !self.group_keeps_list_layout(line) => Self::filled_group(line),
            _ => {
                let names = self.comma_list(
                    &line.imports,
                    |import| import.span,
                    |_, import| text(import.path.last().cloned().unwrap_or_default()),
                    CommaList {
                        open: "{",
                        close: "}",
                        close_offset: line.span.end - 1,
                        trailing_comma: true,
                    },
                );
                concat(vec![text(format!("import {}", line.directory())), names])
            }
        }
    }

    /// Whether a group is laid out as a list of "Breaking Lists" rather than filled: when its
    /// author wrote a trailing comma, which keeps it one name per line, or a comment inside its
    /// braces, which stays beside its name (D9 of `grouped-imports`).
    fn group_keeps_list_layout(&self, line: &ImportLine) -> bool {
        let close = line.span.end - 1;
        let trailing_comma = self
            .token_before(close)
            .is_some_and(|token| token.kind == TokenKind::Comma);
        trailing_comma
            || self.comments.iter().any(|comment| {
                comment.span.start > line.span.start && comment.span.start < line.span.end
            })
    }

    /// A group filled (D9 of `grouped-imports`): `import`, the directory and `{`, then its names
    /// packed up to the line width, each line after the first indented once, and `}` after the
    /// last name. A name that does not fit after the names before it starts the next line; the
    /// first starts a line after `{` when it does not fit there. An import line starts at the
    /// first column, so the width of each line is known as it is filled.
    fn filled_group(line: &ImportLine) -> Document {
        let mut lines: Vec<String> = Vec::new();
        let mut current = format!("import {}{{", line.directory());
        // Whether the current line is a continuation line that holds no name yet.
        let mut at_line_start = false;
        let count = line.imports.len();
        for (index, import) in line.imports.iter().enumerate() {
            let name = import.path.last().map_or("", String::as_str);
            let separator = usize::from(index > 0 && !at_line_start);
            let indentation = if lines.is_empty() { 0 } else { INDENT_WIDTH };
            // The line with the name, the space before it, and the `,` or `}` after it.
            let width =
                indentation + current.chars().count() + separator + name.chars().count() + 1;
            if width > LINE_WIDTH && !at_line_start {
                lines.push(std::mem::take(&mut current));
                at_line_start = true;
            }
            if index > 0 && !at_line_start {
                current.push(' ');
            }
            current.push_str(name);
            current.push(if index + 1 == count { '}' } else { ',' });
            at_line_start = false;
        }
        lines.push(current);
        let mut lines = lines.into_iter();
        let first = text(lines.next().unwrap_or_default());
        let rest: Vec<Document> = lines.flat_map(|line| [hard_line(), text(line)]).collect();
        if rest.is_empty() {
            first
        } else {
            concat(vec![first, indent(concat(rest))])
        }
    }

    /// Whether a comment starts between the first import line's start and the end of the
    /// line the last one ends on.
    fn comment_among_imports(&self, lines: &[Span]) -> bool {
        let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
            return false;
        };
        let line_end = self.source[last.end..]
            .find('\n')
            .map_or(self.source.len(), |offset| last.end + offset);
        self.comments
            .iter()
            .any(|comment| comment.span.start >= first.start && comment.span.start < line_end)
    }

    fn declaration(&mut self, declaration: &Declaration) -> Document {
        let annotations = declaration.annotations();
        let Some(last) = annotations.last() else {
            return self.declaration_after_annotations(declaration);
        };
        // Annotations on their own lines above the declaration, in order (D2 of
        // `compose-library-in-prism`); comments between them stay before what follows them.
        let mut parts = Vec::new();
        for (index, annotation) in annotations.iter().enumerate() {
            if index > 0 {
                parts.push(self.comments_before(annotation.span.start));
            }
            parts.push(text(annotation.to_string()));
            parts.push(hard_line());
        }
        let rest_start = self
            .token_at(last.span.end)
            .map_or(last.span.end, |token| token.span.start);
        parts.push(self.comments_before(rest_start));
        // The rest is printed as a declaration starting after the annotations, so its written
        // visibility is read at its own start.
        let mut rest = declaration.clone();
        rest.annotations_mut().clear();
        match &mut rest {
            Declaration::Function(f) => {
                f.span.start = rest_start;
                // `@Composable`, printed above, is not printed again as `compose`.
                if spells_composable(annotations) {
                    f.is_compose = false;
                }
            }
            Declaration::Struct(s) => s.span.start = rest_start,
            Declaration::Enum(e) => e.span.start = rest_start,
            Declaration::Var(v) => v.span.start = rest_start,
            Declaration::ExtensionProperty(p) => p.span.start = rest_start,
            Declaration::Class(c) => c.span.start = rest_start,
        }
        parts.push(self.declaration_after_annotations(&rest));
        concat(parts)
    }

    fn declaration_after_annotations(&mut self, declaration: &Declaration) -> Document {
        match declaration {
            Declaration::Function(function) => self.function(function),
            Declaration::Struct(structure) => self.structure(structure),
            Declaration::Enum(enumeration) => match &enumeration.class_form {
                Some(class) => {
                    let mut class = class.as_ref().clone();
                    class.span.start = enumeration.span.start;
                    self.enum_class(&class)
                }
                None => self.enumeration(enumeration),
            },
            Declaration::Class(class) => self.class(class),
            Declaration::Var(variable) => {
                let mut parts = vec![self.visibility(variable.visibility, variable.span)];
                let constant = if variable.is_const { "const " } else { "" };
                parts.push(text(format!("{}val {}", constant, variable.name)));
                if let Some(ty) = &variable.ty {
                    parts.push(text(": "));
                    parts.push(self.ty(ty));
                }
                parts.push(text(" ="));
                parts.push(self.right_side(&variable.initializer));
                concat(parts)
            }
            Declaration::ExtensionProperty(property) => {
                let mut parts = vec![self.visibility(property.visibility, property.span)];
                if let Some(library) = property.library {
                    parts.push(text(format!("{} ", library.kind.as_str())));
                }
                parts.push(text(format!("{} ", property.keyword())));
                if !property.type_parameters.is_empty() {
                    parts.push(self.type_parameters(&property.type_parameters));
                    parts.push(text(" "));
                }
                parts.push(self.ty(&property.receiver));
                parts.push(text(format!(".{}: ", property.name)));
                parts.push(self.ty(&property.ty));
                // The getter (D13 of `core-library-in-prism`): an expression getter on the
                // header's line when the declaration fits, else on the next line, indented one
                // level, as Kotlin writes it; a block getter on the header's line. A getter
                // written on the line after its header stays there (D11 of `kotlin-format`).
                if let Some(getter) = &property.getter {
                    // The getter starts at its first annotation, which stays on its line.
                    let start = getter
                        .annotations
                        .first()
                        .map_or(getter.span.start, |annotation| annotation.span.start);
                    let get = format!("{}get()", inline_annotations(&getter.annotations));
                    let on_its_line = self.breaks_before(start);
                    let comments = self.comments_before(start);
                    match &getter.body {
                        FunctionBody::Expr(body) => {
                            let accessor = concat(vec![
                                comments,
                                text(format!("{} =", get)),
                                self.value_after_equals(body),
                            ]);
                            parts.push(if on_its_line {
                                indent(concat(vec![hard_line(), accessor]))
                            } else {
                                loose_group(indent_if_break(concat(vec![line(), accessor])))
                            });
                        }
                        // Beside a setter, a block getter goes on the next line, indented as the
                        // setter is, as Kotlin writes both accessors.
                        FunctionBody::Block(block) if property.setter.is_some() || on_its_line => {
                            let block = self.block(block);
                            parts.push(indent(concat(vec![
                                hard_line(),
                                comments,
                                text(format!("{} ", get)),
                                block,
                            ])));
                        }
                        FunctionBody::Block(block) => {
                            parts.push(text(" "));
                            parts.push(comments);
                            parts.push(text(format!("{} ", get)));
                            parts.push(self.block(block));
                        }
                    }
                }
                // The setter on the next line, indented one level (D5 of
                // `writable-extension-properties`).
                if let Some(setter) = &property.setter {
                    let comments = self.comments_before(setter.span.start);
                    let mut header = vec![
                        hard_line(),
                        comments,
                        text(format!(
                            "{}set({}",
                            inline_annotations(&setter.annotations),
                            setter.parameter
                        )),
                    ];
                    if let Some(ty) = &setter.parameter_type {
                        header.push(text(": "));
                        header.push(self.ty(ty));
                    }
                    header.push(text(")"));
                    match &setter.body {
                        FunctionBody::Expr(body) => {
                            header.push(text(" ="));
                            header.push(self.value_after_equals(body));
                        }
                        FunctionBody::Block(block) => {
                            header.push(text(" "));
                            header.push(self.block(block));
                        }
                    }
                    parts.push(indent(concat(header)));
                }
                concat(parts)
            }
        }
    }

    /// The visibility modifier and its space: `public`, `internal` and `package` always,
    /// `private` only when written (D5), since it is the default.
    fn visibility(&self, visibility: Visibility, span: Span) -> Document {
        match visibility {
            Visibility::Public => text("public "),
            Visibility::Internal => text("internal "),
            Visibility::Package => text("package "),
            Visibility::Private if self.kind_at(span.start) == Some(&TokenKind::Private) => {
                text("private ")
            }
            Visibility::Private => Document::Empty,
            Visibility::Protected => text("protected "),
        }
    }

    pub(crate) fn type_parameters(&mut self, parameters: &[TypeParameter]) -> Document {
        if parameters.is_empty() {
            return Document::Empty;
        }
        let mut parts = vec![text("<")];
        for (index, parameter) in parameters.iter().enumerate() {
            if index > 0 {
                parts.push(text(", "));
            }
            parts.push(self.comments_before(parameter.span.start));
            if let Some(keyword) = parameter.variance.keyword() {
                parts.push(text(format!("{} ", keyword)));
            }
            parts.push(text(parameter.name.clone()));
            if let Some(bound) = parameter.bound {
                parts.push(text(format!(" : {}", bound.as_str())));
            }
            if let Some(bound) = &parameter.upper_bound {
                parts.push(text(" : "));
                parts.push(self.ty(bound));
            }
        }
        parts.push(text(">"));
        concat(parts)
    }

    fn function(&mut self, function: &FunctionDecl) -> Document {
        self.function_with(function, None)
    }

    /// A function printed after `visibility`, the modifier a class member writes or not
    /// (D14 of `classes`), in place of the one its declaration's start is read for.
    pub(crate) fn function_after_visibility(
        &mut self,
        function: &FunctionDecl,
        visibility: Document,
    ) -> Document {
        self.function_with(function, Some(visibility))
    }

    fn function_with(&mut self, function: &FunctionDecl, visibility: Option<Document>) -> Document {
        let mut parts = Vec::new();
        // The context parameter goes on its own line above the rest of the declaration (D11 of
        // `receiver-lambdas`); the visibility is read after it.
        let mut modifiers = function.span;
        if let Some(context) = &function.context {
            parts.push(text(format!("context({}: ", context.name)));
            parts.push(self.ty(&context.ty));
            parts.push(text(")"));
            parts.push(hard_line());
            if let Some(token) = self.token_at(context.span.end) {
                let start = token.span.start;
                parts.push(self.comments_before(start));
            }
            modifiers.start = context.span.end;
        }
        parts.push(match visibility {
            Some(visibility) => visibility,
            None => self.visibility(function.visibility, modifiers),
        });
        if let Some(library) = function.library {
            parts.push(text(format!("{} ", library.kind.as_str())));
        }
        if function.is_inline {
            parts.push(text("inline "));
        }
        if function.is_operator {
            parts.push(text("operator "));
        }
        if function.is_compose {
            parts.push(text("compose "));
        }
        if let Some(receiver) = &function.receiver {
            if receiver.mode != ReceiverMode::Shared {
                parts.push(text(format!("{} ", receiver.mode.as_str())));
            }
        }
        parts.push(text("fun "));
        if !function.type_parameters.is_empty() {
            parts.push(self.type_parameters(&function.type_parameters));
            parts.push(text(" "));
        }
        if let Some(receiver) = &function.receiver {
            parts.push(self.ty(&receiver.ty));
            parts.push(text("."));
        }
        parts.push(text(function.name.clone()));

        // The parameter list starts at the first `(` after the receiver and type parameters.
        let header_end = function
            .receiver
            .as_ref()
            .map(|receiver| receiver.span.end)
            .into_iter()
            .chain(function.type_parameters.iter().map(|p| p.span.end))
            .max()
            .unwrap_or(function.span.start);
        let open = self.find_token(header_end, &TokenKind::LParen);
        let close_search = function
            .params
            .last()
            .map_or_else(|| open.map_or(header_end, |t| t.span.end), |p| p.span.end);
        let close_offset = self
            .find_token(close_search, &TokenKind::RParen)
            .map_or(close_search, |t| t.span.start);
        parts.push(self.comma_list(
            &function.params,
            |parameter| parameter.span,
            |printer, parameter| printer.parameter(parameter),
            CommaList {
                open: "(",
                close: ")",
                close_offset,
                trailing_comma: true,
            },
        ));
        if let Some(return_type) = &function.return_type {
            parts.push(text(": "));
            parts.push(self.ty(return_type));
        }
        match &function.body {
            Some(FunctionBody::Block(block)) => {
                parts.push(text(" "));
                parts.push(self.block(block));
            }
            Some(FunctionBody::Expr(body)) => {
                parts.push(text(" ="));
                parts.push(self.right_side(body));
            }
            None => {}
        }
        concat(parts)
    }

    pub(crate) fn parameter(&mut self, parameter: &Param) -> Document {
        let inline_modifier = match parameter.inline_modifier {
            InlineModifier::None => "",
            InlineModifier::Noinline => "noinline ",
            InlineModifier::Crossinline => "crossinline ",
        };
        let modifier = if parameter.is_vararg { "vararg " } else { "" };
        let annotations = inline_annotations(&parameter.annotations);
        let mut parts = vec![text(format!(
            "{}{}{}{}: ",
            annotations, inline_modifier, modifier, parameter.name
        ))];
        // A comment before the type stays before `escaping`, which its type must follow on
        // the line.
        parts.push(self.comments_before(parameter.ty.span.start));
        parts.push(text(parameter.kind.to_string()));
        parts.push(self.ty(&parameter.ty));
        if let Some(default) = &parameter.default_value {
            parts.push(text(" ="));
            parts.push(self.value_after_equals(default));
        }
        concat(parts)
    }

    fn marker(marker: Option<TypeMarker>) -> Document {
        match marker {
            Some(marker) => text(format!(" : {}", marker.as_str())),
            None => Document::Empty,
        }
    }

    fn structure(&mut self, structure: &StructDecl) -> Document {
        let mut parts = vec![
            self.visibility(structure.visibility, structure.span),
            text(format!("struct {}", structure.name)),
            self.type_parameters(&structure.type_parameters),
        ];
        let is_block_form = self.slice(structure.span).ends_with('}');
        if is_block_form {
            parts.push(Self::marker(structure.marker));
            parts.push(text(" "));
            let open = self
                .find_token(structure.span.start, &TokenKind::LBrace)
                .map_or(structure.span.start, |t| t.span.start);
            let close = structure.span.end - 1;
            parts.push(self.member_body(
                &structure.fields,
                |field| field.span,
                |printer, field| printer.field(field, true),
                open,
                close,
            ));
        } else {
            let search = structure
                .type_parameters
                .last()
                .map_or(structure.span.start, |p| p.span.end);
            let open = self
                .find_token(search, &TokenKind::LParen)
                .map_or(search, |t| t.span.end);
            let close_search = structure.fields.last().map_or(open, |field| field.span.end);
            let close_offset = self
                .find_token(close_search, &TokenKind::RParen)
                .map_or(close_search, |t| t.span.start);
            parts.push(self.comma_list(
                &structure.fields,
                |field| field.span,
                |printer, field| printer.field(field, false),
                CommaList {
                    open: "(",
                    close: ")",
                    close_offset,
                    trailing_comma: true,
                },
            ));
            parts.push(Self::marker(structure.marker));
        }
        concat(parts)
    }

    /// A struct field; `val` is printed in the block form, and in the shorthand form when
    /// written (D5), and a visibility modifier as written, which `val` or `var` always follows
    /// (D8 of `field-visibility`).
    fn field(&mut self, field: &StructField, is_block_form: bool) -> Document {
        let modifier = field
            .visibility
            .map_or(String::new(), |visibility| format!("{} ", visibility));
        let keyword = if field.is_var {
            "var "
        } else if is_block_form
            || field.visibility.is_some()
            || self.kind_at(field.span.start) == Some(&TokenKind::Val)
        {
            "val "
        } else {
            ""
        };
        // Annotations come first, on the field's line (D7 of `library-state`).
        let annotations: String = field
            .annotations
            .iter()
            .map(|annotation| format!("{} ", annotation))
            .collect();
        let mut parts = vec![
            text(format!(
                "{}{}{}{}: ",
                annotations, modifier, keyword, field.name
            )),
            self.ty(&field.ty),
        ];
        // A default is printed after the type, as a parameter's is (D5 of
        // `struct-field-defaults`).
        if let Some(default) = &field.default {
            parts.push(text(" ="));
            parts.push(self.value_after_equals(default));
        }
        concat(parts)
    }

    fn enumeration(&mut self, enumeration: &EnumDecl) -> Document {
        let open = self
            .find_token(enumeration.span.start, &TokenKind::LBrace)
            .map_or(enumeration.span.start, |t| t.span.start);
        let close = enumeration.span.end - 1;
        let mut parts = vec![
            self.visibility(enumeration.visibility, enumeration.span),
            text(format!("enum {}", enumeration.name)),
            self.type_parameters(&enumeration.type_parameters),
            Self::marker(enumeration.marker),
            text(" "),
        ];
        parts.push(self.member_body(
            &enumeration.variants,
            |variant| variant.span,
            |printer, variant| printer.variant(variant),
            open,
            close,
        ));
        concat(parts)
    }

    fn variant(&mut self, variant: &EnumVariant) -> Document {
        if variant.fields.is_empty() {
            return text(variant.name.clone());
        }
        let close_offset = variant.span.end - 1;
        let payload = self.comma_list(
            &variant.fields,
            |field| field.span,
            |printer, field| printer.ty(field),
            CommaList {
                open: "(",
                close: ")",
                close_offset,
                trailing_comma: true,
            },
        );
        concat(vec![text(variant.name.clone()), payload])
    }

    /// A struct or enum body between `open` (`{`) and `close` (`}`): kept on one line when it
    /// was written on one line without comments and still fits, otherwise one member per line
    /// (D9).
    fn member_body<T>(
        &mut self,
        members: &[T],
        span_of: impl Fn(&T) -> Span,
        mut print_member: impl FnMut(&mut Self, &T) -> Document,
        open: usize,
        close: usize,
    ) -> Document {
        let one_line =
            !members.is_empty() && self.same_line(open, close) && !self.has_comment_before(close);
        if !one_line {
            let list = self.vertical_list(members, span_of, print_member, close, |_| {
                BlankLine::AsWritten
            });
            return self.braced(list);
        }
        let mut items = Vec::new();
        for (index, member) in members.iter().enumerate() {
            if index > 0 {
                items.push(if_break(Document::Empty, text(",")));
                items.push(line());
            }
            items.push(print_member(self, member));
        }
        group(concat(vec![
            text("{"),
            indent(concat(vec![line(), concat(items)])),
            line(),
            text("}"),
        ]))
    }

    // --- Types ---

    /// A type, never broken, with the parentheses its meaning needs (D5): around a function
    /// type, a reference or a nullable type made nullable.
    pub(crate) fn ty(&mut self, ty: &Type) -> Document {
        if !ty.annotations.is_empty() {
            return self.annotated_type(ty);
        }
        let leading = self.comments_before(ty.span.start);
        let printed = match &ty.kind {
            TypeKind::Named { name, type_args } => {
                let mut parts = vec![text(name.clone())];
                if !type_args.is_empty() {
                    parts.push(self.type_arguments(type_args));
                }
                concat(parts)
            }
            TypeKind::Nullable(inner) => {
                let needs_parentheses = matches!(
                    inner.kind,
                    TypeKind::Function { .. } | TypeKind::Reference { .. } | TypeKind::Nullable(_)
                );
                let inner = self.ty(inner);
                if needs_parentheses {
                    concat(vec![text("("), inner, text(")?")])
                } else {
                    concat(vec![inner, text("?")])
                }
            }
            // `&(User.() -> Unit)`: without parentheses the reference would read as the
            // function type's receiver.
            TypeKind::Reference { mutable, inner } => {
                let prefix = text(if *mutable { "&mut " } else { "&" });
                match &inner.kind {
                    TypeKind::Function {
                        receiver: Some(_), ..
                    } => concat(vec![prefix, text("("), self.ty(inner), text(")")]),
                    _ => concat(vec![prefix, self.ty(inner)]),
                }
            }
            TypeKind::Unit => text("()"),
            TypeKind::Star => text("*"),
            TypeKind::Function {
                is_compose,
                receiver,
                params,
                parameter_kinds,
                return_type,
            } => {
                let mut parts = Vec::new();
                if *is_compose {
                    parts.push(text("compose "));
                }
                if let Some(receiver) = receiver {
                    if receiver.mutable {
                        parts.push(text("mut "));
                    }
                    parts.push(self.ty(&receiver.ty));
                    parts.push(text("."));
                }
                parts.push(text("("));
                for (index, parameter) in params.iter().enumerate() {
                    if index > 0 {
                        parts.push(text(", "));
                    }
                    let kind = parameter_kinds.get(index).copied().unwrap_or_default();
                    parts.push(self.comments_before(parameter.span.start));
                    parts.push(text(kind.to_string()));
                    parts.push(self.ty(parameter));
                }
                parts.push(text(") -> "));
                parts.push(self.ty(return_type));
                concat(parts)
            }
        };
        concat(vec![leading, printed])
    }

    /// `<A, B>` after a type name or a callee.
    pub(crate) fn type_arguments(&mut self, arguments: &[Type]) -> Document {
        let mut parts = vec![text("<")];
        for (index, argument) in arguments.iter().enumerate() {
            if index > 0 {
                parts.push(text(", "));
            }
            parts.push(self.ty(argument));
        }
        parts.push(text(">"));
        concat(parts)
    }
}
