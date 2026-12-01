//! Pratt parser and recursive-descent AST generator for Prism.

use crate::error::ParseError;
use prism_ast::*;
use prism_lexer::{Lexer, Token, TokenKind};

mod classes;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Precedence {
    Lowest = 0,
    Assign = 1,     // =
    LogicalOr = 2,  // ||
    LogicalAnd = 3, // &&
    Equality = 4,   // ==, !=
    Comparison = 5, // <, <=, >, >=
    Membership = 6, // in, !in
    Elvis = 7,      // ?:
    Infix = 8,      // shl, shr, ushr, and, or, xor
    Range = 9,      // ..
    Sum = 10,       // +, -
    Product = 11,   // *, /, %
    Cast = 12,      // as, as?
    Prefix = 13,    // -, !, &, &mut
    Postfix = 14,   // ., ?.
    Call = 15,      // ()
}

/// The deepest nesting of expressions and types the parser accepts.
///
/// The limit bounds both the parser's own recursion and the height of every
/// tree it builds, so recursive passes over the AST (drop, clone, the type
/// checker) cannot overflow the stack either. Deeper source is rejected with
/// `E2002` instead of aborting the process.
pub const MAX_NESTING_DEPTH: usize = 256;

/// The error for `_`, a binding or a guard in a `when` without a subject (D2 of
/// `payload-patterns`).
/// The error for `is`, `!is` or `!in` at the top of a branch of a `when` without a subject
/// (D12 of `data-enum-sealed`).
const NO_SUBJECT_CONDITION: &str = "'is', '!is' and '!in' test the subject of a 'when': write 'when (x) { is T -> ... }', or the condition 'x is T'";

const NO_SUBJECT_PATTERN: &str =
 "A branch of a 'when' without a subject is a condition: '_', 'val' and 'var' bindings and 'if' guards need a subject (use '&&' to combine conditions)";

/// The error for a reference written as a function type's receiver (`&User.() -> Unit`).
const RECEIVER_REFERENCE: &str = "A function type's receiver cannot be a reference: write 'User.() -> Unit' for a shared receiver or 'mut User.() -> Unit' for a mutable one";

/// The arithmetic operator of a compound assignment token (`+=` is `Add`), if `kind` is one.
fn compound_operator(kind: &TokenKind) -> Option<BinaryOp> {
    match kind {
        TokenKind::PlusEqual => Some(BinaryOp::Add),
        TokenKind::MinusEqual => Some(BinaryOp::Sub),
        TokenKind::StarEqual => Some(BinaryOp::Mul),
        TokenKind::SlashEqual => Some(BinaryOp::Div),
        TokenKind::PercentEqual => Some(BinaryOp::Mod),
        _ => None,
    }
}

/// Whether `kind` is `=` or a compound assignment operator.
fn is_assignment_operator(kind: &TokenKind) -> bool {
    kind == &TokenKind::Eq || compound_operator(kind).is_some()
}

/// The use-site target of a file's annotations (`@file:JvmName("Utils")`).
const FILE_TARGET: &str = "file";

/// The message of a name of an import group that is not one file of its directory (D1 of
/// `grouped-imports`).
const GROUP_NAME_MESSAGE: &str = "each name of an import group is one file of its directory: write 'import /a/b/{c, d}' for files of one directory, and a line of its own for a file of another";

/// The visibility modifier `internal`, a word of the language only where a visibility modifier
/// may stand (D14 of `packages-and-imports`).
const INTERNAL: &str = "internal";

/// The name of the variable of `for ((a, b) in xs)`, which no source spells (D7 of
/// `data-enum-sealed`).
pub const DESTRUCTURED_LOOP_VARIABLE: &str = "destructured#loop";

/// The name of the `index`th parameter of a lambda when it is destructured, `{ (a, b) -> }`,
/// which no source spells (D7 of `data-enum-sealed`).
pub fn destructured_parameter(index: usize) -> String {
    format!("destructured#{}", index)
}

/// The destructuring declaration `val (entries) = variable` that the parser puts first in the
/// body of a loop or a lambda that destructures its variable or parameter.
fn destructuring_of(entries: &[DestructureEntry], variable: &str, span: Span) -> Statement {
    Statement::new(
        StatementKind::Destructure {
            is_var: false,
            entries: entries.to_vec(),
            initializer: Expr::new(ExprKind::Ident(variable.to_string()), span),
        },
        span,
    )
}

/// Where an annotation stands (D5 of `kotlin-spellings`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnnotationPlace {
    /// At the start of the file, `@file:Name`.
    File,
    /// Before a top-level declaration.
    Declaration,
    /// Before a struct field.
    Field,
    /// Before a parameter of a `fun`.
    Parameter,
    /// Before a type.
    Type,
    /// Before an expression, in prefix position.
    Expression,
    /// Before a local `val` or `var`.
    Local,
    /// Before a property's `get` or `set`.
    Accessor,
}

/// The declaration a type parameter list belongs to, which decides what its parameters may
/// write (D1 of `generic-classes`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TypeParameterPlace {
    /// A function's: a bound that is `Copy`, `Clone` or a type; no variance.
    Function,
    /// A struct's or an enum's: no bound, no variance.
    StructOrEnum,
    /// A class's or an interface's: a bound that is a type, and `out` or `in`.
    ClassOrInterface,
}

/// The error for a prefix `*` anywhere but at the start of an assignment target.
const DEREF_OUTSIDE_TARGET: &str = "A prefix '*' writes through a reference and is only allowed on the left of '=', as in '*r = v'; reads through references are implicit";

pub struct Parser {
    tokens: Vec<Token>,
    cursor: usize,
    /// Number of `parse_expr` / `parse_type` calls currently on the stack.
    depth: usize,
    /// Deepest tree level reached since the innermost open `parse_expr` or
    /// `parse_type` started; `peak - depth` is the height of what it parsed.
    peak: usize,
    /// Whether a line break ends an expression, innermost delimiter last:
    /// `false` inside `( )` and `[ ]`, `true` inside `{ }` and at the top level.
    newline_modes: Vec<bool>,
    /// Whether the parser is trying a call's type-argument list that it may rewind
    /// ([`Self::try_parse_call_type_arguments`]): a joined `>=` then never closes a list.
    speculating: bool,
    /// The tokens [`Self::split_token`] changed while speculating, with their original
    /// contents, so a rewind restores the stream exactly.
    split_log: Vec<(usize, Token)>,
    /// Every annotation taken so far, in source order ([`SourceFile::annotation_uses`]).
    annotation_uses: Vec<AnnotationUse>,
    /// How many bodies of classes, interfaces and object expressions enclose the cursor:
    /// `super` is a word inside one (D1 of `interfaces-and-inheritance`).
    class_body_depth: usize,
    /// Whether the function being parsed is a member, which may have no body: an abstract
    /// member.
    member_body_optional: bool,
}

/// A file's header ([`Parser::parse_header`]).
struct FileHeader {
    annotations: Vec<Annotation>,
    package: Option<PackageDecl>,
    imports: Vec<ImportDecl>,
}

impl Parser {
    pub fn new(mut tokens: Vec<Token>) -> Self {
        // Lookahead clamps to the last token, so the stream must end in Eof.
        if tokens.last().is_none_or(|t| t.kind != TokenKind::Eof) {
            let eof_span = tokens.last().map_or(Span::new(0, 0, 1, 1), |t| {
                let width = (t.span.end - t.span.start) as u32;
                Span::new(t.span.end, t.span.end, t.span.line, t.span.column + width)
            });
            tokens.push(Token::new(TokenKind::Eof, eof_span));
        }
        Self {
            tokens,
            cursor: 0,
            depth: 0,
            peak: 0,
            newline_modes: vec![true],
            speculating: false,
            split_log: Vec::new(),
            annotation_uses: Vec::new(),
            class_body_depth: 0,
            member_body_optional: false,
        }
    }

    pub fn from_source(source: &str) -> Self {
        let tokens = Lexer::new(source).tokenize_all();
        Self::new(tokens)
    }

    // --- Lookahead and Navigation ---

    fn peek(&self) -> &Token {
        &self.tokens[self.cursor.min(self.tokens.len() - 1)]
    }

    fn peek_kind(&self) -> &TokenKind {
        &self.peek().kind
    }

    fn peek_ahead(&self, n: usize) -> &TokenKind {
        let idx = (self.cursor + n).min(self.tokens.len() - 1);
        &self.tokens[idx].kind
    }

    fn is_eof(&self) -> bool {
        self.peek_kind() == &TokenKind::Eof
    }

    fn bump(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.cursor < self.tokens.len() - 1 {
            self.cursor += 1;
        }
        tok
    }

    fn expect(&mut self, expected: TokenKind) -> Result<Token, ParseError> {
        let current = self.peek();
        if current.kind == expected {
            Ok(self.bump())
        } else {
            Err(ParseError::new(
                format!("Expected '{}', found '{}'", expected, current.kind),
                current.span,
            ))
        }
    }

    fn expect_ident(&mut self) -> Result<(String, Span), ParseError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Ident(s) => {
                self.bump();
                Ok((s, tok.span))
            }
            TokenKind::Compose => {
                self.bump();
                Ok(("compose".to_string(), tok.span))
            }
            _ => Err(ParseError::new(
                format!("Expected identifier, found '{}'", tok.kind),
                tok.span,
            )),
        }
    }

    /// Consumes the first character of the current two-character token as a
    /// `first` token and leaves the rest as a `rest` token, for operators the
    /// lexer joined where the grammar needs them apart (`Heap<Int>= x`, `&&x`).
    fn split_token(&mut self, first: TokenKind, rest: TokenKind) -> Token {
        if self.speculating {
            self.split_log
                .push((self.cursor, self.tokens[self.cursor].clone()));
        }
        let tok = &mut self.tokens[self.cursor];
        let span = tok.span;
        let head = Token::with_newline(
            first,
            Span::new(span.start, span.start + 1, span.line, span.column),
            tok.is_preceded_by_newline,
        );
        tok.kind = rest;
        tok.span = Span::new(span.start + 1, span.end, span.line, span.column + 1);
        tok.is_preceded_by_newline = false;
        head
    }

    /// Whether the current token closes a generic argument list (`>`, or the
    /// `>` of a `>=` that the lexer joined).
    fn at_closing_angle(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Gt | TokenKind::GtEq)
    }

    fn expect_closing_angle(&mut self) -> Result<Token, ParseError> {
        // A call's type-argument list closed by the `>` of `>=` is a comparison instead
        // (`a < b >= c`), so speculation never splits it.
        if self.peek_kind() == &TokenKind::GtEq && !self.speculating {
            Ok(self.split_token(TokenKind::Gt, TokenKind::Eq))
        } else {
            self.expect(TokenKind::Gt)
        }
    }

    /// Consumes a prefix `&`, splitting `&&` into two borrows, or a prefix `!`, splitting a
    /// `!is` that starts an operand into the negation and the name `is`.
    fn bump_amp(&mut self) -> Token {
        match self.peek_kind() {
            TokenKind::AmpAmp => self.split_token(TokenKind::Amp, TokenKind::Amp),
            TokenKind::NotIs => {
                self.split_token(TokenKind::Bang, TokenKind::Ident("is".to_string()))
            }
            _ => self.bump(),
        }
    }

    // --- Newline Significance ---

    /// Whether the current token starts a new line in a context where line
    /// breaks end an expression (outside parentheses and brackets).
    fn at_line_break(&self) -> bool {
        self.peek().is_preceded_by_newline && self.newline_modes.last() != Some(&false)
    }

    /// Whether the current token is `=` or a compound assignment operator on the same line.
    fn at_assignment_operator(&self) -> bool {
        is_assignment_operator(self.peek_kind()) && !self.at_line_break()
    }

    /// Runs `f` with line breaks significant (`{ }`) or insignificant (`( )`, `[ ]`).
    fn with_newlines<T>(
        &mut self,
        significant: bool,
        f: impl FnOnce(&mut Self) -> Result<T, ParseError>,
    ) -> Result<T, ParseError> {
        self.newline_modes.push(significant);
        let result = f(self);
        self.newline_modes.pop();
        result
    }

    /// Reports a missing separator unless the current token is `}`, the end of
    /// the file, or on a new line; `what` names the items and `separators` the
    /// accepted separators, for the message.
    fn expect_separated(&self, what: &str, separators: &str) -> Result<(), ParseError> {
        if matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof)
            || self.peek().is_preceded_by_newline
        {
            Ok(())
        } else {
            Err(ParseError::new(
                format!(
                    "Expected {} between {}, found '{}'",
                    separators,
                    what,
                    self.peek_kind()
                ),
                self.peek().span,
            ))
        }
    }

    // --- Source File Parsing ---

    pub fn parse_source_file(&mut self) -> Result<SourceFile, ParseError> {
        self.parse_source_file_inner()
            .map_err(|err| self.surface_lexer_error(err))
    }

    /// The parser never consumes a lexer `Error` token, so a syntax error
    /// raised while one is current is caused by it: report the lexer's own
    /// message and span instead of "unexpected token '<Error: ...>'".
    fn surface_lexer_error(&self, err: ParseError) -> ParseError {
        match self.peek_kind() {
            TokenKind::Error(message) if err.code == "E2001" => {
                ParseError::new(message.clone(), self.peek().span)
            }
            _ => err,
        }
    }

    /// The file's header: its `@file:` annotations, its package declaration and its imports.
    /// The cursor is left at the first declaration.
    fn parse_header(&mut self) -> Result<FileHeader, ParseError> {
        // 0. The file's annotations, `@file:Name(...)`, before everything else.
        let mut annotations = Vec::new();
        while matches!(self.peek_kind(), TokenKind::Annotation { target: Some(target), .. } if target == FILE_TARGET)
        {
            annotations.push(self.bump_annotation(AnnotationPlace::File)?);
        }

        // 1. Check optional package declaration (only at file top)
        let mut package = None;
        if self.peek_kind() == &TokenKind::Package && self.is_package_decl_ahead() {
            package = Some(self.parse_package_decl()?);
        }

        // 2. Parse imports
        let mut imports = Vec::new();
        while self.peek_kind() == &TokenKind::Import {
            self.parse_import_line(&mut imports)?;
        }
        Ok(FileHeader {
            annotations,
            package,
            imports,
        })
    }

    fn parse_source_file_inner(&mut self) -> Result<SourceFile, ParseError> {
        let start_span = self.peek().span;
        let mut declarations = Vec::new();

        let FileHeader {
            annotations,
            package,
            imports,
        } = self.parse_header()?;

        // 3. Parse declarations until EOF
        let package_name = package.as_ref().map(|package| package.path.join("."));
        while !self.is_eof() {
            let mut declaration = self.parse_declaration()?;
            // An object stands for its class and its hidden instance, and a data object has
            // its text and hash (D10 of `data-enum-sealed`).
            let instances = match &mut declaration {
                Declaration::Class(class) => {
                    class.add_data_object_members(package_name.as_deref());
                    class.object_instances()
                }
                _ => Vec::new(),
            };
            // An enum class stands for its type and the declarations it generates (D9 of
            // `data-enum-sealed`), which follow it.
            let generated = match &declaration {
                Declaration::Enum(enumeration) => enumeration
                    .class_form
                    .as_ref()
                    .map(|class| class.enum_class_declarations()),
                _ => None,
            };
            declarations.push(declaration);
            declarations.extend(generated.into_iter().flatten());
            declarations.extend(instances);
        }

        let end_span = self.peek().span;
        let full_span = start_span.merge(end_span);

        let mut file = SourceFile::new(package, imports, declarations, full_span);
        file.annotations = annotations;
        file.annotation_uses = std::mem::take(&mut self.annotation_uses);
        Ok(file)
    }

    fn is_package_decl_ahead(&self) -> bool {
        // package <ident> ... is a package decl.
        // package fun / package struct / package enum / package val is a package visibility modifier.
        // `package consuming fun T.name()`, `package inline fun ...`, `package operator fun ...`
        // are visibility modifiers followed by function modifiers: a package declaration never
        // continues with `fun` or another function modifier on its own line.
        let next_same_line =
            !self.tokens[(self.cursor + 2).min(self.tokens.len() - 1)].is_preceded_by_newline;
        let function_modifier = next_same_line
            && match self.peek_ahead(1) {
                TokenKind::Ident(name) if name == "consuming" => {
                    self.peek_ahead(2) == &TokenKind::Fun
                }
                TokenKind::Ident(name) if name == "inline" || name == "operator" => {
                    matches!(
                        self.peek_ahead(2),
                        TokenKind::Fun | TokenKind::Compose | TokenKind::Mut
                    ) || matches!(
                        self.peek_ahead(2),
                        TokenKind::Ident(word) if word == "consuming" || word == "operator" || word == "inline"
                    )
                }
                _ => false,
            };
        matches!(self.peek_ahead(1), TokenKind::Ident(_)) && !function_modifier
    }

    fn parse_package_decl(&mut self) -> Result<PackageDecl, ParseError> {
        let start_span = self.expect(TokenKind::Package)?.span;
        let mut path = Vec::new();

        let (first, mut end_span) = self.expect_ident()?;
        path.push(first);

        while self.peek_kind() == &TokenKind::Dot {
            self.bump(); // '.'
            let (part, s) = self.expect_ident()?;
            path.push(part);
            end_span = s;
        }

        Ok(PackageDecl {
            path,
            span: start_span.merge(end_span),
        })
    }

    /// One import line: a root-anchored or a sibling import, or a group of names of one
    /// directory (`import /a/{b, c}`, `import /{b, c}`, `import {b, c}`), pushed as one import
    /// per name in written order (D1 and D2 of `grouped-imports`).
    fn parse_import_line(&mut self, imports: &mut Vec<ImportDecl>) -> Result<(), ParseError> {
        let start_span = self.expect(TokenKind::Import)?.span;
        let mut is_root = false;
        let mut path = Vec::new();

        // Check if leading slash for root-anchored import: import /core/fmt
        if self.peek_kind() == &TokenKind::Slash {
            self.bump(); // '/'
            is_root = true;
        }
        // A group of the root's files (`import /{a, b}`) or of the importer's own directory
        // (`import {a, b}`).
        if self.peek_kind() == &TokenKind::LBrace {
            return self.parse_import_group(start_span, is_root, path, imports);
        }

        self.reject_relative_import_segment()?;
        self.reject_star_import()?;
        let (first, mut end_span) = self.expect_ident()?;
        path.push(first);

        // A root-anchored import is names separated by slashes (`/core/fmt`), and a sibling
        // import is one name (`doo`). A dot, or a slash in a sibling import, is where the
        // import stops naming a file: the rest is read for the message alone.
        let mut misplaced: Option<Span> = None;
        while self.peek_kind() == &TokenKind::Slash || self.peek_kind() == &TokenKind::Dot {
            if misplaced.is_none() && (!is_root || self.peek_kind() == &TokenKind::Dot) {
                misplaced = Some(self.peek().span);
            }
            self.bump();
            if self.peek_kind() == &TokenKind::LBrace {
                // A group of the directory read so far (`import /a/b/{c, d}`). There is no
                // sibling path with a `/`, so there is no group after one (D1 of
                // `grouped-imports`).
                if let Some(span) = misplaced {
                    return Err(ParseError::new(
                        "an import names a file: a group of another directory is written from the root, as in 'import /a/b/{c, d}', and a group of the files beside this one alone, as in 'import {c, d}'",
                        span,
                    ));
                }
                return self.parse_import_group(start_span, is_root, path, imports);
            }
            self.reject_relative_import_segment()?;
            self.reject_star_import()?;
            let (part, s) = self.expect_ident()?;
            path.push(part);
            end_span = s;
        }
        if self.peek_kind() == &TokenKind::DotDot {
            // `import a..b`: the lexer reads `..` as one token right after a segment.
            self.reject_relative_import_segment()?;
        }
        self.reject_import_alias(end_span)?;
        if let Some(span) = misplaced {
            return Err(ParseError::new(Self::dotted_import_message(&path), span));
        }

        imports.push(ImportDecl {
            is_root,
            path,
            span: start_span.merge(end_span),
            group: None,
        });
        Ok(())
    }

    /// `import a.b.C as D`: an import names a file, whose declarations keep their names. `as`
    /// is a name everywhere else, so only the one on the import's own line, the line of `end`,
    /// counts.
    fn reject_import_alias(&self, end: Span) -> Result<(), ParseError> {
        if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "as")
            && self.peek().span.line == end.line
        {
            return Err(ParseError::new(
                "an import takes no alias: it names a file, whose declarations are used under their own names",
                self.peek().span,
            ));
        }
        Ok(())
    }

    /// The braces of a grouped import line, at `{`, after `directory` (root-anchored when
    /// `is_root`): one import per name, each located at its name and recording the whole line
    /// (D1, D2 and D3 of `grouped-imports`).
    fn parse_import_group(
        &mut self,
        start_span: Span,
        is_root: bool,
        directory: Vec<String>,
        imports: &mut Vec<ImportDecl>,
    ) -> Result<(), ParseError> {
        self.expect(TokenKind::LBrace)?;
        let first = imports.len();
        while self.peek_kind() != &TokenKind::RBrace {
            self.reject_relative_import_segment()?;
            self.reject_star_import()?;
            if self.peek_kind() == &TokenKind::LBrace {
                return Err(ParseError::new(GROUP_NAME_MESSAGE, self.peek().span));
            }
            let (name, span) = self.expect_ident()?;
            let mut path = Vec::with_capacity(directory.len() + 1);
            path.extend(directory.iter().cloned());
            path.push(name);
            imports.push(ImportDecl {
                is_root,
                path,
                span,
                group: None,
            });
            match self.peek_kind() {
                TokenKind::Comma => {
                    self.bump();
                }
                TokenKind::RBrace => {}
                // `as` on the name's line is an alias; on another line it is a name missing its
                // comma, as any other name would be (below).
                TokenKind::Ident(word) if word == "as" && self.peek().span.line == span.line => {
                    self.reject_import_alias(span)?
                }
                TokenKind::Slash | TokenKind::Dot | TokenKind::DotDot | TokenKind::LBrace => {
                    return Err(ParseError::new(GROUP_NAME_MESSAGE, self.peek().span));
                }
                other => {
                    return Err(ParseError::new(
                        format!("expected ',' or '}}' in an import group, found '{}'", other),
                        self.peek().span,
                    ))
                }
            }
        }
        let close = self.expect(TokenKind::RBrace)?.span;
        if imports.len() == first {
            return Err(ParseError::new(
                "an import group names at least one file: write the names of its files between the braces, as in 'import /core/{fmt, io}'",
                close,
            ));
        }
        let next = self.peek();
        if !next.is_preceded_by_newline
            && matches!(
                next.kind,
                TokenKind::Slash | TokenKind::Dot | TokenKind::DotDot | TokenKind::LBrace
            )
        {
            return Err(ParseError::new(
                "an import group ends its import line: its names are files of the directory written before the braces",
                next.span,
            ));
        }
        self.reject_import_alias(close)?;
        let line = start_span.merge(close);
        for import in &mut imports[first..] {
            import.group = Some(line);
        }
        Ok(())
    }

    /// The message of an import whose path is not a file's (`import shop.models.Order`, as a
    /// Kotlin file writes it, or `import shop/models`): what names a file. A last segment that
    /// starts with a capital is a declaration by Kotlin's convention, so the file is what
    /// comes before it.
    fn dotted_import_message(path: &[String]) -> String {
        let names_declaration = path
            .last()
            .and_then(|name| name.chars().next())
            .is_some_and(char::is_uppercase);
        let file = match names_declaration && path.len() > 1 {
            true => &path[..path.len() - 1],
            false => path,
        };
        format!(
            "an import names a file, not a declaration or a package: write 'import /{}' for the file '{}.prism' under the workspace root, or 'import {}' for a file beside this one",
            file.join("/"),
            file.join("/"),
            file.last().map(String::as_str).unwrap_or_default()
        )
    }

    /// Rejects a `*` where an import path segment is expected (`import a.b.*`): an import names
    /// one file, never the files of a directory or the declarations of a package.
    fn reject_star_import(&self) -> Result<(), ParseError> {
        if self.peek_kind() != &TokenKind::Star {
            return Ok(());
        }
        Err(ParseError::new(
            "an import names one file: there is no star import; import each file, as in 'import /core/fmt'",
            self.peek().span,
        ))
    }

    /// Rejects a `.` or `..` segment where an import path segment is expected. Import paths
    /// consist of identifiers only; relative navigation is expressed with root-anchored imports.
    fn reject_relative_import_segment(&self) -> Result<(), ParseError> {
        let segment = match self.peek_kind() {
            TokenKind::Dot => ".",
            TokenKind::DotDot => "..",
            _ => return Ok(()),
        };
        Err(ParseError::new(
            format!(
                "import paths cannot contain '.' or '..' (found '{}'); use a root-anchored import such as 'import /core/fmt'",
                segment
            ),
            self.peek().span,
        ))
    }

    // --- Declarations ---

    pub fn parse_declaration(&mut self) -> Result<Declaration, ParseError> {
        // Annotations, before the context parameter and every modifier (D2 of
        // `compose-library-in-prism`). The declaration's span starts at the first one.
        let annotations = self.parse_annotations(AnnotationPlace::Declaration)?;
        let composable = Self::composable_annotation(&annotations)?;
        let mut declaration = self.parse_declaration_after_annotations()?;
        // `@Composable fun` is `compose fun` (D1 of `kotlin-spellings`): the annotation sets
        // the flag every later stage reads, and stays in the tree as the spelling written.
        if let Some(span) = composable {
            match &mut declaration {
                Declaration::Function(function) if function.is_compose => {
                    return Err(Self::composable_written_twice(span));
                }
                Declaration::Function(function) => function.is_compose = true,
                _ => return Err(Self::composable_marks_nothing(span)),
            }
        }
        if let Some(first) = annotations.first() {
            let start = first.span;
            match &mut declaration {
                Declaration::Function(f) => f.span = start.merge(f.span),
                Declaration::Struct(s) => s.span = start.merge(s.span),
                Declaration::Enum(e) => e.span = start.merge(e.span),
                Declaration::Var(v) => v.span = start.merge(v.span),
                Declaration::ExtensionProperty(p) => p.span = start.merge(p.span),
                Declaration::Class(c) => c.span = start.merge(c.span),
            }
        }
        *declaration.annotations_mut() = annotations;
        Ok(declaration)
    }

    /// The annotations at the cursor, each one token (D4 of `kotlin-spellings`), on the line
    /// of what they annotate or on lines of their own, checked for the place they stand at.
    fn parse_annotations(&mut self, place: AnnotationPlace) -> Result<Vec<Annotation>, ParseError> {
        let mut annotations = Vec::new();
        while matches!(self.peek_kind(), TokenKind::Annotation { .. }) {
            annotations.push(self.bump_annotation(place)?);
        }
        Ok(annotations)
    }

    /// Takes the annotation token at the cursor, which stands at `place` (D5 and D8 of
    /// `kotlin-spellings`). A `@file:` annotation stands at the start of its file only. The
    /// library's annotations keep the rule they always had: no argument, no use-site target,
    /// and before a top-level declaration or a struct field only.
    fn bump_annotation(&mut self, place: AnnotationPlace) -> Result<Annotation, ParseError> {
        let token = self.bump();
        let TokenKind::Annotation {
            target,
            name,
            arguments,
        } = token.kind
        else {
            unreachable!("the caller saw an annotation token");
        };
        let span = token.span;
        let in_file = target.as_deref() == Some(FILE_TARGET);
        if in_file != (place == AnnotationPlace::File) {
            return Err(ParseError::new(
                format!(
                    "A '@file:' annotation comes first in its file, before the package line and every declaration; '@file:{}' is written elsewhere",
                    name
                ),
                span,
            ));
        }
        if name == COMPOSABLE_ANNOTATION {
            if arguments.is_some() || target.is_some() {
                return Err(ParseError::new(
                    "The annotation '@Composable' takes no arguments and no use-site target; write '@Composable' alone",
                    span,
                ));
            }
            if !matches!(
                place,
                AnnotationPlace::Declaration
                    | AnnotationPlace::Type
                    | AnnotationPlace::Expression
                    | AnnotationPlace::Accessor
            ) {
                return Err(Self::composable_marks_nothing(span));
            }
        }
        if is_library_annotation(&name) {
            if arguments.is_some() || target.is_some() {
                return Err(ParseError::new(
                    format!(
                        "The annotation '@{}' takes no arguments and no use-site target; write '@{}' alone",
                        name, name
                    ),
                    span,
                ));
            }
            if !matches!(place, AnnotationPlace::Declaration | AnnotationPlace::Field) {
                return Err(ParseError::new(
                    format!(
                        "The annotation '@{}' is written only before a top-level declaration or a struct field, as in '@Keeper public struct Session(...)'",
                        name
                    ),
                    span,
                ));
            }
        }
        self.annotation_uses.push(AnnotationUse {
            name: name.clone(),
            span,
        });
        Ok(Annotation {
            target,
            name,
            arguments,
            span,
        })
    }

    /// The error for `@Composable` where it marks nothing (D1 of `kotlin-spellings`).
    fn composable_marks_nothing(span: Span) -> ParseError {
        ParseError::new(
            "The annotation '@Composable' marks a function ('@Composable fun'), a function type ('@Composable () -> Unit'), a lambda or the getter of a 'val' property; here it marks nothing",
            span,
        )
    }

    /// The `@Composable` among `annotations`, if one is written: its span. Written twice, it
    /// is an error, as the `compose` modifier is.
    fn composable_annotation(annotations: &[Annotation]) -> Result<Option<Span>, ParseError> {
        let mut written = annotations
            .iter()
            .filter(|annotation| annotation.name == COMPOSABLE_ANNOTATION);
        let first = written.next().map(|annotation| annotation.span);
        match written.next() {
            Some(second) => Err(ParseError::new(
                "'@Composable' is written once",
                second.span,
            )),
            None => Ok(first),
        }
    }

    /// The error for a function or a function type marked both `@Composable` and `compose`.
    fn composable_written_twice(span: Span) -> ParseError {
        ParseError::new(
            "'@Composable' and 'compose' mean the same; write '@Composable' alone",
            span,
        )
    }

    /// How many annotation tokens stand at the cursor.
    fn annotations_ahead(&self) -> usize {
        let mut count = 0;
        while matches!(self.peek_ahead(count), TokenKind::Annotation { .. })
            && self.cursor + count < self.tokens.len() - 1
        {
            count += 1;
        }
        count
    }

    fn parse_declaration_after_annotations(&mut self) -> Result<Declaration, ParseError> {
        // A context parameter, before every other modifier (D6 of `receiver-lambdas`).
        let context = self.parse_context_parameter()?;

        // Parse visibility: default is Private (single-file compilation unit invariant)
        let mut visibility = Visibility::Private;
        let mut start_span = self.peek().span;
        let unmarked = self.cursor;

        match self.peek_kind() {
            TokenKind::Public => {
                start_span = self.bump().span;
                visibility = Visibility::Public;
            }
            TokenKind::Package => {
                start_span = self.bump().span;
                visibility = Visibility::Package;
            }
            TokenKind::Private => {
                start_span = self.bump().span;
                visibility = Visibility::Private;
            }
            // `internal` (D14 of `packages-and-imports`): no declaration starts with a name,
            // so the word is the modifier here and a name everywhere else.
            TokenKind::Ident(word) if word == INTERNAL => {
                start_span = self.bump().span;
                visibility = Visibility::Internal;
            }
            _ => {}
        }
        if self.cursor != unmarked && self.at_visibility_modifier().is_some() {
            return Err(ParseError::new(
                "A declaration takes one visibility modifier: 'public', 'internal', 'package' or 'private'",
                self.peek().span,
            ));
        }
        if matches!(self.peek_kind(), TokenKind::Annotation { .. }) {
            return Err(ParseError::new(
                "Annotations come before the context parameter and every modifier, as in '@Composable private fun Row()'",
                self.peek().span,
            ));
        }
        if self.at_context_parameter() {
            return Err(ParseError::new(
                "A context parameter comes before every other modifier, as in 'context(scope: RowScope) public fun Modifier.weight()'",
                self.peek().span,
            ));
        }
        if let Some(context) = &context {
            start_span = context.span;
        }

        // A class (D1 of `classes`): `class` is the declaration word here, where no declaration
        // starts with a name, and a name everywhere else.
        if self.at_unsupported_class_modifier() {
            return Err(self
                .unsupported_class_modifier()
                .expect("an unsupported modifier is at the cursor"));
        }
        // An enum class (D9 of `data-enum-sealed`): `enum` before `class` and a name.
        if self.at_enum_class() {
            if let Some(context) = &context {
                return Err(ParseError::new(
                    "A context parameter applies to a function declaration, as in 'context(scope: RowScope) fun Modifier.weight()'",
                    context.span,
                ));
            }
            let visibility_written = self.cursor != unmarked;
            self.bump(); // `enum`
            let class = self.parse_class(
                visibility,
                visibility_written,
                Default::default(),
                None,
                true,
                start_span,
            )?;
            return Ok(Declaration::Enum(class.enum_type_declaration()));
        }
        let visibility_written = self.cursor != unmarked;
        let modifiers_start = self.peek().span;
        let modifiers = self.parse_declaration_modifiers()?;
        if self.at_unsupported_class_modifier() {
            return Err(self
                .unsupported_class_modifier()
                .expect("an unsupported modifier is at the cursor"));
        }
        if self.at_class_word() || self.at_interface_declaration() || !modifiers.is_empty() {
            if let Some(context) = &context {
                return Err(ParseError::new(
                    "A context parameter applies to a function declaration, as in 'context(scope: RowScope) fun Modifier.weight()'",
                    context.span,
                ));
            }
        }
        if self.at_interface_declaration() {
            if !modifiers.is_empty() && !(modifiers.is_sealed && modifiers.written().count() == 1) {
                return Err(ParseError::new(
                    "An interface is always open, and abstract: write 'interface Name' without 'open' or 'abstract'",
                    modifiers_start,
                ));
            }
            let mut interface =
                self.parse_interface(visibility, visibility_written, None, start_span)?;
            interface.modifiers = modifiers;
            return Ok(Declaration::Class(interface));
        }
        // An object declaration (D10 of `data-enum-sealed`): `object Name`, `data object Name`.
        if self.at_object_declaration() {
            if let Some(context) = &context {
                return Err(ParseError::new(
                    "A context parameter applies to a function declaration, as in 'context(scope: RowScope) fun Modifier.weight()'",
                    context.span,
                ));
            }
            let object = self.parse_object_declaration(
                visibility,
                visibility_written,
                modifiers,
                modifiers_start,
                None,
                start_span,
            )?;
            return Ok(Declaration::Class(object));
        }
        if self.at_class_word() {
            let class = self.parse_class(
                visibility,
                visibility_written,
                modifiers,
                None,
                false,
                start_span,
            )?;
            return Ok(Declaration::Class(class));
        }
        if modifiers.is_data {
            return Err(ParseError::new(
                "'data' marks a class or an object, as in 'data class Point(val x: Int)'",
                modifiers_start,
            ));
        }
        if modifiers.is_sealed {
            return Err(ParseError::new(
                "'sealed' marks a class or an interface, as in 'sealed interface State'",
                modifiers_start,
            ));
        }
        if !modifiers.is_empty() {
            return Err(ParseError::new(
                "'open' and 'abstract' mark a class at the top level, as in 'open class Base'; a function or a value has no subclass",
                modifiers_start,
            ));
        }

        // `const val` (D9 of `kotlin-spellings`): `const` after the visibility and directly
        // before a top-level `val`. No declaration starts with a name, so the word is the
        // modifier here and a name everywhere else.
        if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "const") {
            let const_span = self.bump().span;
            if context.is_some()
                || self.peek_kind() != &TokenKind::Val
                || self.at_extension_property()
            {
                return Err(ParseError::new(
                    "'const' marks a top-level 'val' that holds a constant, as in 'private const val Limit = 30'; it is written after the visibility and directly before 'val'",
                    const_span,
                ));
            }
            let mut constant = self.parse_top_level_var(visibility, start_span)?;
            constant.is_const = true;
            return Ok(Declaration::Var(constant));
        }

        // Library modifier (`external fun`, `intrinsic fun`, `intrinsic val`), after the
        // visibility and before everything else (D12 of `standard-library`). It is a modifier
        // only directly before `inline`, `operator`, `compose`, `mut`, `consuming`, `fun` or `val`,
        // so the words stay names everywhere else.
        let library = self.parse_library_modifier()?;

        // The `inline` (`shared-function-values` D4) and `operator` (`operator-conventions` D1)
        // modifiers, after the library modifier and before `compose` and the receiver mode.
        let (inline_span, operator) = self.parse_function_modifiers()?;
        if let (Some(modifier), Some(span)) = (library, inline_span) {
            if modifier.kind == LibraryKind::External {
                return Err(ParseError::new(
                    "An 'external' function cannot be 'inline'",
                    span,
                ));
            }
        }

        // Check compose modifier (`compose fun`)
        let mut is_compose = false;
        if self.peek_kind() == &TokenKind::Compose {
            self.bump();
            is_compose = true;
        }

        // Receiver mode modifier (`mut fun T.name()`, `consuming fun T.name()`), always last.
        let mut mode = None;
        // An identifier never starts a declaration, so `consuming` is read as the modifier even
        // when `fun` does not follow, for a better error.
        let at_consuming =
            matches!(self.peek_kind(), TokenKind::Ident(name) if name == "consuming");
        if self.peek_kind() == &TokenKind::Mut || at_consuming {
            let tok = self.bump();
            let receiver_mode = if tok.kind == TokenKind::Mut {
                ReceiverMode::Mutable
            } else {
                ReceiverMode::Consuming
            };
            if self.peek_kind() != &TokenKind::Fun {
                return Err(ParseError::new(
                    format!(
                        "Expected 'fun' after '{}'; modifiers go in the order visibility, 'compose', then 'mut' or 'consuming', as in 'public {} fun T.name()'",
                        receiver_mode.as_str(),
                        receiver_mode.as_str()
                    ),
                    self.peek().span,
                ));
            }
            mode = Some((receiver_mode, tok.span));
        }

        if let Some(context) = &context {
            if let Some(modifier) = library {
                return Err(ParseError::new(
                    format!(
                        "An {} declaration cannot have a context parameter; declare a function with a body",
                        modifier.kind.as_str()
                    ),
                    context.span,
                ));
            }
            if self.peek_kind() != &TokenKind::Fun {
                return Err(ParseError::new(
                    "A context parameter applies to a function declaration, as in 'context(scope: RowScope) fun Modifier.weight()'",
                    context.span,
                ));
            }
        }

        // An extension property with a getter (`val Int.dp: Dp get() = Dp(this)`, D5 of
        // `core-library-in-prism`): `val` or `var` followed by type parameters or a receiver.
        if library.is_none() && !is_compose && mode.is_none() && self.at_extension_property() {
            let property = self.parse_extension_property(visibility, None, start_span)?;
            return Ok(Declaration::ExtensionProperty(property));
        }
        if let Some(modifier) = library {
            if matches!(self.peek_kind(), TokenKind::Val | TokenKind::Var)
                && !is_compose
                && mode.is_none()
            {
                let property =
                    self.parse_extension_property(visibility, Some(modifier), start_span)?;
                return Ok(Declaration::ExtensionProperty(property));
            }
            // The compiler provides no struct: the library writes its types in Prism
            // (`library-state`).
            if self.peek_kind() == &TokenKind::Struct && !is_compose && mode.is_none() {
                return Err(ParseError::new(
                    format!(
                        "A struct is declared with fields: the compiler provides no '{} struct'",
                        modifier.kind.as_str()
                    ),
                    modifier.span,
                ));
            }
            if self.peek_kind() != &TokenKind::Fun {
                return Err(ParseError::new(
                    format!(
                        "Expected 'fun' after '{}'; modifiers go in the order visibility, 'external' or 'intrinsic', 'compose', then 'mut' or 'consuming', as in 'public {} fun f()'",
                        modifier.kind.as_str(),
                        modifier.kind.as_str()
                    ),
                    self.peek().span,
                ));
            }
        }

        match self.peek_kind() {
            TokenKind::Fun => {
                if let Some(span) = inline_span {
                    if self.at_interface_declaration() {
                        return Err(ParseError::new(
                            "'inline' marks a function ('inline fun'), not a 'fun interface'",
                            span,
                        ));
                    }
                }
                let mut func = self.parse_function(
                    visibility,
                    is_compose,
                    inline_span.is_some(),
                    mode,
                    library,
                    start_span,
                )?;
                func.is_operator = operator.is_some();
                if let Some(context) = &context {
                    Self::reject_context_type_parameters(context, &func.type_parameters)?;
                }
                func.context = context.map(Box::new);
                Ok(Declaration::Function(func))
            }
            TokenKind::Struct => {
                if is_compose {
                    return Err(ParseError::new(
                        "'compose' modifier is only valid on functions ('compose fun')",
                        start_span,
                    ));
                }
                let st = self.parse_struct(visibility, start_span)?;
                Ok(Declaration::Struct(st))
            }
            TokenKind::Enum => {
                if is_compose {
                    return Err(ParseError::new(
                        "'compose' modifier is only valid on functions ('compose fun')",
                        start_span,
                    ));
                }
                let en = self.parse_enum(visibility, start_span)?;
                Ok(Declaration::Enum(en))
            }
            TokenKind::Var => Err(ParseError::new(
                "Top-level 'var' is not allowed: top-level declarations are immutable; keep mutable state in locals and parameters, or in a state handle in UI code",
                self.peek().span,
            )),
            TokenKind::Val => {
                if is_compose {
                    return Err(ParseError::new(
                        "'compose' modifier is only valid on functions ('compose fun')",
                        start_span,
                    ));
                }
                let v = self.parse_top_level_var(visibility, start_span)?;
                Ok(Declaration::Var(v))
            }
            // Kotlin's type aliases wait for a packet of their own (`ROADMAP.md`).
            TokenKind::Ident(word)
                if word == "typealias" && matches!(self.peek_ahead(1), TokenKind::Ident(_)) =>
            {
                Err(ParseError::new(
                    "Type aliases are not supported yet: write the type they stand for",
                    self.peek().span,
                ))
            }
            _ => Err(ParseError::new(
                format!(
                    "Expected declaration (fun, struct, enum, val), found '{}'",
                    self.peek_kind()
                ),
                self.peek().span,
            )),
        }
    }

    /// A function declaration from `fun` on. `mode` is the receiver modifier read before `fun`
    /// (`mut` or `consuming`), with its span; it requires a receiver.
    fn parse_function(
        &mut self,
        visibility: Visibility,
        is_compose: bool,
        is_inline: bool,
        mode: Option<(ReceiverMode, Span)>,
        library: Option<LibraryModifier>,
        start_span: Span,
    ) -> Result<FunctionDecl, ParseError> {
        self.expect(TokenKind::Fun)?;
        // Generic type parameters go between `fun` and the name or receiver: `fun <T> id()`.
        let type_parameters = if self.peek_kind() == &TokenKind::Lt {
            self.parse_type_parameter_list(TypeParameterPlace::Function)?
        } else {
            Vec::new()
        };
        self.reject_unsupported_receiver_start()?;
        let (first_name, first_span) = self.expect_ident()?;

        // A receiver's type arguments (`fun <T> Box<T>.get()`), or type parameters written
        // after the name in the old placement (`fun id<T>()`).
        let mut receiver_arguments = Vec::new();
        let mut receiver_end = first_span;
        if self.peek_kind() == &TokenKind::Lt {
            let lt_span = self.peek().span;
            match self.try_parse_receiver_type_arguments() {
                Some((arguments, end)) => {
                    receiver_arguments = arguments;
                    receiver_end = end;
                }
                None => return Err(Self::type_parameters_after_name(lt_span)),
            }
        }

        // Extension receiver: `fun User.greet()`.
        let mut receiver = None;
        let name = if self.peek_kind() == &TokenKind::Dot {
            let receiver_span = first_span.merge(receiver_end);
            // Calls look through boxes and shares alike (D2 of `shared-references`).
            if matches!(first_name.as_str(), "Heap" | "Rc") && !receiver_arguments.is_empty() {
                return Err(ParseError::new(
                    format!(
                        "An extension receiver cannot be a '{0}<...>': calls look through '{0}', so declare the extension on its contents, as in 'fun User.size()'",
                        first_name
                    ),
                    receiver_span,
                ));
            }
            if type_parameters.iter().any(|p| p.name == first_name) {
                return Err(ParseError::new(
                    format!(
                        "A bare type parameter cannot be a receiver: '{}' is a type parameter of this function; declare the extension on a named type, as in 'fun <T> Box<T>.get()'",
                        first_name
                    ),
                    receiver_span,
                ));
            }
            self.bump(); // '.'
            let (name, name_span) = self.expect_ident()?;
            if self.peek_kind() == &TokenKind::Dot {
                return Err(ParseError::new(
                    "Type names are not qualified: an extension receiver is a single type name, as in 'fun User.greet()'",
                    first_span.merge(name_span),
                ));
            }
            if self.peek_kind() == &TokenKind::Lt {
                return Err(Self::type_parameters_after_name(self.peek().span));
            }
            let ty = if receiver_arguments.is_empty() {
                Type::named(first_name, receiver_span)
            } else {
                Type::generic(first_name, receiver_arguments, receiver_span)
            };
            receiver = Some(Box::new(Receiver {
                ty,
                mode: mode.map_or(ReceiverMode::Shared, |(mode, _)| mode),
                span: mode.map_or(receiver_span, |(_, span)| span.merge(receiver_span)),
            }));
            name
        } else if matches!(
            self.peek_kind(),
            TokenKind::Question | TokenKind::QuestionDot
        ) {
            return Err(ParseError::new(
                format!(
                    "An extension receiver cannot be nullable; declare it on '{}' and call it with '?.'",
                    first_name
                ),
                first_span.merge(self.peek().span),
            ));
        } else {
            if !receiver_arguments.is_empty() {
                return Err(Self::type_parameters_after_name(first_span));
            }
            if let Some((mode, span)) = mode {
                return Err(ParseError::new(
                    format!(
                        "'{}' modifies the receiver of an extension function ('{} fun T.name()'); '{}' has no receiver",
                        mode.as_str(),
                        mode.as_str(),
                        first_name
                    ),
                    span,
                ));
            }
            first_name
        };

        // Parameters: (a: Int, b: Double = 0.0)
        self.expect(TokenKind::LParen)?;
        let params = self.with_newlines(false, |parser| parser.parse_params(is_inline))?;
        let rparen_span = self.expect(TokenKind::RParen)?.span;

        // Return type: : ReturnType
        let mut return_type = None;
        if self.peek_kind() == &TokenKind::Colon {
            self.bump();
            return_type = Some(self.parse_type()?);
        }

        // Body: `= expr` or `{ ... }`, or none for a library declaration (D12 of
        // `standard-library`).
        let mut body = None;
        let mut end_span = return_type.as_ref().map_or(rparen_span, |t| t.span);

        let has_body = matches!(self.peek_kind(), TokenKind::Eq | TokenKind::LBrace);
        match library {
            Some(modifier) if has_body => {
                return Err(ParseError::new(
                    format!(
                        "An {} declaration has no body: the {} it declares",
                        modifier.kind.as_str(),
                        match modifier.kind {
                            LibraryKind::Intrinsic => "compiler provides what",
                            LibraryKind::External => "runtime provides the function",
                        }
                    ),
                    self.peek().span,
                ));
            }
            None if !has_body && !self.member_body_optional => {
                return Err(ParseError::new(
                    format!(
                        "A function needs a body: write '= expression' or '{{ ... }}' after the signature of '{}'",
                        name
                    ),
                    end_span,
                ));
            }
            _ => {}
        }

        if self.peek_kind() == &TokenKind::Eq {
            self.bump(); // '='
            let expr = self.parse_expr(Precedence::Lowest)?;
            end_span = expr.span;
            body = Some(FunctionBody::Expr(expr));
        } else if self.peek_kind() == &TokenKind::LBrace {
            let block = self.parse_block_expr()?;
            end_span = block.span;
            body = Some(FunctionBody::Block(block));
        }

        Ok(FunctionDecl {
            annotations: Vec::new(),
            context: None,
            visibility,
            is_compose,
            is_inline,
            is_operator: false,
            receiver,
            name,
            type_parameters,
            params,
            return_type,
            body,
            library,
            span: start_span.merge(end_span),
        })
    }

    /// The `inline` (`shared-function-values` D4) and `operator` (`operator-conventions` D1)
    /// modifiers at the cursor, in either order, each at most once, before `compose`, `mut`,
    /// `consuming` or `fun`.
    pub(super) fn parse_function_modifiers(
        &mut self,
    ) -> Result<(Option<Span>, Option<Span>), ParseError> {
        let mut inline_span: Option<Span> = None;
        let mut operator_span: Option<Span> = None;
        loop {
            match self.peek_kind() {
                TokenKind::Ident(word) if word == "inline" => {
                    let span = self.bump().span;
                    if inline_span.is_some() {
                        return Err(ParseError::new("'inline' is written once", span));
                    }
                    inline_span = Some(span);
                }
                TokenKind::Ident(word) if word == "operator" => {
                    let span = self.bump().span;
                    if operator_span.is_some() {
                        return Err(ParseError::new("'operator' is written once", span));
                    }
                    operator_span = Some(span);
                }
                _ => break,
            }
        }
        if inline_span.is_none() && operator_span.is_none() {
            return Ok((None, None));
        }
        let in_order = match self.peek_kind() {
            TokenKind::Fun | TokenKind::Compose | TokenKind::Mut => true,
            TokenKind::Ident(word) => word == "consuming",
            _ => false,
        };
        if !in_order {
            if let Some(span) = operator_span {
                return Err(ParseError::new(
                    "'operator' is written once, after the visibility and 'external' or 'intrinsic' and before 'compose', 'mut', 'consuming' and 'fun', as in 'public operator mut fun Bag.get(index: Int): &mut Item'",
                    span,
                ));
            }
            if let Some(span) = inline_span {
                return Err(ParseError::new(
                    "'inline' marks a function ('inline fun'), written after the visibility and before 'operator', 'compose', 'mut', 'consuming' and 'fun'",
                    span,
                ));
            }
        }
        Ok((inline_span, operator_span))
    }

    /// Whether the next tokens are `context(`, the start of a context parameter: `context` is a
    /// modifier only there, at a top-level declaration's start, and a name everywhere else.
    fn at_context_parameter(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Ident(word) if word == "context")
            && self.peek_ahead(1) == &TokenKind::LParen
    }

    /// Reads a context parameter `context(name: Type)` at a declaration's start (D6 of
    /// `receiver-lambdas`). The type follows the rules of an extension receiver.
    fn parse_context_parameter(&mut self) -> Result<Option<ContextParameter>, ParseError> {
        if !self.at_context_parameter() {
            return Ok(None);
        }
        let start = self.bump().span; // 'context'
        self.bump(); // '('
        if self.peek_kind() == &TokenKind::RParen {
            return Err(ParseError::new(
                "A context parameter needs a name and a type, as in 'context(scope: RowScope)'",
                start.merge(self.peek().span),
            ));
        }
        if self.at_vararg_modifier() {
            return Err(Self::vararg_misplaced(
                "a context parameter",
                self.peek().span,
            ));
        }
        if let Some(modifier) = self.at_inline_param_modifier() {
            return Err(Self::inline_param_modifier_misplaced(
                modifier,
                self.peek().span,
            ));
        }
        let name_token = self.peek().clone();
        let TokenKind::Ident(name) = name_token.kind else {
            return Err(ParseError::new(
                "A context parameter needs a name and a type, as in 'context(scope: RowScope)'",
                name_token.span,
            ));
        };
        if self.peek_ahead(1) != &TokenKind::Colon {
            return Err(ParseError::new(
                format!(
                    "A context parameter needs a name and a type, as in 'context(scope: {})'",
                    name
                ),
                name_token.span,
            ));
        }
        self.bump(); // name
        self.bump(); // ':'
        let ty = self.parse_type()?;
        let message = match &ty.kind {
            TypeKind::Named { name, type_args } if name == "Heap" && !type_args.is_empty() => {
                Some("A context parameter's type cannot be a 'Heap<...>'; use its contents' type")
            }
            TypeKind::Named { name, type_args } if name == "Rc" && !type_args.is_empty() => {
                Some("A context parameter's type cannot be an 'Rc<...>'; use its contents' type")
            }
            TypeKind::Named { .. } => None,
            TypeKind::Nullable(_) => Some("A context parameter's type cannot be nullable"),
            TypeKind::Reference { .. } => Some(
                "A context parameter's type cannot be a reference: the context is always passed as a shared borrow",
            ),
            TypeKind::Unit | TypeKind::Function { .. } | TypeKind::Star => Some(
                "A context parameter's type must be a single type name, not a parenthesized or function type",
            ),
        };
        if let Some(message) = message {
            return Err(ParseError::new(message, ty.span));
        }
        if self.peek_kind() == &TokenKind::Comma {
            return Err(ParseError::new(
                "A declaration takes one context parameter",
                self.peek().span,
            ));
        }
        let end = self.expect(TokenKind::RParen)?.span;
        Ok(Some(ContextParameter {
            name,
            ty,
            span: start.merge(end),
        }))
    }

    /// Rejects a context type mentioning the declaration's own type parameters
    /// (`context(s: Box<T>) fun <T> k()`): the context is found by its type alone.
    fn reject_context_type_parameters(
        context: &ContextParameter,
        type_parameters: &[TypeParameter],
    ) -> Result<(), ParseError> {
        fn mentions(ty: &Type, type_parameters: &[TypeParameter]) -> Option<String> {
            match &ty.kind {
                TypeKind::Named { name, type_args } => {
                    if type_args.is_empty() && type_parameters.iter().any(|p| &p.name == name) {
                        return Some(name.clone());
                    }
                    type_args.iter().find_map(|a| mentions(a, type_parameters))
                }
                TypeKind::Nullable(inner) | TypeKind::Reference { inner, .. } => {
                    mentions(inner, type_parameters)
                }
                TypeKind::Unit | TypeKind::Star => None,
                TypeKind::Function {
                    receiver,
                    params,
                    return_type,
                    ..
                } => receiver
                    .as_ref()
                    .and_then(|r| mentions(&r.ty, type_parameters))
                    .or_else(|| params.iter().find_map(|p| mentions(p, type_parameters)))
                    .or_else(|| mentions(return_type, type_parameters)),
            }
        }
        match mentions(&context.ty, type_parameters) {
            Some(name) => Err(ParseError::new(
                format!(
                    "A context parameter's type cannot mention the declaration's type parameter '{}': the context is found by its type alone",
                    name
                ),
                context.ty.span,
            )),
            None => Ok(()),
        }
    }

    /// Reads an `external` or `intrinsic` modifier: the word directly before `compose`, `mut`,
    /// `consuming`, `fun` or `val`. Two library modifiers in a row are rejected.
    fn parse_library_modifier(&mut self) -> Result<Option<LibraryModifier>, ParseError> {
        let kind = match self.peek_kind() {
            TokenKind::Ident(word) if word == "external" => LibraryKind::External,
            TokenKind::Ident(word) if word == "intrinsic" => LibraryKind::Intrinsic,
            _ => return Ok(None),
        };
        let follows_modifier = |kind: &TokenKind| match kind {
            TokenKind::Compose
            | TokenKind::Mut
            | TokenKind::Fun
            | TokenKind::Val
            | TokenKind::Var
            | TokenKind::Struct => true,
            TokenKind::Ident(word) => word == "consuming" || word == "operator" || word == "inline",
            _ => false,
        };
        let next = self.peek_ahead(1).clone();
        if let TokenKind::Ident(word) = &next {
            if word == "external" || word == "intrinsic" {
                return Err(ParseError::new(
                    "A declaration takes one of 'external' and 'intrinsic', once",
                    self.tokens[(self.cursor + 1).min(self.tokens.len() - 1)].span,
                ));
            }
        }
        if !follows_modifier(&next) {
            return Ok(None);
        }
        let span = self.bump().span;
        Ok(Some(LibraryModifier { kind, span }))
    }

    /// Whether the cursor is at `val` or `var` starting an extension property: followed by a
    /// type parameter list, or by a name and then `.` or a type argument list.
    fn at_extension_property(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Val | TokenKind::Var)
            && match self.peek_ahead(1) {
                TokenKind::Lt => true,
                TokenKind::Ident(_) => matches!(self.peek_ahead(2), TokenKind::Dot | TokenKind::Lt),
                _ => false,
            }
    }

    /// An extension property from `val` or `var` on: `val <T> List<T>.size: Int`. An
    /// `intrinsic` one (`library`) has no initializer and no getter (D6 of `standard-library`),
    /// and `var` declares a writable one (D4 of `state-handles`). Any other one has a getter
    /// after its type, on the same line or the next, `get() = expression` or `get() { ... }`,
    /// where `get` is a keyword at that position only (D5 of `core-library-in-prism`), and a
    /// `var` one a setter after its getter, `set(value) { ... }` or `set(value) = expression`,
    /// `set` a keyword there only (D1 of `writable-extension-properties`). Every type parameter
    /// must occur in the receiver type, so a read solves them from the receiver alone.
    fn parse_extension_property(
        &mut self,
        visibility: Visibility,
        library: Option<LibraryModifier>,
        start_span: Span,
    ) -> Result<ExtensionPropertyDecl, ParseError> {
        let keyword = self.bump();
        let writable = keyword.kind == TokenKind::Var;
        if let Some(LibraryModifier {
            kind: LibraryKind::External,
            span,
        }) = library
        {
            return Err(ParseError::new(
                "An external declaration is a function: 'external fun name(...)'; properties are 'intrinsic val'",
                span,
            ));
        }
        let what = if library.is_some() {
            "an intrinsic property"
        } else {
            "an extension property"
        };
        let type_parameters = if self.peek_kind() == &TokenKind::Lt {
            self.parse_type_parameter_list(TypeParameterPlace::Function)?
        } else {
            Vec::new()
        };
        let (receiver_name, receiver_span) = self.expect_ident()?;
        let mut receiver_arguments = Vec::new();
        let mut receiver_end = receiver_span;
        if self.peek_kind() == &TokenKind::Lt {
            let lt_span = self.peek().span;
            match self.try_parse_receiver_type_arguments() {
                Some((arguments, end)) => {
                    receiver_arguments = arguments;
                    receiver_end = end;
                }
                None => {
                    return Err(ParseError::new(
                        format!(
                            "Expected '.' and the property name after the receiver type of {}",
                            what
                        ),
                        lt_span,
                    ))
                }
            }
        }
        if self.peek_kind() != &TokenKind::Dot {
            return Err(ParseError::new(
                format!(
                    "{} has a receiver, as in '{}'",
                    capitalized(what),
                    if library.is_some() {
                        "intrinsic val String.length: Int"
                    } else {
                        "val Int.twice: Int get() = this * 2"
                    }
                ),
                self.peek().span,
            ));
        }
        let receiver_span = receiver_span.merge(receiver_end);
        // A property's receiver follows an extension function's rules: reads look through
        // `Heap` layers, and a bare type parameter would make every lookup generic.
        if matches!(receiver_name.as_str(), "Heap" | "Rc") && !receiver_arguments.is_empty() {
            return Err(ParseError::new(
                format!(
                    "An extension property's receiver cannot be a '{0}<...>': reads look through '{0}', so declare the property on its contents, as in 'val User.size: Int get() = ...'",
                    receiver_name
                ),
                receiver_span,
            ));
        }
        if type_parameters.iter().any(|p| p.name == receiver_name) {
            return Err(ParseError::new(
                format!(
                    "A bare type parameter cannot be a receiver: '{}' is a type parameter of this property; declare the property on a named type, as in 'val <T> Box<T>.first: &T get() = &a'",
                    receiver_name
                ),
                receiver_span,
            ));
        }
        let receiver = if receiver_arguments.is_empty() {
            Type::named(receiver_name, receiver_span)
        } else {
            Type::generic(receiver_name, receiver_arguments, receiver_span)
        };
        self.bump(); // '.'
        let (name, name_span) = self.expect_ident()?;
        if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "by")
            && !self.peek().is_preceded_by_newline
        {
            return Err(ParseError::new(
                "Delegated extension properties ('by') are not supported yet",
                self.peek().span,
            ));
        }
        if self.peek_kind() != &TokenKind::Colon {
            return Err(ParseError::new(
                format!(
                    "Expected ':' and the type of '{}': {} always declares its type",
                    name, what
                ),
                self.peek().span,
            ));
        }
        self.bump(); // ':'
        let ty = self.parse_type()?;
        // Kotlin's rule: a read solves the type parameters from its receiver alone.
        if let Some(parameter) = type_parameters
            .iter()
            .find(|p| !type_mentions(&receiver, &p.name))
        {
            return Err(ParseError::new(
                format!(
                    "The type parameter '{}' does not occur in the receiver type '{}': a property's type parameters are solved from its receiver",
                    parameter.name, receiver
                ),
                parameter.span,
            ));
        }
        // A setter takes a value to store, which a `&mut` reference could not be (D2 of
        // `writable-extension-properties`).
        if writable && library.is_none() {
            if let prism_ast::types::TypeKind::Reference { mutable: true, .. } = &ty.kind {
                return Err(ParseError::new(
                    format!(
                        "A 'var' extension property cannot have the type '{}': its setter takes a value to store, so declare it 'val', or give it the type '&{}' with a setter taking the new value",
                        ty,
                        match &ty.kind {
                            prism_ast::types::TypeKind::Reference { inner, .. } => inner.to_string(),
                            _ => unreachable!(),
                        }
                    ),
                    ty.span,
                ));
            }
        }
        // A getter's annotations stand before `get` (D5 of `kotlin-spellings`); annotation
        // tokens followed by anything else belong to the next declaration.
        let ahead = self.annotations_ahead();
        let at_getter = self.at_accessor_after(ahead, "get");
        // An intrinsic property is read-only: a writable property is written in Prism, with a
        // setter (`library-state`).
        if let (Some(modifier), true) = (library, writable) {
            return Err(ParseError::new(
                "An intrinsic property is read-only, 'intrinsic val': a writable property has a getter and a setter written in Prism",
                modifier.span,
            ));
        }
        if library.is_some() {
            if at_getter {
                return Err(ParseError::new(
                    "An intrinsic property has no getter: the compiler provides its value",
                    self.peek().span,
                ));
            }
            if matches!(self.peek_kind(), TokenKind::Eq | TokenKind::LBrace) {
                return Err(ParseError::new(
                    "An intrinsic property has no initializer: the compiler provides its value",
                    self.peek().span,
                ));
            }
            return Ok(ExtensionPropertyDecl {
                annotations: Vec::new(),
                visibility,
                library,
                type_parameters,
                receiver,
                name,
                ty: ty.clone(),
                writable,
                getter: None,
                setter: None,
                span: start_span.merge(ty.span),
            });
        }
        if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "by")
            && !self.peek().is_preceded_by_newline
        {
            return Err(ParseError::new(
                "Delegated extension properties ('by') are not supported yet",
                self.peek().span,
            ));
        }
        if self.peek_kind() == &TokenKind::Eq && !self.peek().is_preceded_by_newline {
            let eq_span = self.bump().span;
            let suggestion = match self.parse_expr(Precedence::Lowest) {
                Ok(value) => format!("get() = {}", value),
                Err(_) => "get() = ...".to_string(),
            };
            return Err(ParseError::new(
                format!(
                    "An extension property stores no value, so it has no initializer: compute its value in a getter, '{}'",
                    suggestion
                ),
                eq_span,
            ));
        }
        if !at_getter {
            return Err(ParseError::new(
                format!(
                    "The extension property '{}' needs a getter: an extension property has no stored value, so write 'get() = ...' after its type",
                    name
                ),
                name_span.merge(ty.span),
            ));
        }
        let getter_annotations = self.parse_annotations(AnnotationPlace::Accessor)?;
        // `@Composable get()`: reads of the property are composable calls (D7 of
        // `kotlin-spellings`). Only a `val` property may have one, as in Compose.
        let composable_getter = Self::composable_annotation(&getter_annotations)?;
        if let (Some(span), true) = (composable_getter, writable) {
            return Err(ParseError::new(
                format!(
                    "The getter of the 'var' property '{}' cannot be '@Composable': only a 'val' property has a composable getter",
                    name
                ),
                span,
            ));
        }
        let get_span = self.bump().span; // 'get'
        self.expect(TokenKind::LParen)?;
        self.expect(TokenKind::RParen)?;
        let (body, mut end_span) = self.parse_accessor_body("get()")?;
        // The setter of a `var` property follows its getter, on the same line or the next
        // (D1 of `writable-extension-properties`).
        let ahead = self.annotations_ahead();
        let setter = if self.at_accessor_after(ahead, "set") {
            let setter_annotations = self.parse_annotations(AnnotationPlace::Accessor)?;
            if let Some(span) = Self::composable_annotation(&setter_annotations)? {
                return Err(Self::composable_marks_nothing(span));
            }
            let set_span = self.peek().span;
            if !writable {
                return Err(ParseError::new(
                    format!(
                        "The property '{}' is declared 'val', so it has no setter: declare it 'var' to assign it",
                        name
                    ),
                    set_span,
                ));
            }
            self.bump(); // 'set'
            self.expect(TokenKind::LParen)?;
            let (parameter, parameter_span) = self.expect_ident()?;
            let parameter_type = if self.peek_kind() == &TokenKind::Colon {
                self.bump();
                Some(self.parse_type()?)
            } else {
                None
            };
            self.expect(TokenKind::RParen)?;
            let (body, body_end) = self.parse_accessor_body("set(...)")?;
            end_span = body_end;
            if self.at_accessor_after(self.annotations_ahead(), "set") {
                return Err(ParseError::new(
                    format!("The property '{}' already has a setter", name),
                    self.peek().span,
                ));
            }
            Some(Box::new(Setter {
                annotations: setter_annotations,
                parameter,
                parameter_span,
                parameter_type,
                body,
                span: set_span.merge(body_end),
            }))
        } else if writable {
            return Err(ParseError::new(
                format!(
                    "The 'var' property '{}' needs a setter after its getter: a 'var' property declares one, as in 'set(value) {{ ... }}'",
                    name
                ),
                name_span.merge(end_span),
            ));
        } else {
            None
        };
        Ok(ExtensionPropertyDecl {
            annotations: Vec::new(),
            visibility,
            library: None,
            type_parameters,
            receiver,
            name,
            ty,
            writable,
            getter: Some(Getter {
                annotations: getter_annotations,
                is_compose: composable_getter.is_some(),
                body,
                span: get_span,
            }),
            setter,
            span: start_span.merge(end_span),
        })
    }

    /// Whether the accessor `word` (`get` or `set`) followed by `(` stands `ahead` tokens
    /// after the cursor, past its annotations: a keyword at that position only.
    fn at_accessor_after(&self, ahead: usize, word: &str) -> bool {
        matches!(self.peek_ahead(ahead), TokenKind::Ident(name) if name == word)
            && self.peek_ahead(ahead + 1) == &TokenKind::LParen
    }

    /// The body of an accessor after `what` (`get()`): `= expression` or a block, with its
    /// span.
    fn parse_accessor_body(&mut self, what: &str) -> Result<(FunctionBody, Span), ParseError> {
        match self.peek_kind() {
            TokenKind::Eq => {
                self.bump();
                let expr = self.parse_expr(Precedence::Lowest)?;
                let span = expr.span;
                Ok((FunctionBody::Expr(expr), span))
            }
            TokenKind::LBrace => {
                let block = self.parse_block_expr()?;
                let span = block.span;
                Ok((FunctionBody::Block(block), span))
            }
            _ => Err(ParseError::new(
                format!("Expected '= expression' or '{{ ... }}' after '{}'", what),
                self.peek().span,
            )),
        }
    }

    /// Rejects a receiver that starts with `&` or `(`: a receiver is a single type name, and the
    /// receiver mode decides how it is borrowed.
    fn reject_unsupported_receiver_start(&self) -> Result<(), ParseError> {
        let message = match self.peek_kind() {
            TokenKind::Amp | TokenKind::AmpAmp => {
                "An extension receiver cannot be a reference: the receiver mode ('fun', 'mut fun', 'consuming fun') decides how the receiver is borrowed"
            }
            TokenKind::LParen => {
                "An extension receiver must be a single type name, not a parenthesized or function type"
            }
            _ => return Ok(()),
        };
        Err(ParseError::new(message, self.peek().span))
    }

    /// The error for type parameters written after a function's name (`fun id<T>()`).
    fn type_parameters_after_name(span: Span) -> ParseError {
        ParseError::new(
            "Type parameters go before the name, as in 'fun <T> id(...)', or before the receiver, as in 'fun <T> Box<T>.get()'",
            span,
        )
    }

    /// Reads the type arguments of a receiver (`Box<T>` in `fun <T> Box<T>.get()`) when they
    /// parse as types and a `.` follows them; otherwise rewinds and returns `None`. Returns the
    /// arguments and the span of the closing `>`.
    fn try_parse_receiver_type_arguments(&mut self) -> Option<(Vec<Type>, Span)> {
        let (arguments, end) = self.speculate(|parser| {
            let arguments = parser.parse_type_argument_list()?;
            let end = parser.tokens[parser.cursor - 1].span;
            if parser.peek_kind() == &TokenKind::Dot {
                Ok((arguments, end))
            } else {
                Err(ParseError::new("not a receiver", end))
            }
        })?;
        Some((arguments, end))
    }

    /// Whether the current token is `vararg` used as a modifier: followed by a parameter's name
    /// (D1 of `vararg`). Anywhere else `vararg` is a name.
    fn at_vararg_modifier(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Ident(word) if word == "vararg")
            && matches!(self.peek_ahead(1), TokenKind::Ident(_) | TokenKind::Compose)
    }

    /// Whether the current token is `noinline` or `crossinline` used as a parameter modifier:
    /// followed by a parameter's name, another modifier, or `val`/`var` (D4 of
    /// `shared-function-values`). Anywhere else (such as `noinline: Int`) it is a name.
    pub(super) fn at_inline_param_modifier(&self) -> Option<InlineModifier> {
        let modifier = match self.peek_kind() {
            TokenKind::Ident(word) if word == "noinline" => InlineModifier::Noinline,
            TokenKind::Ident(word) if word == "crossinline" => InlineModifier::Crossinline,
            _ => return None,
        };
        let followed = matches!(
            self.peek_ahead(1),
            TokenKind::Ident(_)
                | TokenKind::Compose
                | TokenKind::Val
                | TokenKind::Var
                | TokenKind::LParen
                | TokenKind::Mut
                | TokenKind::Amp
                | TokenKind::AmpAmp
                | TokenKind::Annotation { .. }
        );
        followed.then_some(modifier)
    }

    /// The error for `noinline` or `crossinline` outside an `inline fun`'s function parameters.
    pub(super) fn inline_param_modifier_misplaced(
        modifier: InlineModifier,
        span: Span,
    ) -> ParseError {
        let word = modifier.as_str().unwrap_or("noinline");
        ParseError::new(
            format!(
                "'{}' is only allowed on function parameters of an 'inline fun'",
                word
            ),
            span,
        )
    }

    /// The error for `vararg` where only a `fun` declaration's parameter may carry it.
    fn vararg_misplaced(place: &str, span: Span) -> ParseError {
        ParseError::new(
            format!(
                "'vararg' marks a parameter of a 'fun' declaration, not {}; take a 'List<T>' instead",
                place
            ),
            span,
        )
    }

    /// Function parameters up to (not including) the closing `)`.
    fn parse_params(&mut self, in_inline_function: bool) -> Result<Vec<Param>, ParseError> {
        let mut params: Vec<Param> = Vec::new();
        // Kept as the list grows: asking the list for each parameter made a declaration of
        // `n` parameters cost `n^2` (`compile_timing`'s `arguments-*` shapes).
        let mut has_vararg = false;
        while self.peek_kind() != &TokenKind::RParen && !self.is_eof() {
            let param = self.parse_param(has_vararg, in_inline_function)?;
            has_vararg |= param.is_vararg;
            params.push(param);
            if self.peek_kind() == &TokenKind::Comma {
                self.bump();
            } else {
                break;
            }
        }
        Ok(params)
    }

    /// One parameter of a parameter list: its annotations, an optional `noinline`/`crossinline`
    /// or `vararg`, its name, type and default value. `has_vararg` says that an earlier parameter
    /// of the list is a vararg; `in_inline_function` says whether the enclosing function is
    /// `inline`.
    fn parse_param(
        &mut self,
        has_vararg: bool,
        in_inline_function: bool,
    ) -> Result<Param, ParseError> {
        let annotations = self.parse_annotations(AnnotationPlace::Parameter)?;
        // `noinline`, `crossinline`, and `vararg` before a parameter's name are modifiers;
        // followed by `:` each is the parameter's own name.
        let mut vararg_span: Option<Span> = None;
        let mut inline_modifier = InlineModifier::None;
        let mut inline_modifier_span: Option<Span> = None;
        loop {
            if self.at_vararg_modifier() {
                let span = self.bump().span;
                if vararg_span.is_some() {
                    return Err(ParseError::new("'vararg' is written once", span));
                }
                if let Some(word) = inline_modifier.as_str() {
                    return Err(ParseError::new(
                        format!("A 'vararg' parameter cannot be '{}'", word),
                        inline_modifier_span.unwrap_or(span),
                    ));
                }
                vararg_span = Some(span);
            } else if let Some(modifier) = self.at_inline_param_modifier() {
                let span = self.bump().span;
                let word = modifier.as_str().unwrap_or("noinline");
                if vararg_span.is_some() {
                    return Err(ParseError::new(
                        format!("A 'vararg' parameter cannot be '{}'", word),
                        span,
                    ));
                }
                if let Some(previous) = inline_modifier.as_str() {
                    let message = if previous == word {
                        format!("'{}' is written once", word)
                    } else {
                        format!("'{}' and '{}' cannot be combined", previous, word)
                    };
                    return Err(ParseError::new(message, span));
                }
                if !in_inline_function {
                    return Err(Self::inline_param_modifier_misplaced(modifier, span));
                }
                inline_modifier = modifier;
                inline_modifier_span = Some(span);
            } else {
                break;
            }
        }
        let (param_name, name_span) = self.expect_ident()?;
        let p_span = annotations
            .first()
            .map(|annotation| annotation.span)
            .or(vararg_span)
            .or(inline_modifier_span)
            .unwrap_or(name_span);
        if let Some(span) = vararg_span {
            if has_vararg {
                return Err(ParseError::new(
                    "A function has at most one vararg parameter; pass the other values as a list",
                    span,
                ));
            }
        }
        if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "by") {
            return Err(ParseError::new(
                "A parameter cannot have a delegate ('by'): declare a delegated property in the class body instead",
                self.peek().span,
            ));
        }
        self.expect(TokenKind::Colon)?;
        if let (Some(_), Some(_)) = (vararg_span, self.parameter_modifier_before_type()) {
            return Err(ParseError::new(
                "A vararg parameter cannot be 'escaping': it is a list the callee owns, whose function-typed elements are stored values",
                self.peek().span,
            ));
        }
        let (kind, ty) = self.parse_parameter_type()?;
        if let Some(span) = inline_modifier_span {
            let is_function_type = match &ty.kind {
                TypeKind::Function { .. } => true,
                TypeKind::Nullable(inner) => matches!(inner.kind, TypeKind::Function { .. }),
                _ => false,
            };
            if !is_function_type {
                let word = inline_modifier.as_str().unwrap_or("noinline");
                return Err(ParseError::new(
                    format!(
                        "'{}' is only allowed on parameters of function type, not '{}'",
                        word, ty
                    ),
                    span,
                ));
            }
        }
        let mut default_value = None;
        if self.peek_kind() == &TokenKind::Eq {
            if vararg_span.is_some() {
                return Err(ParseError::new(
                    "A vararg parameter has no default value: a call with no element passes the empty list",
                    self.peek().span,
                ));
            }
            self.bump();
            default_value = Some(self.parse_expr(Precedence::Lowest)?);
        } else if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "by") {
            return Err(ParseError::new(
                "A parameter cannot have a delegate ('by'): declare a delegated property in the class body instead",
                self.peek().span,
            ));
        }
        let end_p_span = default_value.as_ref().map(|d| d.span).unwrap_or(ty.span);
        Ok(Param {
            annotations,
            name: param_name,
            ty,
            kind,
            inline_modifier,
            default_value,
            is_vararg: vararg_span.is_some(),
            span: p_span.merge(end_p_span),
        })
    }

    /// The visibility a keyword names, if it is one. `internal` is no keyword: see
    /// [`Self::at_visibility_modifier`].
    fn visibility_of(kind: &TokenKind) -> Option<Visibility> {
        match kind {
            TokenKind::Private => Some(Visibility::Private),
            TokenKind::Package => Some(Visibility::Package),
            TokenKind::Public => Some(Visibility::Public),
            _ => None,
        }
    }

    /// The visibility modifier at the cursor, if one stands there: a keyword, or the word
    /// `internal` directly before a token that continues a declaration or a field (`val`,
    /// `fun`, another modifier), so that it stays a name everywhere else (D14 of
    /// `packages-and-imports`).
    fn at_visibility_modifier(&self) -> Option<Visibility> {
        match self.peek_kind() {
            TokenKind::Ident(word) if word == INTERNAL => {
                let continues = match self.peek_ahead(1) {
                    TokenKind::Val
                    | TokenKind::Var
                    | TokenKind::Fun
                    | TokenKind::Struct
                    | TokenKind::Enum
                    | TokenKind::Compose
                    | TokenKind::Mut
                    | TokenKind::Private
                    | TokenKind::Package
                    | TokenKind::Public => true,
                    TokenKind::Ident(word) => matches!(
                        word.as_str(),
                        "const"
                            | "external"
                            | "intrinsic"
                            | "inline"
                            | "operator"
                            | "consuming"
                            | "class"
                            | "interface"
                            | "open"
                            | "abstract"
                            | INTERNAL
                    ),
                    _ => false,
                };
                continues.then_some(Visibility::Internal)
            }
            other => Self::visibility_of(other),
        }
    }

    /// A struct field's optional visibility modifier, which `val` or `var` must follow (D1 of
    /// `field-visibility`).
    fn parse_field_visibility(&mut self) -> Result<Option<Visibility>, ParseError> {
        let Some(visibility) = self.at_visibility_modifier() else {
            return Ok(None);
        };
        self.bump();
        if !matches!(self.peek_kind(), TokenKind::Val | TokenKind::Var) {
            return Err(Self::misplaced_field_modifier(self.peek().span));
        }
        Ok(Some(visibility))
    }

    /// The error for a repeated field modifier, one not followed by `val` or `var`, or one on
    /// an enum payload.
    fn misplaced_field_modifier(span: Span) -> ParseError {
        ParseError::new(
            "A struct field takes one visibility modifier, followed by 'val' or 'var', as in 'private val id: Int'; enum payloads take none",
            span,
        )
    }

    fn parse_struct(
        &mut self,
        visibility: Visibility,
        start_span: Span,
    ) -> Result<StructDecl, ParseError> {
        self.expect(TokenKind::Struct)?;
        let (name, name_span) = self.expect_ident()?;
        let type_parameters = self.parse_optional_type_parameters()?;

        let mut fields = Vec::new();
        let marker;

        let end_span = if self.peek_kind() == &TokenKind::LParen {
            // Shorthand struct constructor: struct EmployeeId(val id: UInt32)
            self.bump();
            while self.peek_kind() != &TokenKind::RParen && !self.is_eof() {
                let field_annotations = self.parse_annotations(AnnotationPlace::Field)?;
                let f_start = self.peek().span;
                let field_visibility = self.parse_field_visibility()?;
                if let Some(modifier) = self.at_inline_param_modifier() {
                    return Err(Self::inline_param_modifier_misplaced(
                        modifier,
                        self.peek().span,
                    ));
                }
                let is_var = match self.peek_kind() {
                    TokenKind::Var => {
                        self.bump();
                        true
                    }
                    TokenKind::Val => {
                        self.bump();
                        false
                    }
                    _ => false,
                };
                if self.at_vararg_modifier() {
                    return Err(Self::vararg_misplaced("a struct's field", self.peek().span));
                }
                if let Some(modifier) = self.at_inline_param_modifier() {
                    return Err(Self::inline_param_modifier_misplaced(
                        modifier,
                        self.peek().span,
                    ));
                }
                let (fname, _) = self.expect_ident()?;
                let (fty, default) = self.parse_field_type_and_default(&fname)?;
                let f_end = default.as_ref().map_or(fty.span, |default| default.span);
                fields.push(StructField {
                    annotations: field_annotations,
                    visibility: field_visibility,
                    is_var,
                    name: fname,
                    ty: fty,
                    default,
                    span: f_start.merge(f_end),
                });
                if self.peek_kind() == &TokenKind::Comma {
                    self.bump();
                } else {
                    break;
                }
            }
            let rparen_span = self.expect(TokenKind::RParen)?.span;
            let parsed = self.parse_optional_marker()?;
            marker = parsed.map(|(parsed, _)| parsed);
            parsed.map_or(rparen_span, |(_, marker_span)| marker_span)
        } else {
            // Block struct: struct Point : Copy { val x: Double, val y: Double }
            marker = self.parse_optional_marker()?.map(|(parsed, _)| parsed);
            self.expect(TokenKind::LBrace)?;
            while self.peek_kind() != &TokenKind::RBrace && !self.is_eof() {
                let field_annotations = self.parse_annotations(AnnotationPlace::Field)?;
                let f_start = self.peek().span;
                let field_visibility = self.parse_field_visibility()?;
                if let Some(modifier) = self.at_inline_param_modifier() {
                    return Err(Self::inline_param_modifier_misplaced(
                        modifier,
                        self.peek().span,
                    ));
                }
                let is_var = match self.peek_kind() {
                    TokenKind::Var => {
                        self.bump();
                        true
                    }
                    TokenKind::Val => {
                        self.bump();
                        false
                    }
                    _ => {
                        return Err(ParseError::new(
                            format!(
                                "Expected 'val' or 'var' for struct field, found '{}'",
                                self.peek_kind()
                            ),
                            f_start,
                        ));
                    }
                };
                let (fname, _) = self.expect_ident()?;
                let (fty, default) = self.parse_field_type_and_default(&fname)?;
                let f_end = default.as_ref().map_or(fty.span, |default| default.span);
                fields.push(StructField {
                    annotations: field_annotations,
                    visibility: field_visibility,
                    is_var,
                    name: fname,
                    ty: fty,
                    default,
                    span: f_start.merge(f_end),
                });
                if self.peek_kind() == &TokenKind::Comma
                    || self.peek_kind() == &TokenKind::Semicolon
                {
                    self.bump();
                } else {
                    self.expect_separated("struct fields", "a newline, ',' or ';'")?;
                }
            }
            self.expect(TokenKind::RBrace)?.span
        };

        Ok(StructDecl {
            annotations: Vec::new(),
            visibility,
            name,
            name_span,
            type_parameters,
            marker,
            fields,
            span: start_span.merge(end_span),
        })
    }

    /// A struct field's `: Type` and its optional default value `= expression` (D1 of
    /// `struct-field-defaults`), after its name `name`. A field always declares its type.
    fn parse_field_type_and_default(
        &mut self,
        name: &str,
    ) -> Result<(Type, Option<Expr>), ParseError> {
        if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "by") {
            return Err(ParseError::new(
                "A struct field cannot have a delegate ('by'): property delegation is supported on locals and class properties",
                self.peek().span,
            ));
        }
        if self.peek_kind() != &TokenKind::Colon {
            return Err(ParseError::new(
                format!(
                    "A struct field declares its type: 'val {}: Type', optionally followed by a default value ('= value'), found '{}'",
                    name,
                    self.peek_kind()
                ),
                self.peek().span,
            ));
        }
        self.bump();
        let ty = self.parse_type()?;
        reject_stored_borrow(&ty, "Struct fields")?;
        let default = if self.peek_kind() == &TokenKind::Eq {
            self.bump();
            Some(self.parse_expr(Precedence::Lowest)?)
        } else if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "by") {
            return Err(ParseError::new(
                "A struct field cannot have a delegate ('by'): property delegation is supported on locals and class properties",
                self.peek().span,
            ));
        } else {
            None
        };
        Ok((ty, default))
    }

    fn parse_enum(
        &mut self,
        visibility: Visibility,
        start_span: Span,
    ) -> Result<EnumDecl, ParseError> {
        self.expect(TokenKind::Enum)?;
        let (name, name_span) = self.expect_ident()?;
        let type_parameters = self.parse_optional_type_parameters()?;
        let marker = self.parse_optional_marker()?.map(|(parsed, _)| parsed);

        self.expect(TokenKind::LBrace)?;
        let mut variants = Vec::new();

        while self.peek_kind() != &TokenKind::RBrace && !self.is_eof() {
            let (vname, vstart) = self.expect_ident()?;
            let mut vfields = Vec::new();
            let mut vend = vstart;

            if self.peek_kind() == &TokenKind::LParen {
                self.bump();
                while self.peek_kind() != &TokenKind::RParen && !self.is_eof() {
                    if Self::visibility_of(self.peek_kind()).is_some() {
                        return Err(Self::misplaced_field_modifier(self.peek().span));
                    }
                    if matches!(self.peek_kind(), TokenKind::Ident(_))
                        && self.peek_ahead(1) == &TokenKind::Colon
                    {
                        return Err(ParseError::new(
                            "An enum payload is a type, without a name or a default value: 'A(Int)'",
                            self.peek().span,
                        ));
                    }
                    let payload = self.parse_type()?;
                    reject_stored_borrow(&payload, "Enum variant payloads")?;
                    if self.peek_kind() == &TokenKind::Eq {
                        return Err(ParseError::new(
                            "An enum payload has no default value; only struct fields do",
                            self.peek().span,
                        ));
                    }
                    vfields.push(payload);
                    if self.peek_kind() == &TokenKind::Comma {
                        self.bump();
                    } else {
                        break;
                    }
                }
                vend = self.expect(TokenKind::RParen)?.span;
            }

            variants.push(EnumVariant {
                name: vname,
                fields: vfields,
                span: vstart.merge(vend),
            });

            if self.peek_kind() == &TokenKind::Comma || self.peek_kind() == &TokenKind::Semicolon {
                self.bump();
            } else {
                self.expect_separated("enum variants", "a newline, ',' or ';'")?;
            }
        }

        let end_span = self.expect(TokenKind::RBrace)?.span;

        Ok(EnumDecl {
            annotations: Vec::new(),
            visibility,
            name,
            name_span,
            type_parameters,
            marker,
            variants,
            span: start_span.merge(end_span),
            class_form: None,
        })
    }

    fn parse_top_level_var(
        &mut self,
        visibility: Visibility,
        start_span: Span,
    ) -> Result<TopLevelVarDecl, ParseError> {
        self.expect(TokenKind::Val)?;

        // `val` followed by a receiver is an extension property (`at_extension_property`).
        let (name, _) = self.expect_ident()?;
        let mut ty = None;
        if self.peek_kind() == &TokenKind::Colon {
            self.bump();
            ty = Some(self.parse_type()?);
        }

        if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "by") {
            return Err(ParseError::new(
                "Top-level property delegation ('by') is not supported yet",
                self.peek().span,
            ));
        }
        self.expect(TokenKind::Eq)?;
        let initializer = self.parse_initializer()?;
        let end_span = initializer.span;

        Ok(TopLevelVarDecl {
            annotations: Vec::new(),
            visibility,
            is_const: false,
            name,
            ty,
            initializer,
            span: start_span.merge(end_span),
        })
    }

    // --- Nesting Depth ---

    /// Enters one nesting level, failing with `E2002` past
    /// [`MAX_NESTING_DEPTH`]. Returns the outer peak for [`Self::exit`].
    fn enter(&mut self) -> Result<usize, ParseError> {
        if self.depth >= MAX_NESTING_DEPTH {
            return Err(ParseError::nesting_too_deep(
                MAX_NESTING_DEPTH,
                self.peek().span,
            ));
        }
        self.depth += 1;
        Ok(std::mem::replace(&mut self.peak, self.depth))
    }

    /// Leaves the level opened by [`Self::enter`]; `self.peak` keeps covering
    /// the tree just parsed.
    fn exit(&mut self, outer_peak: usize) {
        self.peak = self.peak.max(outer_peak);
        self.depth -= 1;
    }

    /// Runs `f` one nesting level deeper, for constructs parsed outside
    /// `parse_expr` (statement-position blocks and declarations, braced branches).
    fn nested<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, ParseError>,
    ) -> Result<T, ParseError> {
        let outer_peak = self.enter()?;
        let result = f(self);
        self.exit(outer_peak);
        result
    }

    // --- Type Parsing ---

    /// The parameter modifier at the cursor, `escaping` written before a type on the same line:
    /// the modifier, directly before `(`, `compose`, `mut` or a receiver's type name, or
    /// misplaced before a type that cannot take it (`escaping Int`). Before anything else the
    /// word is a name, also a type name.
    fn parameter_modifier_before_type(&self) -> Option<ParameterKind> {
        let kind = match self.peek_kind() {
            TokenKind::Ident(name) if name == "escaping" => ParameterKind::Escaping,
            _ => return None,
        };
        let following = &self.tokens[(self.cursor + 1).min(self.tokens.len() - 1)];
        let before_type = matches!(
            following.kind,
            TokenKind::LParen
                | TokenKind::Compose
                | TokenKind::Mut
                | TokenKind::Ident(_)
                | TokenKind::Amp
                | TokenKind::AmpAmp
                | TokenKind::Annotation { .. }
        );
        (!following.is_preceded_by_newline && before_type).then_some(kind)
    }

    fn parameter_modifier_misplaced(_kind: ParameterKind, span: Span) -> ParseError {
        ParseError::new("'escaping' marks parameters of function type", span)
    }

    /// The type of a parameter of a declaration or a function type, with its `escaping`
    /// modifier: `escaping () -> Unit`, `escaping compose () -> Unit`,
    /// `escaping mut Builder.() -> Unit` or `escaping (() -> Unit)?`. A modifier is accepted
    /// only before a function type or a parenthesized nullable function type, and only one.
    fn parse_parameter_type(&mut self) -> Result<(ParameterKind, Type), ParseError> {
        let Some(kind) = self.parameter_modifier_before_type() else {
            return Ok((ParameterKind::Plain, self.parse_type()?));
        };
        let modifier = self.bump().span;
        if !matches!(
            self.peek_kind(),
            TokenKind::LParen
                | TokenKind::Compose
                | TokenKind::Mut
                | TokenKind::Ident(_)
                | TokenKind::Annotation { .. }
        ) {
            return Err(Self::parameter_modifier_misplaced(kind, modifier));
        }
        let ty = self.parse_type()?;
        let is_function = match &ty.kind {
            TypeKind::Function { .. } => true,
            TypeKind::Nullable(inner) => matches!(inner.kind, TypeKind::Function { .. }),
            _ => false,
        };
        if !is_function {
            return Err(Self::parameter_modifier_misplaced(kind, modifier));
        }
        Ok((kind, ty))
    }

    pub fn parse_type(&mut self) -> Result<Type, ParseError> {
        let outer_peak = self.enter()?;
        let result = self.parse_type_inner();
        self.exit(outer_peak);
        result
    }

    fn parse_type_inner(&mut self) -> Result<Type, ParseError> {
        // Annotations before a type (D5 of `kotlin-spellings`): the type starts at the first.
        if matches!(self.peek_kind(), TokenKind::Annotation { .. }) {
            let annotations = self.parse_annotations(AnnotationPlace::Type)?;
            let composable = Self::composable_annotation(&annotations)?;
            let mut ty = self.parse_type_inner()?;
            // `@Composable () -> Unit` is `compose () -> Unit`, and `@Composable (() -> Unit)?`
            // the nullable of one (D1 of `kotlin-spellings`).
            if let Some(span) = composable {
                let function = match &mut ty.kind {
                    TypeKind::Nullable(inner) => &mut inner.kind,
                    kind => kind,
                };
                match function {
                    TypeKind::Function { is_compose, .. } if *is_compose => {
                        return Err(Self::composable_written_twice(span));
                    }
                    TypeKind::Function { is_compose, .. } => *is_compose = true,
                    _ => return Err(Self::composable_marks_nothing(span)),
                }
            }
            ty.span = annotations[0].span.merge(ty.span);
            ty.annotations = annotations;
            return Ok(ty);
        }
        let start_span = self.peek().span;

        // `escaping` outside a parameter's type (`val h: escaping () -> Unit`), or after another
        // modifier (`escaping escaping () -> Unit`).
        if let Some(kind) = self.parameter_modifier_before_type() {
            return Err(Self::parameter_modifier_misplaced(kind, start_span));
        }

        // 1. Borrow reference: &T or &mut T
        if matches!(self.peek_kind(), TokenKind::Amp | TokenKind::AmpAmp) {
            let start_span = self.bump_amp().span;
            let is_mut = if self.peek_kind() == &TokenKind::Mut {
                self.bump();
                true
            } else {
                false
            };
            // `&User.() -> Unit` reads as a reference receiver, which a function type's receiver
            // cannot be (D1 of `receiver-lambdas`); `&(User.() -> Unit)` is a reference to one.
            let unparenthesized = !matches!(self.peek_kind(), TokenKind::LParen);
            let inner = self.parse_type()?;
            if unparenthesized {
                if let TypeKind::Function {
                    receiver: Some(_), ..
                } = &inner.kind
                {
                    return Err(ParseError::new(RECEIVER_REFERENCE, start_span));
                }
            }
            // Through the last token taken, the closing parenthesis of `&(User.() -> Unit)`
            // included, so that comments after it stay after the type.
            let span = start_span.merge(self.tokens[self.cursor - 1].span);
            return Ok(if is_mut {
                Type::reference_mut(inner, span)
            } else {
                Type::reference(inner, span)
            });
        }

        // 2. Composable function type: `compose (Int) -> Unit`, or with a receiver,
        // `compose ColumnScope.() -> Unit` and `compose mut Builder.() -> Unit`.
        let is_compose = self.peek_kind() == &TokenKind::Compose
            && matches!(
                self.peek_ahead(1),
                TokenKind::LParen | TokenKind::Mut | TokenKind::Ident(_)
            );
        if is_compose {
            self.bump(); // 'compose'
            if self.peek_kind() == &TokenKind::LParen {
                return self.parse_paren_type(start_span, true, None);
            }
        }

        // 3. A mutable receiver: `mut Builder.(String) -> Unit`.
        let mut mutable_receiver = false;
        if self.peek_kind() == &TokenKind::Mut {
            let mut_span = self.bump().span;
            mutable_receiver = true;
            if self.peek_kind() == &TokenKind::Compose {
                return Err(ParseError::new(
                    "'compose' comes before 'mut' in a function type, as in 'compose mut Builder.() -> Unit'",
                    self.peek().span,
                ));
            }
            if !matches!(self.peek_kind(), TokenKind::Ident(_)) {
                return Err(ParseError::new(
                    "'mut' before a type marks the receiver of a function type as mutable, as in 'mut Builder.(String) -> Unit'",
                    mut_span,
                ));
            }
        }
        if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "consuming")
            && matches!(self.peek_ahead(1), TokenKind::Ident(_))
            && !self.tokens[(self.cursor + 1).min(self.tokens.len() - 1)].is_preceded_by_newline
        {
            return Err(ParseError::new(
                "A function type's receiver is shared ('T.() -> R') or 'mut' ('mut T.() -> R'); 'consuming' receivers are not supported in function types",
                self.peek().span,
            ));
        }

        // 4. Unit, parenthesized type or function type: (), (Int), (Int, String) -> Bool
        if self.peek_kind() == &TokenKind::LParen && !is_compose && !mutable_receiver {
            return self.parse_paren_type(start_span, false, None);
        }

        // 5. Named type: Ident optionally followed by generic arguments <T, U>. A nested
        // class is named through the classes around it, `Outer.Inner` (D15 of `classes`); a
        // `.` before `(` starts the parameters of a function type with a receiver instead.
        let (mut name, mut span) = self.expect_ident()?;
        while self.peek_kind() == &TokenKind::Dot
            && matches!(self.peek_ahead(1), TokenKind::Ident(_))
        {
            self.bump(); // '.'
            let (nested, nested_span) = self.expect_ident()?;
            name = format!("{}.{}", name, nested);
            span = span.merge(nested_span);
        }
        let mut type_args = Vec::new();
        let mut end_span = span;

        if self.peek_kind() == &TokenKind::Lt {
            self.bump(); // '<'
            while !self.at_closing_angle() && !self.is_eof() {
                type_args.push(self.parse_type_argument()?);
                if self.peek_kind() == &TokenKind::Comma {
                    self.bump();
                } else {
                    break;
                }
            }
            end_span = self.expect_closing_angle()?.span;
        }

        let base_ty = if type_args.is_empty() {
            Type::named(name, span.merge(end_span))
        } else {
            Type::generic(name, type_args, span.merge(end_span))
        };

        // 6. A function type with a receiver: the named type directly followed by `.(`.
        if self.peek_kind() == &TokenKind::Dot && self.peek_ahead(1) == &TokenKind::LParen {
            if let TypeKind::Named { name, type_args } = &base_ty.kind {
                if matches!(name.as_str(), "Heap" | "Rc") && !type_args.is_empty() {
                    return Err(ParseError::new(
                        format!(
                            "A function type's receiver cannot be a '{0}<...>': calls look through '{0}', so use its contents as the receiver, as in 'User.() -> Unit'",
                            name
                        ),
                        base_ty.span,
                    ));
                }
            }
            self.bump(); // '.'
            let receiver = Box::new(FunctionTypeReceiver {
                mutable: mutable_receiver,
                ty: base_ty,
            });
            return self.parse_paren_type(start_span, is_compose, Some(receiver));
        }
        if self.peek_kind() == &TokenKind::QuestionDot && self.peek_ahead(1) == &TokenKind::LParen {
            return Err(ParseError::new(
                format!(
                    "A function type's receiver cannot be nullable; use '{}' as the receiver and call the function with '?.'",
                    base_ty
                ),
                base_ty.span.merge(self.peek().span),
            ));
        }
        if is_compose || mutable_receiver {
            return Err(ParseError::new(
                format!(
                    "Expected a function type after '{}': a parameter list, or a receiver followed by one, as in '{} {}.() -> Unit'",
                    if mutable_receiver { "mut" } else { "compose" },
                    if mutable_receiver { "mut" } else { "compose" },
                    base_ty
                ),
                self.peek().span,
            ));
        }

        // 7. Suffix (e.g. nullable ?)
        self.parse_type_suffix(base_ty)
    }

    /// A type starting with `(`: unit `()`, a parenthesized type `(Int)`, or a
    /// function type `(A, B) -> R`, which is the only form allowed after `compose` or a
    /// `receiver`.
    fn parse_paren_type(
        &mut self,
        start_span: Span,
        is_compose: bool,
        receiver: Option<Box<FunctionTypeReceiver>>,
    ) -> Result<Type, ParseError> {
        self.expect(TokenKind::LParen)?;
        let mut params = Vec::new();
        let mut parameter_kinds = Vec::new();
        let mut first_modifier = None;
        while self.peek_kind() != &TokenKind::RParen && !self.is_eof() {
            if self.at_vararg_modifier() {
                return Err(Self::vararg_misplaced(
                    "a function type's parameter",
                    self.peek().span,
                ));
            }
            if let Some(modifier) = self.at_inline_param_modifier() {
                return Err(Self::inline_param_modifier_misplaced(
                    modifier,
                    self.peek().span,
                ));
            }
            if first_modifier.is_none() {
                if let Some(kind) = self.parameter_modifier_before_type() {
                    first_modifier = Some((kind, self.peek().span));
                }
            }
            let (kind, param) = self.parse_parameter_type()?;
            params.push(param);
            parameter_kinds.push(kind);
            if self.peek_kind() == &TokenKind::Comma {
                self.bump();
            } else {
                break;
            }
        }
        let rparen_span = self.expect(TokenKind::RParen)?.span;

        if self.peek_kind() == &TokenKind::Arrow {
            self.bump();
            // Right-associative: `(Int) -> (Int) -> Int` returns a function.
            let ret = self.parse_type()?;
            let span = start_span.merge(ret.span);
            return Ok(Type::new(
                TypeKind::Function {
                    is_compose,
                    receiver,
                    params,
                    parameter_kinds,
                    return_type: Box::new(ret),
                },
                span,
            ));
        }
        // `escaping` inside parentheses that are not a function type's parameter
        // list, as in `val h: (escaping () -> Unit)?`.
        if let Some((kind, span)) = first_modifier {
            return Err(Self::parameter_modifier_misplaced(kind, span));
        }
        if is_compose || receiver.is_some() {
            return Err(ParseError::new(
                format!(
                    "Expected '->' after the parameter types of a {} function type, found '{}'",
                    if receiver.is_some() {
                        "receiver's"
                    } else {
                        "'compose'"
                    },
                    self.peek_kind()
                ),
                self.peek().span,
            ));
        }
        // `(User).() -> Unit` or `(() -> Unit).() -> Unit`: a receiver is a single type name.
        if self.peek_kind() == &TokenKind::Dot && self.peek_ahead(1) == &TokenKind::LParen {
            return Err(ParseError::new(
                "A function type's receiver must be a single type name, not a parenthesized or function type",
                start_span.merge(rparen_span),
            ));
        }
        match params.len() {
            0 => self.parse_type_suffix(Type::unit(start_span.merge(rparen_span))),
            // Single parenthesized type: (Int) is just Int
            1 => self.parse_type_suffix(params.remove(0)),
            _ => Err(ParseError::new(
                "Tuple types are not supported; use a struct",
                start_span,
            )),
        }
    }

    fn parse_type_suffix(&mut self, base: Type) -> Result<Type, ParseError> {
        if self.peek_kind() == &TokenKind::Question {
            let q_span = self.bump().span;
            let full_span = base.span.merge(q_span);
            Ok(Type::nullable(base, full_span))
        } else {
            Ok(base)
        }
    }

    /// Parses an optional `: Copy` or `: Clone` marker after a struct or enum's name, type
    /// parameters or shorthand parameter list. Exactly one marker name may follow the colon.
    fn parse_optional_marker(&mut self) -> Result<Option<(TypeMarker, Span)>, ParseError> {
        const ONE_MARKER: &str = "Exactly one of 'Copy' or 'Clone' may follow ':' in a struct or enum declaration ('Copy' already implies 'Clone')";
        if self.peek_kind() != &TokenKind::Colon {
            return Ok(None);
        }
        self.bump();
        let tok = self.peek().clone();
        let marker = match &tok.kind {
            TokenKind::Ident(name) if name == "Copy" => TypeMarker::Copy,
            TokenKind::Ident(name) if name == "Clone" => TypeMarker::Clone,
            _ => return Err(ParseError::new(ONE_MARKER, tok.span)),
        };
        self.bump();
        if self.peek_kind() == &TokenKind::Comma {
            return Err(ParseError::new(ONE_MARKER, self.peek().span));
        }
        Ok(Some((marker, tok.span)))
    }

    /// The type parameters of a struct or enum, after its name, if any.
    fn parse_optional_type_parameters(&mut self) -> Result<Vec<TypeParameter>, ParseError> {
        if self.peek_kind() == &TokenKind::Lt {
            self.parse_type_parameter_list(TypeParameterPlace::StructOrEnum)
        } else {
            Ok(Vec::new())
        }
    }

    /// A type parameter list `<T, U : Copy,>` from its `<`: one or more names, each with an
    /// optional bound and an optional trailing comma. A function's parameter takes `Copy`,
    /// `Clone` or a type as its bound; a class's or an interface's a type, and `out` or `in`
    /// before its name; a struct's or an enum's neither (D1 of `generic-classes`).
    pub(crate) fn parse_type_parameter_list(
        &mut self,
        place: TypeParameterPlace,
    ) -> Result<Vec<TypeParameter>, ParseError> {
        const ONE_BOUND: &str = "A type parameter has exactly one bound, 'Copy', 'Clone' or a type, as in '<T : Copy>' or '<T : Comparable<T>>' ('Copy' already implies 'Clone'); several bounds and 'where' are not supported yet";
        let lt_span = self.expect(TokenKind::Lt)?.span;
        let mut parameters = Vec::new();
        while !self.at_closing_angle() && !self.is_eof() {
            // `reified` type parameters wait for `inline-functions` (`shared-function-values` D4).
            if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "reified")
                && matches!(self.peek_ahead(1), TokenKind::Ident(_))
            {
                return Err(ParseError::new(
                    "'reified' type parameters are not supported yet",
                    self.peek().span,
                ));
            }
            // `out` and `in` are words where a type parameter starts (Kotlin's soft keywords):
            // a parameter named `out` stays legal.
            let mut variance = prism_ast::Variance::Invariant;
            let variance_span = self.peek().span;
            if let Some(written) = self.variance_word() {
                if matches!(self.peek_ahead(1), TokenKind::Ident(_)) {
                    if place != TypeParameterPlace::ClassOrInterface {
                        return Err(ParseError::new(
                            format!(
                                "Variance ('{}') is declared on a class's or an interface's type parameters, as in 'interface Source<out T>'; a function's, a struct's or an enum's type parameters are invariant",
                                written.keyword().unwrap_or_default()
                            ),
                            variance_span,
                        ));
                    }
                    variance = written;
                    self.bump();
                    if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "reified")
                        && matches!(self.peek_ahead(1), TokenKind::Ident(_))
                    {
                        return Err(ParseError::new(
                            "'reified' type parameters are not supported yet",
                            self.peek().span,
                        ));
                    }
                }
            }
            let (name, span) = self.expect_ident()?;
            if name == "Copy" || name == "Clone" {
                return Err(ParseError::new(ONE_BOUND, span));
            }
            let mut bound = None;
            let mut upper_bound = None;
            let mut end = span;
            if self.peek_kind() == &TokenKind::Colon {
                let colon = self.bump().span;
                if place == TypeParameterPlace::StructOrEnum {
                    return Err(ParseError::new(
                        "Type parameters of a struct or enum cannot be bounded yet; a function's, a class's or an interface's type parameters take a bound, as in 'fun <T : Copy> f()'",
                        colon,
                    ));
                }
                let tok = self.peek().clone();
                match &tok.kind {
                    TokenKind::Ident(marker) if marker == "Copy" || marker == "Clone" => {
                        if place != TypeParameterPlace::Function {
                            return Err(ParseError::new(
                                format!(
                                    "'{}' bounds only a function's type parameter; a class's or an interface's type parameter is bounded by a type, as in 'class Box<T : Any>'",
                                    marker
                                ),
                                tok.span,
                            ));
                        }
                        bound = Some(if marker == "Copy" {
                            TypeMarker::Copy
                        } else {
                            TypeMarker::Clone
                        });
                        end = self.bump().span;
                    }
                    _ => {
                        let ty = self.parse_type()?;
                        end = ty.span;
                        upper_bound = Some(ty);
                    }
                }
                if self.peek_kind() == &TokenKind::Colon {
                    return Err(ParseError::new(ONE_BOUND, self.peek().span));
                }
            }
            parameters.push(TypeParameter {
                name,
                variance,
                bound,
                upper_bound,
                span: variance_span.merge(end),
            });
            if self.peek_kind() == &TokenKind::Comma {
                self.bump();
            } else {
                break;
            }
        }
        if parameters.is_empty() {
            return Err(ParseError::new(
                "A type parameter list needs at least one type parameter, as in '<T>'",
                lt_span.merge(self.peek().span),
            ));
        }
        self.expect_closing_angle()?;
        Ok(parameters)
    }

    /// A type-argument list `<Int, Box<String>>` from its `<`: one or more types separated by
    /// commas.
    fn parse_type_argument_list(&mut self) -> Result<Vec<Type>, ParseError> {
        self.expect(TokenKind::Lt)?;
        let mut arguments = vec![self.parse_type_argument()?];
        while self.peek_kind() == &TokenKind::Comma {
            self.bump();
            arguments.push(self.parse_type_argument()?);
        }
        self.expect_closing_angle()?;
        Ok(arguments)
    }

    /// One type argument: a type, or `*`, a star projection (D8 of `generic-classes`). A
    /// use-site projection, `out T` or `in T`, is rejected: variance is declared on the type
    /// parameter (D1).
    fn parse_type_argument(&mut self) -> Result<Type, ParseError> {
        if self.peek_kind() == &TokenKind::Star {
            let span = self.bump().span;
            return Ok(Type::new(TypeKind::Star, span));
        }
        if let Some(written) = self.variance_word() {
            if matches!(
                self.peek_ahead(1),
                TokenKind::Ident(_) | TokenKind::LParen | TokenKind::Star
            ) {
                return Err(ParseError::new(
                    format!(
                        "Use-site projections ('{} T' as a type argument) are not supported: variance is declared on the type parameter, as in 'interface Source<out T>'; write '*' or a type parameter here",
                        written.keyword().unwrap_or_default()
                    ),
                    self.peek().span,
                ));
            }
        }
        self.parse_type()
    }

    /// The variance the token at the cursor writes: the word `out` or the keyword `in`.
    fn variance_word(&self) -> Option<prism_ast::Variance> {
        match self.peek_kind() {
            TokenKind::Ident(word) if word == "out" => Some(prism_ast::Variance::Out),
            TokenKind::In => Some(prism_ast::Variance::In),
            _ => None,
        }
    }

    /// Runs `attempt` and keeps what it consumed when it succeeds. On any error it rewinds the
    /// cursor and every token it split, reports nothing and returns `None`.
    fn speculate<T>(
        &mut self,
        attempt: impl FnOnce(&mut Self) -> Result<T, ParseError>,
    ) -> Option<T> {
        let cursor = self.cursor;
        let peak = self.peak;
        let uses = self.annotation_uses.len();
        let outer_speculating = std::mem::replace(&mut self.speculating, true);
        let log_start = self.split_log.len();
        let result = attempt(self);
        self.speculating = outer_speculating;
        match result {
            Ok(value) => {
                if !self.speculating {
                    self.split_log.clear();
                }
                Some(value)
            }
            Err(_) => {
                while self.split_log.len() > log_start {
                    let (index, token) = self.split_log.pop().expect("a logged split");
                    self.tokens[index] = token;
                }
                self.cursor = cursor;
                self.peak = peak;
                self.annotation_uses.truncate(uses);
                None
            }
        }
    }

    /// After an identifier or member name, tries `<` as the call's type-argument list
    /// (`id<Int>(1)`, `remember<Int> { 0 }`): it is one when the tokens up to the matching `>`
    /// parse as types, the list closes with `>` (not the `>` of `>=`), and the next token is a
    /// `(` or `{` on the same line. Otherwise the stream is unchanged and the `<` is a
    /// comparison.
    fn try_parse_call_type_arguments(&mut self) -> Option<Vec<Type>> {
        self.speculate(|parser| {
            let arguments = parser.parse_type_argument_list()?;
            let opens_call = matches!(parser.peek_kind(), TokenKind::LParen | TokenKind::LBrace)
                && !parser.at_line_break();
            if opens_call {
                Ok(arguments)
            } else {
                Err(ParseError::new("not a call", parser.peek().span))
            }
        })
    }

    // --- Expression Pratt Parser ---

    pub fn parse_expr(&mut self, precedence: Precedence) -> Result<Expr, ParseError> {
        let outer_peak = self.enter()?;
        let result = self.parse_expr_inner(precedence);
        self.exit(outer_peak);
        result
    }

    fn parse_expr_inner(&mut self, precedence: Precedence) -> Result<Expr, ParseError> {
        let mut left = self.parse_prefix()?;
        // The infix loop is iterative but each step wraps `left` in a new
        // node, so track the tree's height rather than the recursion depth.
        let mut height = self.peak - self.depth;

        while !self.is_eof() {
            let op_span = self.peek().span;
            // Explicit type arguments of a call bind like the call itself, tighter than `<`.
            let type_arguments = if self.peek_kind() == &TokenKind::Lt
                && !self.at_line_break()
                && matches!(
                    left.kind,
                    ExprKind::Ident(_) | ExprKind::MemberAccess { .. }
                ) {
                self.try_parse_call_type_arguments()
            } else {
                None
            };
            if type_arguments.is_none() && precedence >= self.current_precedence() {
                break;
            }
            self.peak = self.depth;
            left = match type_arguments {
                Some(type_arguments) if self.peek_kind() == &TokenKind::LParen => {
                    self.parse_call(left, type_arguments)?
                }
                Some(type_arguments) => self.parse_trailing_lambda_call(left, type_arguments)?,
                None => self.parse_infix(left)?,
            };
            height = (height + 1).max(self.peak - self.depth);
            if self.depth + height > MAX_NESTING_DEPTH {
                return Err(ParseError::nesting_too_deep(MAX_NESTING_DEPTH, op_span));
            }
        }

        self.peak = self.depth + height;
        Ok(left)
    }

    fn current_precedence(&self) -> Precedence {
        let tok = self.peek();
        // A line break ends the expression, except before the operators that
        // conventionally start a continuation line (Kotlin's rule).
        if self.at_line_break()
            && !matches!(
                tok.kind,
                TokenKind::Dot
                    | TokenKind::QuestionDot
                    | TokenKind::AmpAmp
                    | TokenKind::PipePipe
                    | TokenKind::QuestionColon
            )
        {
            return Precedence::Lowest;
        }
        match &tok.kind {
            TokenKind::Eq
            | TokenKind::PlusEqual
            | TokenKind::MinusEqual
            | TokenKind::StarEqual
            | TokenKind::SlashEqual
            | TokenKind::PercentEqual => Precedence::Assign,
            TokenKind::PipePipe => Precedence::LogicalOr,
            TokenKind::AmpAmp => Precedence::LogicalAnd,
            TokenKind::EqEq | TokenKind::BangEq | TokenKind::EqEqEq | TokenKind::BangEqEq => {
                Precedence::Equality
            }
            TokenKind::Lt | TokenKind::LtEq | TokenKind::Gt | TokenKind::GtEq => {
                Precedence::Comparison
            }
            TokenKind::In | TokenKind::NotIn | TokenKind::NotIs => Precedence::Membership,
            // `is` and `as` are operators only here, after an operand and on its line; they
            // are ordinary identifiers everywhere else (D8 of `uniform-words`).
            TokenKind::Ident(name) if name == "is" => Precedence::Membership,
            TokenKind::Ident(name) if name == "as" => Precedence::Cast,
            // The bit functions written infix, on the operand's line (D7 of `numeric-tower`);
            // the six words are identifiers everywhere else.
            TokenKind::Ident(name) if is_infix_word(name) => Precedence::Infix,
            TokenKind::QuestionColon => Precedence::Elvis,
            TokenKind::DotDot | TokenKind::DotDotLess => Precedence::Range,
            TokenKind::Plus | TokenKind::Minus => Precedence::Sum,
            TokenKind::Star | TokenKind::Slash | TokenKind::Percent => Precedence::Product,
            TokenKind::Dot
            | TokenKind::QuestionDot
            | TokenKind::PlusPlus
            | TokenKind::MinusMinus => Precedence::Postfix,
            TokenKind::LBracket | TokenKind::LParen | TokenKind::LBrace => Precedence::Call,
            _ => Precedence::Lowest,
        }
    }

    // Every recursion level of the parser passes through `parse_prefix` or
    // `parse_infix`, so they only dispatch: each construct gets its own method
    // and its temporaries stay out of the recursive frames.
    fn parse_prefix(&mut self) -> Result<Expr, ParseError> {
        // `object :` or `object {` starts an object expression, and `super.` or `super<` a
        // super expression in a class body (D1 of `interfaces-and-inheritance`); both words
        // are names everywhere else.
        if matches!(self.peek_kind(), TokenKind::Ident(word) if word == classes::OBJECT)
            && matches!(self.peek_ahead(1), TokenKind::Colon | TokenKind::LBrace)
        {
            return self.parse_object_expression();
        }
        if self.at_super_expression() {
            return self.parse_super();
        }
        match self.peek_kind() {
            TokenKind::Int(_)
            | TokenKind::Long(_)
            | TokenKind::Double(_)
            | TokenKind::Float(_)
            | TokenKind::String(_)
            | TokenKind::Char(_)
            | TokenKind::True
            | TokenKind::False
            | TokenKind::Null
            | TokenKind::Ident(_)
            | TokenKind::This
            | TokenKind::Compose => self.parse_atom(),

            TokenKind::TemplateStart => self.parse_template(),

            // Unary operators. A `!is` where an operand starts is `!` before the name `is`:
            // the two are one token only as an infix operator (D8 of `uniform-words`).
            TokenKind::Minus
            | TokenKind::Bang
            | TokenKind::Amp
            | TokenKind::AmpAmp
            | TokenKind::NotIs => self.parse_unary(),

            // Prefix increment and decrement: `++x`, `--x` (D10 of `kotlin-spellings`).
            TokenKind::PlusPlus | TokenKind::MinusMinus => self.parse_prefix_increment(),

            // `*` only writes through a reference, as an assignment target, which
            // `parse_assignment_or_expression` parses before reaching here.
            TokenKind::Star => Err(ParseError::new(DEREF_OUTSIDE_TARGET, self.peek().span)),

            // Grouping: (expr)
            TokenKind::LParen => self.parse_group(),

            // In expression position a brace is always a closure; blocks are
            // parsed only in block position (bodies, branches, statements).
            TokenKind::LBrace => self.parse_closure(),

            // Control flow
            TokenKind::If => self.parse_if(),
            TokenKind::When => self.parse_when(),
            TokenKind::Return => self.parse_return(),
            TokenKind::Throw => self.parse_throw(),
            TokenKind::Try => self.parse_try(),
            TokenKind::Break | TokenKind::Continue => Ok(self.parse_jump()),

            TokenKind::While | TokenKind::Do | TokenKind::For => Err(ParseError::new(
                format!(
                    "A '{}' loop is a statement and cannot be used as a value",
                    self.peek_kind()
                ),
                self.peek().span,
            )),

            TokenKind::Val | TokenKind::Var => Err(ParseError::new(
                format!(
                    "A '{}' declaration is only allowed as a statement; wrap it in braces",
                    self.peek_kind()
                ),
                self.peek().span,
            )),

            TokenKind::Annotation { .. } => self.parse_annotated(),

            _ => Err(ParseError::new(
                format!("Unexpected token in expression: '{}'", self.peek_kind()),
                self.peek().span,
            )),
        }
    }

    /// An expression with annotations before it (D5 of `kotlin-spellings`): they bind as a
    /// prefix operator does, so `@Suppress("x") a + b` annotates `a`.
    fn parse_annotated(&mut self) -> Result<Expr, ParseError> {
        let annotations = self.parse_annotations(AnnotationPlace::Expression)?;
        if matches!(self.peek_kind(), TokenKind::Val | TokenKind::Var) {
            return Err(ParseError::new(
                format!(
                    "A '{}' declaration is only allowed as a statement; wrap it in braces",
                    self.peek_kind()
                ),
                self.peek().span,
            ));
        }
        let mut expr = self.parse_expr(Precedence::Prefix)?;
        // A parenthesized operand may carry annotations of its own: `@A (@B x)` is `@A @B x`.
        let mut all = annotations;
        all.extend(expr.annotations.take().map(Vec::from).unwrap_or_default());
        // `@Composable` marks a lambda and no other expression (D6 of `kotlin-spellings`).
        if let Some(span) = Self::composable_annotation(&all)? {
            if !matches!(expr.kind, ExprKind::Closure { .. }) {
                return Err(Self::composable_marks_nothing(span));
            }
        }
        expr.annotations = Some(all.into_boxed_slice());
        Ok(expr)
    }

    /// Literals and identifiers.
    fn parse_atom(&mut self) -> Result<Expr, ParseError> {
        let tok = self.bump();
        let kind = match tok.kind {
            TokenKind::Int(v) => match i64::try_from(v) {
                Ok(v) => ExprKind::Literal(Literal::Int(v)),
                Err(_) => {
                    return Err(ParseError::new(
                        format!("Integer literal out of range: {}", v),
                        tok.span,
                    ))
                }
            },
            TokenKind::Long(v) => match i64::try_from(v) {
                Ok(v) => ExprKind::Literal(Literal::Long(v)),
                Err(_) => {
                    return Err(ParseError::new(
                        format!("Integer literal out of range: {}L", v),
                        tok.span,
                    ))
                }
            },
            TokenKind::Double(v) => ExprKind::Literal(Literal::Double(v)),
            TokenKind::Float(v) => ExprKind::Literal(Literal::Float(v)),
            TokenKind::String(s) => ExprKind::Literal(Literal::String(s)),
            TokenKind::Char(c) => ExprKind::Literal(Literal::Char(c)),
            TokenKind::True => ExprKind::Literal(Literal::Bool(true)),
            TokenKind::False => ExprKind::Literal(Literal::Bool(false)),
            TokenKind::Null => ExprKind::Literal(Literal::Null),
            TokenKind::Ident(name) => ExprKind::Ident(name),
            TokenKind::Compose => ExprKind::Ident("compose".to_string()),
            TokenKind::This => {
                // `this@Label` names an outer receiver, which labels bring (D1 of `classes`).
                if matches!(self.peek_kind(), TokenKind::Annotation { .. })
                    && self.peek().span.start == tok.span.end
                {
                    return Err(ParseError::new(
                        "'this@' with a label is not supported yet: every enclosing receiver is implicit, so name its member directly",
                        self.peek().span,
                    ));
                }
                ExprKind::This
            }
            _ => unreachable!("parse_prefix only dispatches atoms here"),
        };
        Ok(Expr::new(kind, tok.span))
    }

    /// A string template, from its `TemplateStart` to its `TemplateEnd` (D5 of
    /// `string-templates`). A `$name` part is the identifier (or `this`) spanning the name
    /// without its `$`; a `${...}` part holds one expression, parsed with newlines insignificant
    /// as inside parentheses.
    fn parse_template(&mut self) -> Result<Expr, ParseError> {
        let start = self.expect(TokenKind::TemplateStart)?.span;
        let mut parts = Vec::new();
        loop {
            let token = self.peek().clone();
            match token.kind {
                TokenKind::TemplateText(text) => {
                    self.bump();
                    parts.push(TemplatePart::Text(text));
                }
                TokenKind::TemplateName(name) => {
                    self.bump();
                    let span = token.span;
                    let name_span = Span::new(span.start + 1, span.end, span.line, span.column + 1);
                    let kind = if name == "this" {
                        ExprKind::This
                    } else {
                        ExprKind::Ident(name)
                    };
                    parts.push(TemplatePart::Expression(Expr::new(kind, name_span)));
                }
                TokenKind::TemplateExpressionStart => {
                    self.bump();
                    if self.peek_kind() == &TokenKind::TemplateExpressionEnd {
                        return Err(ParseError::new(
                            "Expected an expression in '${}'",
                            self.peek().span,
                        ));
                    }
                    let part = self.with_newlines(false, |p| p.parse_expr(Precedence::Lowest))?;
                    if self.peek_kind() != &TokenKind::TemplateExpressionEnd {
                        return Err(ParseError::new(
                            format!("Expected '}}' to close '${{', found '{}'", self.peek_kind()),
                            self.peek().span,
                        ));
                    }
                    self.bump();
                    parts.push(TemplatePart::Expression(part));
                }
                TokenKind::TemplateEnd => {
                    let end = self.bump().span;
                    return Ok(Expr::new(ExprKind::Template(parts), start.merge(end)));
                }
                other => {
                    return Err(ParseError::new(
                        format!("Unexpected token in string template: '{}'", other),
                        token.span,
                    ))
                }
            }
        }
    }

    /// Prefix operators: `-`, `!`, `&` and `&mut`.
    /// `++x` or `--x`: the operand binds as a prefix operator's does, so `++a.b[i]` increments
    /// `a.b[i]`.
    fn parse_prefix_increment(&mut self) -> Result<Expr, ParseError> {
        let operator = self.bump();
        let target = self.parse_expr(Precedence::Prefix)?;
        Self::increment(target, operator, true)
    }

    /// The increment or decrement of `target` by the token `operator`, before or after it
    /// (D10 of `kotlin-spellings`). The target is one `=` accepts: a variable, a field access
    /// or an index expression.
    fn increment(target: Expr, operator: Token, prefix: bool) -> Result<Expr, ParseError> {
        let is_place = match &target.kind {
            ExprKind::Ident(_) | ExprKind::Index { .. } => true,
            ExprKind::MemberAccess { is_safe_nav, .. } => !is_safe_nav,
            _ => false,
        };
        if !is_place {
            return Err(ParseError::new(
                format!(
                    "Invalid target of '{}'; expected a variable, field access or index expression",
                    operator.kind
                ),
                target.span,
            ));
        }
        let span = target.span.merge(operator.span);
        Ok(Expr::new(
            ExprKind::Increment {
                target: Box::new(target),
                decrement: operator.kind == TokenKind::MinusMinus,
                prefix,
            },
            span,
        ))
    }

    fn parse_unary(&mut self) -> Result<Expr, ParseError> {
        if let Some(min) = self.try_parse_int_min() {
            return Ok(min);
        }
        let tok = self.bump_amp();
        let op = match tok.kind {
            TokenKind::Minus => UnaryOp::Neg,
            TokenKind::Bang => UnaryOp::Not,
            TokenKind::Amp if self.peek_kind() == &TokenKind::Mut => {
                self.bump();
                UnaryOp::BorrowMut
            }
            TokenKind::Amp => UnaryOp::Borrow,
            _ => unreachable!("parse_prefix only dispatches unary operators here"),
        };
        let inner = self.parse_expr(Precedence::Prefix)?;
        let span = tok.span.merge(inner.span);
        Ok(Expr::new(
            ExprKind::Unary {
                op,
                expr: Box::new(inner),
            },
            span,
        ))
    }

    /// Reads `-9223372036854775808` as the literal `i64::MIN`, whose magnitude
    /// does not fit an `Int` on its own. Only when nothing postfix follows the
    /// literal, since `-x.f()` negates `x.f()`.
    fn try_parse_int_min(&mut self) -> Option<Expr> {
        let long = match self.peek_ahead(1) {
            TokenKind::Int(magnitude) if *magnitude == i64::MIN.unsigned_abs() => false,
            TokenKind::Long(magnitude) if *magnitude == i64::MIN.unsigned_abs() => true,
            _ => return None,
        };
        if self.peek_kind() != &TokenKind::Minus {
            return None;
        }
        let start = self.cursor;
        let minus = self.bump();
        let literal = self.bump();
        if self.current_precedence() >= Precedence::Postfix {
            self.cursor = start;
            return None;
        }
        let literal_value = if long {
            Literal::Long(i64::MIN)
        } else {
            Literal::Int(i64::MIN)
        };
        Some(Expr::new(
            ExprKind::Literal(literal_value),
            minus.span.merge(literal.span),
        ))
    }

    fn parse_group(&mut self) -> Result<Expr, ParseError> {
        let start = self.expect(TokenKind::LParen)?.span;
        let expr = self.with_newlines(false, |p| p.parse_expr(Precedence::Lowest))?;
        let end = self.expect(TokenKind::RParen)?.span;
        // The parentheses are the expression's span; its annotations stay with it.
        let mut grouped = Expr::new(expr.kind, start.merge(end));
        grouped.annotations = expr.annotations;
        Ok(grouped)
    }

    /// Whether `kind` can begin an expression, i.e. `parse_prefix` accepts it.
    fn starts_expr(kind: &TokenKind) -> bool {
        matches!(
            kind,
            TokenKind::Int(_)
                | TokenKind::Long(_)
                | TokenKind::Double(_)
                | TokenKind::Float(_)
                | TokenKind::String(_)
                | TokenKind::TemplateStart
                | TokenKind::Char(_)
                | TokenKind::True
                | TokenKind::False
                | TokenKind::Null
                | TokenKind::Ident(_)
                | TokenKind::This
                | TokenKind::Compose
                | TokenKind::Minus
                | TokenKind::Bang
                | TokenKind::NotIs
                | TokenKind::Amp
                | TokenKind::AmpAmp
                | TokenKind::Star
                | TokenKind::PlusPlus
                | TokenKind::MinusMinus
                | TokenKind::LParen
                | TokenKind::LBrace
                | TokenKind::If
                | TokenKind::When
                | TokenKind::Return
                | TokenKind::Throw
                | TokenKind::Try
                | TokenKind::Break
                | TokenKind::Continue
                | TokenKind::Annotation { .. }
        )
    }

    /// Whether the `{` at the cursor opens a lambda with a header: the names after it,
    /// separated by commas, are followed by `->`, or by the `:` of a parameter's type (D11 of
    /// `overloads`), which no statement begins with after a name. `{ object : Listener { ... } }`
    /// is a lambda whose body is an object expression, as in Kotlin, where `object` names no
    /// parameter (D1 of `interfaces-and-inheritance`).
    fn is_closure_with_arrow_ahead(&self) -> bool {
        let mut idx = self.cursor + 1;
        if matches!(
            (
                self.tokens.get(idx).map(|token| &token.kind),
                self.tokens.get(idx + 1).map(|token| &token.kind)
            ),
            (Some(TokenKind::Ident(name)), Some(TokenKind::Colon)) if name == "object"
        ) {
            return false;
        }
        let mut has_arrow = false;
        while idx < self.tokens.len() {
            match &self.tokens[idx].kind {
                TokenKind::Arrow => {
                    has_arrow = true;
                    break;
                }
                // A destructuring parameter, `(a, b)` or `(k, _: Int)` (D7 of
                // `data-enum-sealed`): names, `_`, commas, `:` and types up to its `)`.
                TokenKind::LParen => {
                    let mut depth = 0usize;
                    loop {
                        match self.tokens.get(idx).map(|token| &token.kind) {
                            Some(TokenKind::LParen) => depth += 1,
                            Some(TokenKind::RParen) => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            Some(
                                TokenKind::Ident(_)
                                | TokenKind::Comma
                                | TokenKind::Colon
                                | TokenKind::Question
                                | TokenKind::Lt
                                | TokenKind::Gt
                                | TokenKind::Dot,
                            ) => {}
                            _ => return false,
                        }
                        idx += 1;
                    }
                    idx += 1;
                    match self.tokens.get(idx).map(|token| &token.kind) {
                        Some(TokenKind::Comma) => idx += 1,
                        Some(TokenKind::Arrow) => {}
                        _ => return false,
                    }
                }
                TokenKind::Ident(_) | TokenKind::Compose => {
                    idx += 1;
                    match self.tokens.get(idx).map(|token| &token.kind) {
                        Some(TokenKind::Comma) => idx += 1,
                        Some(TokenKind::Colon) => return true,
                        _ => {}
                    }
                }
                _ => return false,
            }
        }
        has_arrow
    }

    /// A closure `{ a, b -> ... }`, `{ -> ... }` declaring zero parameters, or `{ ... }` with no
    /// header, whose parameters the type checker decides (D1 of `implicit-it`). A parameter
    /// may write its type, `{ x: Int, y -> ... }` (D11 of `overloads`).
    fn parse_closure(&mut self) -> Result<Expr, ParseError> {
        let has_header = self.is_closure_with_arrow_ahead();
        let start = self.expect(TokenKind::LBrace)?.span;
        let mut params = Vec::new();
        let mut arrow = None;

        if has_header {
            while self.peek_kind() != &TokenKind::Arrow && !self.is_eof() {
                if self.at_vararg_modifier() {
                    return Err(Self::vararg_misplaced(
                        "a closure's parameter",
                        self.peek().span,
                    ));
                }
                if let Some(modifier) = self.at_inline_param_modifier() {
                    return Err(Self::inline_param_modifier_misplaced(
                        modifier,
                        self.peek().span,
                    ));
                }
                // A destructuring parameter, `{ (a, b) -> }` (D7 of `data-enum-sealed`).
                if self.peek_kind() == &TokenKind::LParen {
                    let open = self.peek().span;
                    let entries = self.parse_destructure_entries()?;
                    let close = self.tokens[self.cursor - 1].span;
                    params.push(ClosureParameter {
                        name: destructured_parameter(params.len()),
                        ty: None,
                        span: open.merge(close),
                        destructured: Some(entries),
                    });
                    if self.peek_kind() == &TokenKind::Comma {
                        self.bump();
                        continue;
                    }
                    break;
                }
                let (name, span) = self.expect_ident()?;
                // A function type's own `->` belongs to the type; the next one at the
                // list's level ends the header.
                let ty = if self.peek_kind() == &TokenKind::Colon {
                    self.bump();
                    Some(self.parse_type()?)
                } else {
                    None
                };
                params.push(ClosureParameter {
                    name,
                    ty,
                    span,
                    destructured: None,
                });
                if self.peek_kind() == &TokenKind::Comma {
                    self.bump();
                } else {
                    break;
                }
            }
            if self.peek_kind() != &TokenKind::Arrow {
                return Err(ParseError::new(
                    "a lambda's parameter list ends with '->', as in '{ x: Int -> x + 1 }'"
                        .to_string(),
                    self.peek().span,
                ));
            }
            arrow = Some(self.expect(TokenKind::Arrow)?.span);
        }

        let (mut statements, tail) = self.with_newlines(true, Self::parse_block_contents)?;
        let end = self.expect(TokenKind::RBrace)?.span;

        // The body block runs from `->` (or its first item) to `}`, so it never
        // shares a span with the closure or with its own first item.
        let first_item = statements
            .first()
            .map(|s| s.span)
            .or(tail.as_ref().map(|t| t.span));
        let body_start = arrow.or(first_item).unwrap_or(end);
        // The destructuring parameters are taken apart first, in order.
        let destructurings: Vec<Statement> = params
            .iter()
            .filter_map(|parameter| {
                let entries = parameter.destructured.as_ref()?;
                Some(destructuring_of(entries, &parameter.name, parameter.span))
            })
            .collect();
        if !destructurings.is_empty() {
            statements.splice(0..0, destructurings);
        }
        Ok(Expr::new(
            ExprKind::Closure {
                params,
                arrow,
                body: Block {
                    statements,
                    tail,
                    span: body_start.merge(end),
                    close_brace: end,
                },
            },
            start.merge(end),
        ))
    }

    fn parse_infix(&mut self, left: Expr) -> Result<Expr, ParseError> {
        match self.peek_kind() {
            // Member access: .ident, safe navigation: ?.ident
            TokenKind::Dot | TokenKind::QuestionDot => self.parse_member_access(left),
            // Function Call: (args...)
            TokenKind::LParen => self.parse_call(left, Vec::new()),
            // Trailing lambda call without parentheses: callee { body }
            TokenKind::LBrace => self.parse_trailing_lambda_call(left, Vec::new()),
            // Indexing: target[index]
            TokenKind::LBracket => self.parse_index(left),
            // Postfix increment and decrement: `x++`, `x--`. After a line break the token
            // starts a prefix expression instead (`current_precedence`).
            TokenKind::PlusPlus | TokenKind::MinusMinus => {
                let operator = self.bump();
                Self::increment(left, operator, false)
            }
            // Type tests and casts: `x is T`, `x !is T`, `x as T`, `x as? T`.
            TokenKind::NotIs => self.parse_type_test(left),
            TokenKind::Ident(name) if name == "is" => self.parse_type_test(left),
            TokenKind::Ident(name) if name == "as" => self.parse_cast(left),
            TokenKind::Ident(name) if is_infix_word(name) => self.parse_infix_call(left),
            // Assignments are statements, parsed by `parse_statement_or_expression`.
            kind if is_assignment_operator(kind) => Err(ParseError::new(
                "An assignment is a statement, not an expression; it cannot be used as a value",
                self.peek().span,
            )),
            // Binary operators
            _ => self.parse_binary(left),
        }
    }

    /// `left word right`, at `word`, one of the bit functions' names (D7 of `numeric-tower`):
    /// the method call `left.word(right)`, left-associative. Its callee's span is the word's
    /// alone, which tells it from a call written with a dot ([`Expr::is_infix_call`]).
    fn parse_infix_call(&mut self, left: Expr) -> Result<Expr, ParseError> {
        let word = self.bump();
        let TokenKind::Ident(name) = word.kind else {
            unreachable!("an infix word is an identifier")
        };
        let right = self.parse_expr(Precedence::Infix)?;
        let span = left.span.merge(right.span);
        let argument_span = right.span;
        let callee = Expr::new(
            ExprKind::MemberAccess {
                target: Box::new(left),
                member: name,
                is_safe_nav: false,
            },
            word.span,
        );
        Ok(Expr::new(
            ExprKind::Call {
                callee: Box::new(callee),
                type_arguments: Vec::new(),
                args: vec![CallArg {
                    name: None,
                    value: right,
                    span: argument_span,
                    is_trailing_lambda: false,
                    is_spread: false,
                }],
            },
            span,
        ))
    }

    /// `left is Type` or `left !is Type`, at the operator (D8 of `uniform-words`). The right
    /// operand is a type, so tests chain to the left: `x is A == true` is `(x is A) == true`.
    fn parse_type_test(&mut self, left: Expr) -> Result<Expr, ParseError> {
        let operator = self.bump();
        let negated = operator.kind == TokenKind::NotIs;
        let ty = self.parse_operator_type(if negated { "!is" } else { "is" })?;
        let span = left.span.merge(ty.span);
        Ok(Expr::new(
            ExprKind::TypeTest {
                expr: Box::new(left),
                ty,
                negated,
            },
            span,
        ))
    }

    /// `left as Type`, or `left as? Type` when a `?` directly follows `as` (D7 of
    /// `uniform-words`).
    fn parse_cast(&mut self, left: Expr) -> Result<Expr, ParseError> {
        let operator = self.bump();
        let safe =
            self.peek_kind() == &TokenKind::Question && self.peek().span.start == operator.span.end;
        if safe {
            self.bump();
        }
        let ty = self.parse_operator_type(if safe { "as?" } else { "as" })?;
        let span = left.span.merge(ty.span);
        Ok(Expr::new(
            ExprKind::Cast {
                expr: Box::new(left),
                ty,
                safe,
            },
            span,
        ))
    }

    /// The type after the type test or cast operator `operator`: a token that starts no type
    /// is an error at that token, saying that a type is expected.
    fn parse_operator_type(&mut self, operator: &str) -> Result<Type, ParseError> {
        let starts_type = matches!(
            self.peek_kind(),
            TokenKind::Ident(_)
                | TokenKind::LParen
                | TokenKind::Amp
                | TokenKind::AmpAmp
                | TokenKind::Compose
                | TokenKind::Mut
                | TokenKind::Annotation { .. }
        );
        if !starts_type {
            return Err(ParseError::new(
                format!(
                    "Expected a type after '{0}', as in 'x {0} Double', found '{1}'",
                    operator,
                    self.peek_kind()
                ),
                self.peek().span,
            ));
        }
        self.parse_type()
    }

    fn parse_member_access(&mut self, left: Expr) -> Result<Expr, ParseError> {
        let is_safe_nav = self.bump().kind == TokenKind::QuestionDot;
        let (member, m_span) = self.expect_ident()?;
        let span = left.span.merge(m_span);
        Ok(Expr::new(
            ExprKind::MemberAccess {
                target: Box::new(left),
                member,
                is_safe_nav,
            },
            span,
        ))
    }

    fn parse_call(&mut self, left: Expr, type_arguments: Vec<Type>) -> Result<Expr, ParseError> {
        self.expect(TokenKind::LParen)?;
        let mut args = self.with_newlines(false, Self::parse_call_args)?;
        let end = self.expect(TokenKind::RParen)?.span;
        let mut span = left.span.merge(end);

        // Trailing lambda on call with parentheses: callee(args...) { body }
        if self.peek_kind() == &TokenKind::LBrace && !self.at_line_break() {
            let lambda = self.parse_closure()?;
            span = span.merge(lambda.span);
            args.push(CallArg {
                name: None,
                span: lambda.span,
                value: lambda,
                is_trailing_lambda: true,
                is_spread: false,
            });
        }

        Ok(Expr::new(
            ExprKind::Call {
                callee: Box::new(left),
                type_arguments,
                args,
            },
            span,
        ))
    }

    /// Call arguments up to (not including) the closing `)`.
    fn parse_call_args(&mut self) -> Result<Vec<CallArg>, ParseError> {
        let mut args = Vec::new();
        while self.peek_kind() != &TokenKind::RParen && !self.is_eof() {
            let mut name = None;
            let mut arg_start = self.peek().span;
            // Check named argument: ident = expr (`compose` is a contextual keyword)
            if matches!(self.peek_kind(), TokenKind::Ident(_) | TokenKind::Compose)
                && self.peek_ahead(1) == &TokenKind::Eq
            {
                let (n, n_span) = self.expect_ident()?;
                self.bump(); // '='
                name = Some(n);
                arg_start = n_span;
            }
            // A spread `*xs` passes a whole list to a vararg parameter (D5 of `vararg`); which
            // spreads a call accepts is the type checker's rule.
            let is_spread = self.peek_kind() == &TokenKind::Star;
            if is_spread {
                let star = self.bump().span;
                if name.is_none() {
                    arg_start = star;
                }
            }
            let value = self.parse_expr(Precedence::Lowest)?;
            let arg_span = arg_start.merge(value.span);
            args.push(CallArg {
                name,
                value,
                span: arg_span,
                is_trailing_lambda: false,
                is_spread,
            });
            if self.peek_kind() == &TokenKind::Comma {
                self.bump();
            } else {
                break;
            }
        }
        Ok(args)
    }

    fn parse_trailing_lambda_call(
        &mut self,
        left: Expr,
        type_arguments: Vec<Type>,
    ) -> Result<Expr, ParseError> {
        let lambda = self.parse_closure()?;
        let span = left.span.merge(lambda.span);
        Ok(Expr::new(
            ExprKind::Call {
                callee: Box::new(left),
                type_arguments,
                args: vec![CallArg {
                    name: None,
                    span: lambda.span,
                    value: lambda,
                    is_trailing_lambda: true,
                    is_spread: false,
                }],
            },
            span,
        ))
    }

    /// An index `target[i]` or index list `target[i, j]`, with an optional trailing comma (D9 of
    /// `operator-conventions`). `target[]` is rejected.
    fn parse_index(&mut self, left: Expr) -> Result<Expr, ParseError> {
        self.expect(TokenKind::LBracket)?;
        if self.peek_kind() == &TokenKind::RBracket {
            return Err(ParseError::new(
                "An index expression needs at least one index, as in 'm[0]' or 'm[row, column]'",
                self.peek().span,
            ));
        }
        let indices = self.with_newlines(false, |p| {
            let mut indices = vec![p.parse_expr(Precedence::Lowest)?];
            while p.peek_kind() == &TokenKind::Comma {
                p.bump();
                if p.peek_kind() == &TokenKind::RBracket {
                    break;
                }
                indices.push(p.parse_expr(Precedence::Lowest)?);
            }
            Ok(indices)
        })?;
        let end = self.expect(TokenKind::RBracket)?.span;
        let span = left.span.merge(end);
        Ok(Expr::new(
            ExprKind::Index {
                target: Box::new(left),
                indices,
            },
            span,
        ))
    }

    fn parse_binary(&mut self, left: Expr) -> Result<Expr, ParseError> {
        let op = match self.token_to_binary_op(self.peek_kind()) {
            Some(op) => op,
            None => {
                return Err(ParseError::new(
                    format!("Unexpected infix operator: '{}'", self.peek_kind()),
                    self.peek().span,
                ))
            }
        };
        let prec = self.current_precedence();
        self.bump();
        let right = self.parse_expr(prec)?;
        // Comparisons are non-associative: `a < b < c` never means anything, since `Bool` is
        // not ordered.
        if prec == Precedence::Comparison && self.current_precedence() == Precedence::Comparison {
            return Err(ParseError::new(
                "Comparisons cannot be chained; join them with '&&', as in 'a < b && b < c'",
                self.peek().span,
            ));
        }
        // Membership tests are non-associative too: `a in b in c` would test a `Bool` for
        // membership (D8 of `operator-conventions`).
        if prec == Precedence::Membership && self.current_precedence() == Precedence::Membership {
            return Err(ParseError::new(
                "Membership tests cannot be chained; parenthesize one, as in '(a in b) in c', or join them with '&&'",
                self.peek().span,
            ));
        }
        let span = left.span.merge(right.span);
        Ok(Expr::new(
            ExprKind::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            },
            span,
        ))
    }

    fn token_to_binary_op(&self, kind: &TokenKind) -> Option<BinaryOp> {
        match kind {
            TokenKind::Plus => Some(BinaryOp::Add),
            TokenKind::Minus => Some(BinaryOp::Sub),
            TokenKind::Star => Some(BinaryOp::Mul),
            TokenKind::Slash => Some(BinaryOp::Div),
            TokenKind::Percent => Some(BinaryOp::Mod),
            TokenKind::EqEq => Some(BinaryOp::Eq),
            TokenKind::BangEq => Some(BinaryOp::NotEq),
            TokenKind::EqEqEq => Some(BinaryOp::Identical),
            TokenKind::BangEqEq => Some(BinaryOp::NotIdentical),
            TokenKind::Lt => Some(BinaryOp::Lt),
            TokenKind::LtEq => Some(BinaryOp::LtEq),
            TokenKind::Gt => Some(BinaryOp::Gt),
            TokenKind::GtEq => Some(BinaryOp::GtEq),
            TokenKind::AmpAmp => Some(BinaryOp::And),
            TokenKind::PipePipe => Some(BinaryOp::Or),
            TokenKind::QuestionColon => Some(BinaryOp::Elvis),
            TokenKind::DotDot => Some(BinaryOp::Range),
            TokenKind::DotDotLess => Some(BinaryOp::HalfOpenRange),
            TokenKind::In => Some(BinaryOp::In),
            TokenKind::NotIn => Some(BinaryOp::NotIn),
            _ => None,
        }
    }

    fn parse_block_expr(&mut self) -> Result<Block, ParseError> {
        let start = self.expect(TokenKind::LBrace)?.span;
        let (statements, tail) = self.with_newlines(true, Self::parse_block_contents)?;
        let end = self.expect(TokenKind::RBrace)?.span;
        Ok(Block {
            statements,
            tail,
            span: start.merge(end),
            close_brace: end,
        })
    }

    /// The items of a block or closure body up to (not including) the closing
    /// `}`. Two items on one line must be separated by `;`. A final expression
    /// statement becomes the tail, whether or not a `;` follows it.
    fn parse_block_contents(&mut self) -> Result<(Vec<Statement>, Option<Box<Expr>>), ParseError> {
        let mut statements = Vec::new();
        loop {
            while self.peek_kind() == &TokenKind::Semicolon {
                self.bump();
            }
            if self.peek_kind() == &TokenKind::RBrace || self.is_eof() {
                break;
            }
            statements.push(self.parse_statement()?);
            if self.peek_kind() != &TokenKind::Semicolon {
                self.expect_separated("statements", "a newline or ';'")?;
            }
        }
        let tail = match statements.last().map(|s| &s.kind) {
            Some(StatementKind::Expression(_)) => match statements.pop().map(|s| s.kind) {
                Some(StatementKind::Expression(expr)) => Some(Box::new(expr)),
                _ => unreachable!("the last statement is an expression statement"),
            },
            _ => None,
        };
        Ok((statements, tail))
    }

    /// One statement: a declaration, a nested scope block, an assignment or an
    /// expression.
    fn parse_statement(&mut self) -> Result<Statement, ParseError> {
        // Annotations before a local declaration are the declaration's; before anything else
        // they annotate the statement's first expression (D5 of `kotlin-spellings`).
        let ahead = self.annotations_ahead();
        if ahead > 0 && matches!(self.peek_ahead(ahead), TokenKind::Val | TokenKind::Var) {
            let annotations = self.parse_annotations(AnnotationPlace::Local)?;
            let mut statement = self.nested(Self::parse_local_var)?;
            statement.span = annotations[0].span.merge(statement.span);
            statement.annotations = annotations;
            return Ok(statement);
        }
        // An object is declared at top level or in a class body (D10 of `data-enum-sealed`).
        if matches!(self.peek_kind(), TokenKind::Ident(word) if word == classes::OBJECT)
            && matches!(self.peek_ahead(1), TokenKind::Ident(_))
            && !self.tokens[(self.cursor + 1).min(self.tokens.len() - 1)].is_preceded_by_newline
        {
            return Err(ParseError::new(
                "Objects in a function body are not supported yet: declare the object at the top level of the file or in a class",
                self.peek().span,
            ));
        }
        // A class is declared at top level or in a class body (D1 of `classes`).
        if self.at_class_word()
            && matches!(self.peek_ahead(1), TokenKind::Ident(_))
            && !self.tokens[(self.cursor + 1).min(self.tokens.len() - 1)].is_preceded_by_newline
        {
            return Err(ParseError::new(
                "Classes in a function body are not supported yet: declare the class at the top level of the file or in another class",
                self.peek().span,
            ));
        }
        match self.peek_kind() {
            TokenKind::Val | TokenKind::Var => self.nested(Self::parse_local_var),
            TokenKind::While => self.nested(Self::parse_while),
            TokenKind::Do => self.nested(Self::parse_do_while),
            TokenKind::For => self.nested(Self::parse_for),
            // A brace at the start of a statement opens a scope, not a closure.
            TokenKind::LBrace => {
                let block = self.nested(Self::parse_block)?;
                let span = block.span;
                Ok(Statement::new(StatementKind::Expression(block), span))
            }
            _ => self.parse_assignment_or_expression(),
        }
    }

    /// An assignment `target = value`, or an expression statement. The target
    /// is parsed above assignment precedence so that `=` ends it; assignments
    /// are non-associative, so `a = b = c` is rejected.
    fn parse_assignment_or_expression(&mut self) -> Result<Statement, ParseError> {
        let is_write_through = self.peek_kind() == &TokenKind::Star;
        let start_span = self.peek().span;
        let target = if is_write_through {
            self.nested(Self::parse_deref_target)?
        } else {
            self.parse_expr(Precedence::Assign)?
        };
        if !is_assignment_operator(self.peek_kind()) || self.at_line_break() {
            if is_write_through {
                return Err(ParseError::new(DEREF_OUTSIDE_TARGET, start_span));
            }
            let span = target.span;
            return Ok(Statement::new(StatementKind::Expression(target), span));
        }
        let operator = compound_operator(&self.bump().kind); // '=' or 'op='
        let value = self.parse_expr(Precedence::Assign)?;
        if self.at_assignment_operator() {
            return Err(ParseError::new(
                "Chained assignments are not allowed; use separate statements",
                self.peek().span,
            ));
        }
        let is_place = match &target.kind {
            ExprKind::Ident(_)
            | ExprKind::This
            | ExprKind::Index { .. }
            | ExprKind::Unary {
                op: UnaryOp::Deref, ..
            } => true,
            ExprKind::MemberAccess { is_safe_nav, .. } => !is_safe_nav,
            _ => false,
        };
        if !is_place {
            return Err(ParseError::new(
                "Invalid assignment target; expected a variable, field access or index expression",
                target.span,
            ));
        }
        let span = target.span.merge(value.span);
        let kind = match operator {
            Some(operator) => StatementKind::CompoundAssign {
                operator,
                target,
                value,
            },
            None => StatementKind::Assign { target, value },
        };
        Ok(Statement::new(kind, span))
    }

    /// A write-through target `*e`, `**e`, ...: one `Deref` per `*` around an operand parsed
    /// at prefix precedence, so postfix operators bind tighter (`*r.x` is `*(r.x)`). Each `*`
    /// is one nesting level.
    fn parse_deref_target(&mut self) -> Result<Expr, ParseError> {
        let star = self.expect(TokenKind::Star)?.span;
        let inner = if self.peek_kind() == &TokenKind::Star {
            self.nested(Self::parse_deref_target)?
        } else {
            self.parse_expr(Precedence::Prefix)?
        };
        let span = star.merge(inner.span);
        Ok(Expr::new(
            ExprKind::Unary {
                op: UnaryOp::Deref,
                expr: Box::new(inner),
            },
            span,
        ))
    }

    /// The body of an `if`/`else` or `when` branch: a block when braced,
    /// otherwise a single expression, or an assignment wrapped in a block with
    /// no tail.
    fn parse_branch_body(&mut self) -> Result<Expr, ParseError> {
        if self.peek_kind() == &TokenKind::LBrace {
            return self.nested(Self::parse_block);
        }
        let statement = self.parse_assignment_or_expression()?;
        Ok(Self::statement_as_branch(statement))
    }

    /// An unbraced branch body as an expression: an expression statement is the
    /// expression itself, and anything else becomes a block with no tail.
    fn statement_as_branch(statement: Statement) -> Expr {
        match statement.kind {
            StatementKind::Expression(expr) => expr,
            kind => {
                let span = statement.span;
                Expr::new(
                    ExprKind::Block(Block {
                        statements: vec![Statement::new(kind, span)],
                        tail: None,
                        span,
                        close_brace: span,
                    }),
                    span,
                )
            }
        }
    }

    /// A parenthesized loop condition: `(condition)`.
    fn parse_loop_condition(&mut self) -> Result<Expr, ParseError> {
        self.expect(TokenKind::LParen)?;
        let condition = self.with_newlines(false, |p| p.parse_expr(Precedence::Lowest))?;
        self.expect(TokenKind::RParen)?;
        Ok(condition)
    }

    /// The body of a `while` or `for` loop: a block when braced, otherwise a
    /// single expression or assignment, as the block's only item.
    fn parse_loop_body(&mut self) -> Result<Block, ParseError> {
        if self.peek_kind() == &TokenKind::LBrace {
            return self.nested(Self::parse_block_expr);
        }
        let statement = self.parse_assignment_or_expression()?;
        let span = statement.span;
        Ok(match statement.kind {
            StatementKind::Expression(expr) => Block {
                statements: Vec::new(),
                tail: Some(Box::new(expr)),
                span,
                close_brace: span,
            },
            kind => Block {
                statements: vec![Statement::new(kind, span)],
                tail: None,
                span,
                close_brace: span,
            },
        })
    }

    /// `while (condition) body`.
    fn parse_while(&mut self) -> Result<Statement, ParseError> {
        let start = self.expect(TokenKind::While)?.span;
        let condition = self.parse_loop_condition()?;
        let body = self.parse_loop_body()?;
        let span = start.merge(body.span);
        Ok(Statement::new(
            StatementKind::While { condition, body },
            span,
        ))
    }

    /// `do { body } while (condition)`. The body must be braced.
    fn parse_do_while(&mut self) -> Result<Statement, ParseError> {
        let start = self.expect(TokenKind::Do)?.span;
        if self.peek_kind() != &TokenKind::LBrace {
            return Err(ParseError::new(
                format!(
                    "Expected '{{' after 'do'; a 'do' loop body must be braced, found '{}'",
                    self.peek_kind()
                ),
                self.peek().span,
            ));
        }
        let body = self.nested(Self::parse_block_expr)?;
        self.expect(TokenKind::While)?;
        let condition = self.parse_loop_condition()?;
        // The statement ends at the closing parenthesis, the last token consumed.
        let span = start.merge(self.tokens[self.cursor - 1].span);
        Ok(Statement::new(
            StatementKind::DoWhile { body, condition },
            span,
        ))
    }

    /// `for (variable in iterable) body`.
    fn parse_for(&mut self) -> Result<Statement, ParseError> {
        let start = self.expect(TokenKind::For)?.span;
        self.expect(TokenKind::LParen)?;
        // `for ((a, b) in xs)` (D7 of `data-enum-sealed`): a variable no source names, which
        // the body destructures first.
        let (variable, variable_span, destructured) = if self.peek_kind() == &TokenKind::LParen {
            let open = self.peek().span;
            let entries = self.parse_destructure_entries()?;
            let close = self.tokens[self.cursor - 1].span;
            (
                DESTRUCTURED_LOOP_VARIABLE.to_string(),
                open.merge(close),
                Some(entries),
            )
        } else {
            let (variable, variable_span) = self.expect_ident()?;
            (variable, variable_span, None)
        };
        self.expect(TokenKind::In)?;
        let iterable = self.with_newlines(false, |p| p.parse_expr(Precedence::Lowest))?;
        self.expect(TokenKind::RParen)?;
        let mut body = self.parse_loop_body()?;
        if let Some(entries) = &destructured {
            body.statements
                .insert(0, destructuring_of(entries, &variable, variable_span));
        }
        let span = start.merge(body.span);
        Ok(Statement::new(
            StatementKind::For {
                variable,
                variable_span,
                iterable,
                body,
                destructured,
            },
            span,
        ))
    }

    /// `break` or `continue`. Neither takes an operand, so anything after it on
    /// the same line needs a separator.
    fn parse_jump(&mut self) -> Expr {
        let token = self.bump();
        let kind = match token.kind {
            TokenKind::Break => ExprKind::Break,
            TokenKind::Continue => ExprKind::Continue,
            _ => unreachable!("parse_prefix only dispatches jumps here"),
        };
        Expr::new(kind, token.span)
    }

    /// A block in block position, as an expression.
    fn parse_block(&mut self) -> Result<Expr, ParseError> {
        let block = self.parse_block_expr()?;
        let span = block.span;
        Ok(Expr::new(ExprKind::Block(block), span))
    }

    fn parse_if(&mut self) -> Result<Expr, ParseError> {
        let start = self.expect(TokenKind::If)?.span;
        self.expect(TokenKind::LParen)?;
        let cond = self.with_newlines(false, |p| p.parse_expr(Precedence::Lowest))?;
        self.expect(TokenKind::RParen)?;
        let then_branch = self.parse_branch_body()?;

        let mut else_branch = None;
        let mut end_span = then_branch.span;

        if self.peek_kind() == &TokenKind::Else {
            self.bump();
            let els = self.parse_branch_body()?;
            end_span = els.span;
            else_branch = Some(Box::new(els));
        }

        Ok(Expr::new(
            ExprKind::If {
                cond: Box::new(cond),
                then_branch: Box::new(then_branch),
                else_branch,
            },
            start.merge(end_span),
        ))
    }

    fn parse_when(&mut self) -> Result<Expr, ParseError> {
        let start = self.expect(TokenKind::When)?.span;

        let mut subject = None;
        let target = if self.peek_kind() == &TokenKind::LParen {
            self.bump();
            let t = self.with_newlines(false, |p| {
                // `when (val name = expression)` declares its subject (D9 of `smart-casts`).
                if matches!(p.peek_kind(), TokenKind::Val | TokenKind::Var) {
                    subject = Some(Box::new(p.parse_when_subject()?));
                }
                p.parse_expr(Precedence::Lowest)
            })?;
            self.expect(TokenKind::RParen)?;
            Some(Box::new(t))
        } else if self.peek_kind() == &TokenKind::LBrace {
            None
        } else {
            return Err(ParseError::new(
                format!(
                    "Expected '(' or '{{' after 'when', found '{}'",
                    self.peek_kind()
                ),
                self.peek().span,
            ));
        };

        self.expect(TokenKind::LBrace)?;
        let has_subject = target.is_some();
        let branches = self.with_newlines(true, |p| p.parse_when_branches(has_subject))?;
        let end = self.expect(TokenKind::RBrace)?.span;

        Ok(Expr::new(
            ExprKind::When {
                subject,
                target,
                branches,
            },
            start.merge(end),
        ))
    }

    /// The declaration of a `when`'s subject up to and including its `=`: `val name =` or
    /// `val name: Type =`, as in Kotlin. `var`, a destructuring and a missing initializer are
    /// errors: the subject is one `val`, which the branches match.
    fn parse_when_subject(&mut self) -> Result<WhenSubject, ParseError> {
        const SHAPE: &str =
            "A 'when' subject declares one 'val' with an initializer, as in 'when (val x = value)'";
        if self.peek_kind() == &TokenKind::Var {
            return Err(ParseError::new(
                format!("{}; 'var' is not allowed there", SHAPE),
                self.peek().span,
            ));
        }
        self.expect(TokenKind::Val)?;
        if self.peek_kind() == &TokenKind::LParen {
            return Err(ParseError::new(
                format!("{}; a destructuring is not allowed there", SHAPE),
                self.peek().span,
            ));
        }
        let (name, span) = self.expect_ident()?;
        let mut ty = None;
        if self.peek_kind() == &TokenKind::Colon {
            self.bump();
            ty = Some(self.parse_type()?);
        }
        if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "by") {
            return Err(ParseError::new(
                format!("{}; property delegation ('by') is not allowed there", SHAPE),
                self.peek().span,
            ));
        }
        if self.peek_kind() != &TokenKind::Eq {
            return Err(ParseError::new(
                format!("{}; '{}' has none", SHAPE, name),
                self.peek().span,
            ));
        }
        self.bump();
        Ok(WhenSubject { name, ty, span })
    }

    /// `when` branches up to (not including) the closing `}`. `has_subject` tells whether
    /// branches hold patterns or, without a subject, conditions.
    fn parse_when_branches(&mut self, has_subject: bool) -> Result<Vec<WhenBranch>, ParseError> {
        let mut branches = Vec::new();
        while self.peek_kind() != &TokenKind::RBrace && !self.is_eof() {
            branches.push(self.parse_when_branch(has_subject)?);

            if self.peek_kind() == &TokenKind::Comma || self.peek_kind() == &TokenKind::Semicolon {
                self.bump();
            } else {
                self.expect_separated("'when' branches", "a newline, ',' or ';'")?;
            }
        }
        Ok(branches)
    }

    fn parse_when_branch(&mut self, has_subject: bool) -> Result<WhenBranch, ParseError> {
        let mut patterns = Vec::new();
        let b_start = self.peek().span;

        if self.peek_kind() == &TokenKind::Else {
            self.bump();
            patterns.push(WhenPattern::Else);
            if self.peek_kind() == &TokenKind::If {
                return Err(ParseError::new(
                    "An 'else' branch cannot have a guard; write the condition as a pattern or a guard of another branch",
                    self.peek().span,
                ));
            }
        } else {
            while self.peek_kind() != &TokenKind::Arrow && !self.is_eof() {
                let pattern = if has_subject {
                    self.parse_pattern(false)?
                } else {
                    self.parse_condition_pattern()?
                };
                patterns.push(WhenPattern::Pattern(pattern));
                if self.peek_kind() == &TokenKind::Comma {
                    self.bump();
                } else {
                    break;
                }
            }
            if patterns.is_empty() {
                return Err(ParseError::new(
                    "Expected a pattern or 'else' before '->' in 'when' branch",
                    b_start,
                ));
            }
        }

        let guard = if self.peek_kind() == &TokenKind::If {
            if !has_subject {
                return Err(ParseError::new(NO_SUBJECT_PATTERN, self.peek().span));
            }
            self.bump();
            Some(self.parse_expr(Precedence::Lowest)?)
        } else {
            None
        };

        self.expect(TokenKind::Arrow)?;
        let body = self.parse_branch_body()?;
        let b_end = body.span;

        Ok(WhenBranch {
            patterns,
            guard,
            body,
            span: b_start.merge(b_end),
        })
    }

    /// A branch pattern of a `when` without a subject: a condition, or a range (which the type
    /// checker rejects). `_`, bindings and guards need a subject (D2 of `payload-patterns`).
    fn parse_condition_pattern(&mut self) -> Result<Pattern, ParseError> {
        match self.peek_kind() {
            TokenKind::In => self.parse_range_pattern(),
            TokenKind::Val | TokenKind::Var => {
                Err(ParseError::new(NO_SUBJECT_PATTERN, self.peek().span))
            }
            TokenKind::NotIn | TokenKind::NotIs => {
                Err(ParseError::new(NO_SUBJECT_CONDITION, self.peek().span))
            }
            TokenKind::Ident(word)
                if word == "is" && matches!(self.peek_ahead(1), TokenKind::Ident(_)) =>
            {
                Err(ParseError::new(NO_SUBJECT_CONDITION, self.peek().span))
            }

            TokenKind::Ident(name) if name == "_" => {
                Err(ParseError::new(NO_SUBJECT_PATTERN, self.peek().span))
            }
            _ => {
                let expr = self.parse_expr(Precedence::Lowest)?;
                let span = expr.span;
                Ok(Pattern::new(PatternKind::Value(expr), span))
            }
        }
    }

    /// A pattern (D1 to D3 of `payload-patterns`): `_`, a binding `val x` or `var x`, a range
    /// `in a..b`, a constructor pattern `Name.Variant(p, ...)`, or any value expression. A nested
    /// pattern is a sub-pattern of a constructor pattern.
    fn parse_pattern(&mut self, nested: bool) -> Result<Pattern, ParseError> {
        let outer_peak = self.enter()?;
        let result = self.parse_pattern_inner(nested);
        self.exit(outer_peak);
        result
    }

    fn parse_pattern_inner(&mut self, nested: bool) -> Result<Pattern, ParseError> {
        let token = self.peek().clone();
        match &token.kind {
            TokenKind::Ident(name) if name == "_" => {
                self.bump();
                return Ok(Pattern::new(PatternKind::Wildcard, token.span));
            }
            TokenKind::Val | TokenKind::Var => {
                let is_var = token.kind == TokenKind::Var;
                self.bump();
                let (name, name_span) = self.expect_ident()?;
                return Ok(Pattern::new(
                    PatternKind::Binding { is_var, name },
                    token.span.merge(name_span),
                ));
            }
            // Kotlin's conditions at the top of a branch (D12 of `data-enum-sealed`): `in e`
            // and `!in e`, `is T` and `!is T`.
            TokenKind::In if !nested => return self.parse_membership_pattern(),
            TokenKind::In => return self.parse_range_pattern(),
            TokenKind::NotIn | TokenKind::NotIs if !nested => {
                return self.parse_membership_pattern()
            }
            TokenKind::Ident(word)
                if word == "is" && !nested && matches!(self.peek_ahead(1), TokenKind::Ident(_)) =>
            {
                return self.parse_membership_pattern();
            }
            TokenKind::Ident(_) | TokenKind::Compose if self.is_constructor_pattern_ahead() => {
                if let Some(pattern) = self.speculate(|p| p.parse_constructor_pattern(nested)) {
                    return Ok(pattern);
                }
            }
            _ => {}
        }
        let expr = self.parse_expr(Precedence::Lowest)?;
        let span = expr.span;
        Ok(Pattern::new(PatternKind::Value(expr), span))
    }

    /// Whether a dotted name followed by `(` starts here (D2). A `(` on the next line follows
    /// the name only where a line break does not end an expression: in a sub-pattern, which is
    /// inside the parentheses of its pattern, and not at the top of a branch.
    fn is_constructor_pattern_ahead(&self) -> bool {
        let line_breaks_end_expressions = self.newline_modes.last() != Some(&false);
        let mut index = self.cursor;
        loop {
            match &self.tokens[index.min(self.tokens.len() - 1)].kind {
                TokenKind::Ident(_) | TokenKind::Compose => index += 1,
                _ => return false,
            }
            let next = &self.tokens[index.min(self.tokens.len() - 1)];
            match next.kind {
                TokenKind::Dot => index += 1,
                TokenKind::LParen => {
                    return !(next.is_preceded_by_newline && line_breaks_end_expressions)
                }
                _ => return false,
            }
        }
    }

    /// A constructor pattern `Name.Variant(p, name = p, ...)`, kept only when a pattern
    /// terminator follows its `)`: `,`, `->` or `if` at the top of a branch, `,` or `)` nested.
    /// Otherwise it is an error, so that [`Self::speculate`] restores the stream and the
    /// pattern is parsed as a value expression (`g(1) + 1`, `f(x).y`).
    fn parse_constructor_pattern(&mut self, nested: bool) -> Result<Pattern, ParseError> {
        let (name, name_span) = self.expect_ident()?;
        let mut callee = Expr::new(ExprKind::Ident(name), name_span);
        while self.peek_kind() == &TokenKind::Dot {
            self.bump();
            let (member, member_span) = self.expect_ident()?;
            let span = callee.span.merge(member_span);
            callee = Expr::new(
                ExprKind::MemberAccess {
                    target: Box::new(callee),
                    member,
                    is_safe_nav: false,
                },
                span,
            );
        }
        self.expect(TokenKind::LParen)?;
        let arguments = self.with_newlines(false, Self::parse_pattern_arguments)?;
        let end = self.expect(TokenKind::RParen)?.span;
        let terminated = if nested {
            matches!(self.peek_kind(), TokenKind::Comma | TokenKind::RParen)
        } else {
            matches!(
                self.peek_kind(),
                TokenKind::Comma | TokenKind::Arrow | TokenKind::If
            )
        };
        if !terminated {
            return Err(ParseError::new(
                "not a constructor pattern",
                self.peek().span,
            ));
        }
        let span = callee.span.merge(end);
        Ok(Pattern::new(
            PatternKind::Constructor { callee, arguments },
            span,
        ))
    }

    /// The sub-patterns of a constructor pattern up to (not including) the closing `)`, each
    /// optionally named (`y = val y`), with an optional trailing comma.
    fn parse_pattern_arguments(&mut self) -> Result<Vec<PatternArgument>, ParseError> {
        let mut arguments = Vec::new();
        while self.peek_kind() != &TokenKind::RParen && !self.is_eof() {
            let mut name = None;
            let mut start = self.peek().span;
            if matches!(self.peek_kind(), TokenKind::Ident(_) | TokenKind::Compose)
                && self.peek_ahead(1) == &TokenKind::Eq
            {
                let (n, n_span) = self.expect_ident()?;
                self.bump(); // '='
                name = Some(n);
                start = n_span;
            }
            let pattern = self.parse_pattern(true)?;
            let span = start.merge(pattern.span);
            arguments.push(PatternArgument {
                name,
                pattern,
                span,
            });
            if self.peek_kind() == &TokenKind::Comma {
                self.bump();
            } else {
                break;
            }
        }
        Ok(arguments)
    }

    /// `in start..end` or `in start..<end`.
    /// A condition of Kotlin's `when` at the cursor (D12 of `data-enum-sealed`): `is T`, `!is
    /// T`, `!in e`, or `in e`, which is a range pattern when `e` is a range literal.
    fn parse_membership_pattern(&mut self) -> Result<Pattern, ParseError> {
        let start = self.bump();
        match start.kind {
            TokenKind::NotIs => {
                let ty = self.parse_operator_type("!is")?;
                let span = start.span.merge(ty.span);
                Ok(Pattern::new(
                    PatternKind::IsType { ty, negated: true },
                    span,
                ))
            }
            TokenKind::Ident(_) => {
                let ty = self.parse_operator_type("is")?;
                let span = start.span.merge(ty.span);
                Ok(Pattern::new(
                    PatternKind::IsType { ty, negated: false },
                    span,
                ))
            }
            kind => {
                let negated = kind == TokenKind::NotIn;
                let collection = self.parse_expr(Precedence::Lowest)?;
                let span = start.span.merge(collection.span);
                match collection.kind {
                    ExprKind::Binary {
                        op: op @ (BinaryOp::Range | BinaryOp::HalfOpenRange),
                        left,
                        right,
                    } if !negated => Ok(Pattern::new(
                        PatternKind::InRange {
                            start: *left,
                            end: *right,
                            end_inclusive: op == BinaryOp::Range,
                        },
                        span,
                    )),
                    _ => Ok(Pattern::new(
                        PatternKind::In {
                            collection,
                            negated,
                        },
                        span,
                    )),
                }
            }
        }
    }

    fn parse_range_pattern(&mut self) -> Result<Pattern, ParseError> {
        let start_span = self.expect(TokenKind::In)?.span;
        let range_expr = self.parse_expr(Precedence::Lowest)?;
        let span = start_span.merge(range_expr.span);
        match range_expr.kind {
            ExprKind::Binary {
                op: op @ (BinaryOp::Range | BinaryOp::HalfOpenRange),
                left,
                right,
            } => Ok(Pattern::new(
                PatternKind::InRange {
                    start: *left,
                    end: *right,
                    end_inclusive: op == BinaryOp::Range,
                },
                span,
            )),
            _ => Err(ParseError::new(
                "Expected range expression 'a..b' or 'a..<b' after 'in'",
                range_expr.span,
            )),
        }
    }

    fn parse_return(&mut self) -> Result<Expr, ParseError> {
        let mut start = self.expect(TokenKind::Return)?.span;
        // `return@label`: the label is written against the keyword, so the lexer's annotation
        // token directly after `return` is the label and never an annotation of what follows.
        let mut label = None;
        if self.peek().span.start == start.end {
            if let TokenKind::Annotation {
                target,
                name,
                arguments,
            } = self.peek_kind()
            {
                let span = self.peek().span;
                if target.is_some() || arguments.is_some() {
                    return Err(ParseError::new(
                        "Expected a label after 'return@': write 'return@label', and a space before the returned value",
                        span,
                    ));
                }
                label = Some(Box::new(ReturnLabel {
                    name: name.clone(),
                    span,
                }));
                self.bump();
                start = start.merge(span);
            }
        }
        // A value must start on the same line; anything else (`}`, `else`,
        // `,`, `)`, a newline...) ends a bare `return`.
        let has_value = !self.at_line_break() && Self::starts_expr(self.peek_kind());

        if has_value {
            let val = self.parse_expr(Precedence::Lowest)?;
            let span = start.merge(val.span);
            Ok(Expr::new(
                ExprKind::Return(label, Some(Box::new(val))),
                span,
            ))
        } else {
            Ok(Expr::new(ExprKind::Return(label, None), start))
        }
    }

    fn parse_throw(&mut self) -> Result<Expr, ParseError> {
        let start = self.expect(TokenKind::Throw)?.span;
        let value = self.parse_expr(Precedence::Lowest)?;
        let span = start.merge(value.span);
        Ok(Expr::new(ExprKind::Throw(Box::new(value)), span))
    }

    fn parse_try(&mut self) -> Result<Expr, ParseError> {
        let start = self.expect(TokenKind::Try)?.span;
        let body = self.parse_block_expr()?;
        let mut catches = Vec::new();
        let mut end_span = body.span;

        while self.peek_kind() == &TokenKind::Catch {
            let catch_start = self.bump().span;
            self.expect(TokenKind::LParen)?;
            let (name, name_span, ty) = self.with_newlines(false, |p| {
                let (name, name_span) = p.expect_ident()?;
                p.expect(TokenKind::Colon)?;
                let ty = p.parse_type()?;
                if p.peek_kind() == &TokenKind::Comma {
                    p.bump();
                }
                Ok((name, name_span, ty))
            })?;
            self.expect(TokenKind::RParen)?;
            let catch_body = self.parse_block_expr()?;
            let clause_span = catch_start.merge(catch_body.span);
            end_span = catch_body.span;
            catches.push(CatchClause {
                name,
                name_span,
                ty,
                body: catch_body,
                span: clause_span,
            });
        }

        let finally = if self.peek_kind() == &TokenKind::Finally {
            self.bump();
            let finally_body = self.parse_block_expr()?;
            end_span = finally_body.span;
            Some(Box::new(finally_body))
        } else {
            None
        };

        if catches.is_empty() && finally.is_none() {
            return Err(ParseError::new(
                "A 'try' expression must have at least one 'catch' or 'finally' clause",
                start.merge(end_span),
            ));
        }

        Ok(Expr::new(
            ExprKind::Try {
                body: Box::new(body),
                catches,
                finally,
            },
            start.merge(end_span),
        ))
    }

    fn parse_local_var(&mut self) -> Result<Statement, ParseError> {
        let start = self.peek().span;
        let is_var = match self.peek_kind() {
            TokenKind::Var => {
                self.bump();
                true
            }
            TokenKind::Val => {
                self.bump();
                false
            }
            _ => unreachable!(),
        };

        if self.peek_kind() == &TokenKind::LParen {
            return self.parse_destructure(is_var, start);
        }

        let (name, _) = self.expect_ident()?;
        let mut ty = None;
        if self.peek_kind() == &TokenKind::Colon {
            self.bump();
            ty = Some(self.parse_type()?);
        }

        let (delegate, initializer) = if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "by")
        {
            let by_span = self.bump().span;
            let expr = self.parse_initializer_with_eq_error(
                "A delegated local cannot have both 'by' and an initializer '='",
            )?;
            (Some(by_span), expr)
        } else {
            self.expect(TokenKind::Eq)?;
            let expr = self.parse_initializer()?;
            if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "by")
                && !self.at_line_break()
            {
                return Err(ParseError::new(
                    "A local declaration cannot have both an initializer '=' and a delegate ('by')",
                    self.peek().span,
                ));
            }
            (None, expr)
        };
        let span = start.merge(initializer.span);

        Ok(Statement::new(
            StatementKind::Local {
                is_var,
                name,
                ty,
                initializer,
                delegate,
            },
            span,
        ))
    }

    /// The rest of a destructuring declaration `val (field, field as name, ...) = value`, from
    /// its `(` (D13 of `payload-patterns`). `as` is a keyword only inside the list.
    fn parse_destructure(&mut self, is_var: bool, start: Span) -> Result<Statement, ParseError> {
        let entries = self.parse_destructure_entries()?;
        if self.peek_kind() == &TokenKind::Colon {
            return Err(ParseError::new(
                "A destructuring declaration takes no type annotation; its locals have the types of the fields they bind",
                self.peek().span,
            ));
        }
        if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "by") {
            return Err(ParseError::new(
                "A destructuring declaration cannot use a delegate ('by')",
                self.peek().span,
            ));
        }
        self.expect(TokenKind::Eq)?;
        let initializer = self.parse_initializer()?;
        let span = start.merge(initializer.span);
        Ok(Statement::new(
            StatementKind::Destructure {
                is_var,
                entries,
                initializer,
            },
            span,
        ))
    }

    /// A field or local name of a destructuring entry: an identifier other than `_` and `as`.
    /// The parenthesized entries of a destructuring declaration, loop variable or lambda
    /// parameter, from `(` to `)`: each `name`, `field as name`, `name: Type` or `_` (D7 of
    /// `data-enum-sealed`), with an optional trailing comma.
    pub(crate) fn parse_destructure_entries(
        &mut self,
    ) -> Result<Vec<DestructureEntry>, ParseError> {
        let open = self.expect(TokenKind::LParen)?.span;
        let entries = self.with_newlines(false, |p| {
            let mut entries = Vec::new();
            while p.peek_kind() != &TokenKind::RParen && !p.is_eof() {
                let (field, field_span) = p.destructure_name()?;
                let (name, name_span) = if p.peek_kind() == &TokenKind::Ident("as".to_string())
                    && field != "_"
                {
                    p.bump();
                    p.destructure_name()?
                } else {
                    (field.clone(), field_span)
                };
                let ty = if p.peek_kind() == &TokenKind::Colon {
                    p.bump();
                    Some(p.parse_type()?)
                } else {
                    None
                };
                entries.push(DestructureEntry {
                    field,
                    field_span,
                    name,
                    name_span,
                    ty,
                });
                match p.peek_kind() {
                    TokenKind::Comma => {
                        p.bump();
                    }
                    TokenKind::RParen => break,
                    _ => {
                        return Err(ParseError::new(
                            format!(
                                "Expected ',' or ')' after a destructuring entry, found '{}'; an entry is a name, optionally followed by 'as' and a name or by ': Type', or '_'",
                                p.peek_kind()
                            ),
                            p.peek().span,
                        ))
                    }
                }
            }
            Ok(entries)
        })?;
        let close = self.expect(TokenKind::RParen)?.span;
        if entries.is_empty() {
            return Err(ParseError::new(
                "A destructuring declaration needs at least one entry",
                open.merge(close),
            ));
        }
        Ok(entries)
    }

    fn destructure_name(&mut self) -> Result<(String, Span), ParseError> {
        let token = self.peek().clone();
        match &token.kind {
            TokenKind::Ident(name) if name == "as" => Err(ParseError::new(
                "Expected a field name before 'as' in a destructuring entry",
                token.span,
            )),
            TokenKind::Ident(_) | TokenKind::Compose => self.expect_ident(),
            _ => Err(ParseError::new(
                format!(
                    "Expected a field name in a destructuring declaration, found '{}'",
                    token.kind
                ),
                token.span,
            )),
        }
    }

    /// A declaration's initializer. It is parsed above assignment precedence, so
    /// `val a = b = c` is a chained assignment rather than `val a = (b = c)`.
    fn parse_initializer(&mut self) -> Result<Expr, ParseError> {
        self.parse_initializer_with_eq_error(
            "Chained assignments are not allowed; use separate statements",
        )
    }

    fn parse_initializer_with_eq_error(&mut self, eq_message: &str) -> Result<Expr, ParseError> {
        let initializer = self.parse_expr(Precedence::Assign)?;
        if self.peek_kind() == &TokenKind::Eq && !self.at_line_break() {
            return Err(ParseError::new(eq_message, self.peek().span));
        }
        if self.at_assignment_operator() {
            return Err(ParseError::new(
                "An assignment is a statement, not an expression; it cannot be used as a value",
                self.peek().span,
            ));
        }
        Ok(initializer)
    }
}

/// Rejects a struct field or enum payload type that stores a borrow, so no value can outlive what
/// it borrows (the zero-cost memory-safety invariant). A borrow nested in `?` or a type argument
/// (`(&String)?`, `Heap<&Int>`) is stored too. One inside a function type (`(&User) -> Unit`) is
/// not: it exists only for the duration of a call.
fn reject_stored_borrow(ty: &Type, members: &str) -> Result<(), ParseError> {
    match stored_borrow(ty) {
        Some(borrow) => Err(ParseError::new(
            format!(
                "{members} cannot have borrowed reference types ('&T' or '&mut T'), even inside '?' or a type argument; use Heap<T> or own by value (zero-cost memory-safety invariant)"
            ),
            borrow.span,
        )),
        None => Ok(()),
    }
}

/// The first borrow that a value of type `ty` would store, outside any function type.
fn stored_borrow(ty: &Type) -> Option<&Type> {
    match &ty.kind {
        TypeKind::Reference { .. } => Some(ty),
        TypeKind::Nullable(inner) => stored_borrow(inner),
        TypeKind::Named { type_args, .. } => type_args.iter().find_map(stored_borrow),
        TypeKind::Unit | TypeKind::Function { .. } | TypeKind::Star => None,
    }
}

/// Whether the written type `ty` mentions the type parameter `name`, at any depth.
fn type_mentions(ty: &Type, name: &str) -> bool {
    match &ty.kind {
        TypeKind::Named {
            name: named,
            type_args,
        } => {
            (type_args.is_empty() && named == name)
                || type_args.iter().any(|a| type_mentions(a, name))
        }
        TypeKind::Nullable(inner) | TypeKind::Reference { inner, .. } => type_mentions(inner, name),
        TypeKind::Unit | TypeKind::Star => false,
        TypeKind::Function {
            receiver,
            params,
            return_type,
            ..
        } => {
            receiver
                .as_ref()
                .is_some_and(|r| type_mentions(&r.ty, name))
                || params.iter().any(|p| type_mentions(p, name))
                || type_mentions(return_type, name)
        }
    }
}

/// `text` with its first letter in upper case.
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Whether `name` is one of the words a call is written infix with: the bit functions `shl`,
/// `shr`, `ushr`, `and`, `or` and `xor` (D7 of `numeric-tower`), and `to`, which makes a pair
/// (D16 of `kotlin-collections`).
pub fn is_infix_word(name: &str) -> bool {
    matches!(name, "shl" | "shr" | "ushr" | "and" | "or" | "xor" | "to")
}
