//! The outline of a file (D4 of `packages-and-imports`): its package declaration, its imports,
//! and the name, kind, receiver, context and visibility of each top-level declaration, read
//! from the lexer's tokens without parsing a body, an initializer or a default value.
//!
//! A package's index is the outlines of its files, so resolving a name in a package costs one
//! lexing pass per file that is not otherwise parsed. A file that is parsed anyway gets its
//! outline from its syntax tree ([`Outline::of`]), and `outline_tests.rs` holds the two roads
//! together over every source of the repository.
//!
//! The names a file mentions ([`mentions_of`]) are what it depends on (D6). Only a file that
//! is checked needs them, and such a file is parsed, so they are read from the tokens of a
//! parse ([`parse_source_with_outline`]) and are no part of an outline: a package of a
//! thousand files a program uses nine of collects the names of nine files.
//!
//! The header is read by the parser's own routines. A declaration's own header is read up to
//! its name, and the rest of it is skipped by matching brackets: it ends at the first token at
//! nesting depth 0 that follows a token able to end an expression or a type and that starts a
//! declaration. That is how the parser itself ends a top-level expression, so a continuation
//! line such as `+ internal` is not mistaken for a declaration.

use crate::error::ParseError;
use crate::parser::Parser;
use prism_ast::{
    canonical_type_name, Declaration, ImportDecl, PackageDecl, SourceFile, TypeKind, Visibility,
};
use prism_lexer::{Lexer, Token, TokenKind};

/// What a top-level declaration declares, as far as finding it by name needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum OutlineKind {
    /// A function without a receiver.
    Function,
    /// A top-level `val`.
    Value,
    /// A struct or an enum.
    Type,
    /// An extension function or property, found through its receiver.
    Extension,
}

/// One top-level declaration of an outline.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OutlinedDeclaration {
    pub name: String,
    pub kind: OutlineKind,
    /// The head name of an extension's receiver type (`List` for `List<T>`), as written but
    /// for the two spellings of `Boolean` and `Double`.
    pub receiver: Option<String>,
    /// The head name of the type of the declaration's context parameter.
    pub context: Option<String>,
    pub visibility: Visibility,
}

/// The outline of one file.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Outline {
    /// The declared package's segments, `None` for a file of the root package.
    pub package: Option<Vec<String>>,
    pub imports: Vec<ImportDecl>,
    /// The top-level declarations, in source order.
    pub declarations: Vec<OutlinedDeclaration>,
}

impl Outline {
    /// The outline of the parsed `file`.
    pub fn of(file: &SourceFile) -> Self {
        Outline {
            package: file.package.as_ref().map(|package| package.path.clone()),
            imports: file.imports.clone(),
            declarations: file.declarations.iter().map(outlined).collect(),
        }
    }
}

/// The head name of a written type, canonical for the built-in types with two spellings.
fn head_name(ty: &prism_ast::Type) -> Option<String> {
    match &ty.kind {
        TypeKind::Named { name, .. } => Some(canonical_type_name(name).to_string()),
        _ => None,
    }
}

/// The outline entry of a parsed declaration.
fn outlined(declaration: &Declaration) -> OutlinedDeclaration {
    match declaration {
        Declaration::Function(function) => OutlinedDeclaration {
            name: function.name.clone(),
            kind: match function.receiver {
                Some(_) => OutlineKind::Extension,
                None => OutlineKind::Function,
            },
            receiver: function
                .receiver
                .as_ref()
                .and_then(|receiver| head_name(&receiver.ty)),
            context: function
                .context
                .as_ref()
                .and_then(|context| head_name(&context.ty)),
            visibility: function.visibility,
        },
        Declaration::Struct(structure) => OutlinedDeclaration {
            name: structure.name.clone(),
            kind: OutlineKind::Type,
            receiver: None,
            context: None,
            visibility: structure.visibility,
        },
        Declaration::Enum(enumeration) => OutlinedDeclaration {
            name: enumeration.name.clone(),
            kind: OutlineKind::Type,
            receiver: None,
            context: None,
            visibility: enumeration.visibility,
        },
        Declaration::Var(value) => OutlinedDeclaration {
            name: value.name.clone(),
            kind: OutlineKind::Value,
            receiver: None,
            context: None,
            visibility: value.visibility,
        },
        Declaration::ExtensionProperty(property) => OutlinedDeclaration {
            name: property.name.clone(),
            kind: OutlineKind::Extension,
            receiver: head_name(&property.receiver),
            context: None,
            visibility: property.visibility,
        },
        Declaration::Class(class) => OutlinedDeclaration {
            name: class.name.clone(),
            kind: OutlineKind::Type,
            receiver: None,
            context: None,
            visibility: class.visibility,
        },
    }
}

/// The names the convention of `kind` may call without any identifier naming them (D6): an
/// operator's function, the cursor protocol of a `for` loop, the text form of a template part.
/// `++` and `--` are checked as compound assignments, so they stand for `plus` and `minus` too.
pub fn implied_names(kind: &TokenKind) -> &'static [&'static str] {
    IMPLIED[implied_group(kind)]
}

/// The names of each group of tokens, the first group being the tokens that imply none.
const IMPLIED: [&[&str]; 16] = [
    &[],
    &["plus", "unaryPlus"],
    &["minus", "unaryMinus"],
    &["inc", "plus"],
    &["dec", "minus"],
    &["times"],
    &["div"],
    &["rem"],
    &["not"],
    &["equals"],
    &["compareTo"],
    &["contains"],
    &["get", "set"],
    &["invoke"],
    &["iterator", "hasNext", "next"],
    &["toString"],
];

/// The group of [`IMPLIED`] the tokens of `kind` belong to.
fn implied_group(kind: &TokenKind) -> usize {
    match kind {
        TokenKind::Plus | TokenKind::PlusEqual => 1,
        TokenKind::Minus | TokenKind::MinusEqual => 2,
        TokenKind::PlusPlus => 3,
        TokenKind::MinusMinus => 4,
        TokenKind::Star | TokenKind::StarEqual => 5,
        TokenKind::Slash | TokenKind::SlashEqual => 6,
        TokenKind::Percent | TokenKind::PercentEqual => 7,
        TokenKind::Bang => 8,
        TokenKind::EqEq | TokenKind::BangEq => 9,
        TokenKind::Lt | TokenKind::LtEq | TokenKind::Gt | TokenKind::GtEq => 10,
        TokenKind::In | TokenKind::NotIn => 11,
        TokenKind::LBracket => 12,
        // A call is written with parentheses or with a trailing lambda alone (`twice { 21 }`).
        TokenKind::LParen | TokenKind::LBrace => 13,
        TokenKind::For => 14,
        TokenKind::TemplateStart => 15,
        _ => 0,
    }
}

/// The word of the `compose` modifier, which the lexer gives a token of its own and the parser
/// also reads as an identifier.
const COMPOSE: &str = "compose";

/// The names `tokens` mention, sorted and distinct: every identifier and template name, and
/// the names their operators stand for. `print` and `println` write the text form of their
/// argument, so they stand for `toString` too. One pass, one hash insertion per identifier.
pub fn mentions_of(tokens: &[Token]) -> Vec<String> {
    let mut names: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut groups = [false; IMPLIED.len()];
    for token in tokens {
        match &token.kind {
            TokenKind::Ident(name) | TokenKind::TemplateName(name) => {
                names.insert(name);
            }
            // `!is` is one token, and where an operand starts it is `!` before the name
            // `is` (D8 of `uniform-words`): it may mention both.
            TokenKind::NotIs => {
                names.insert("is");
                groups[implied_group(&TokenKind::Bang)] = true;
            }
            // The modifier's word is also a name, wherever the parser reads an identifier.
            TokenKind::Compose => {
                names.insert(COMPOSE);
            }
            other => groups[implied_group(other)] = true,
        }
    }
    if names.contains("print") || names.contains("println") {
        groups[implied_group(&TokenKind::TemplateStart)] = true;
    }
    for (group, _) in groups.iter().enumerate().filter(|(_, seen)| **seen) {
        names.extend(IMPLIED[group]);
    }
    let mut mentions: Vec<String> = names.into_iter().map(str::to_string).collect();
    mentions.sort_unstable();
    mentions
}

/// The outline of `source`, read without parsing a body. It fails (`E2001`) when the header
/// does not parse or when the top-level declarations cannot be delimited: brackets that do not
/// balance, or text at top level that begins no declaration. An error inside a body that leaves
/// the brackets balanced is not an error of the outline: the file reports it when it is parsed.
pub fn outline(source: &str) -> Result<Outline, ParseError> {
    let tokens = Lexer::new(source).tokenize_all();
    let mut parser = Parser::new(tokens);
    let header = parser
        .parse_header()
        .map_err(|error| Parser::surface_lexer_error_at(&parser.remaining_tokens()[0], error))?;
    let tokens = parser.remaining_tokens();
    let declarations = Scanner { tokens, at: 0 }.declarations()?;
    Ok(Outline {
        package: header.package.map(|PackageDecl { path, .. }| path),
        imports: header.imports,
        declarations,
    })
}

/// A parsed file with what resolving its names needs: its outline, and the names its
/// declarations mention ([`mentions_of`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlinedSource {
    pub file: SourceFile,
    pub outline: Outline,
    /// The distinct names mentioned after the file's header, sorted.
    pub mentions: Vec<String>,
}

/// [`crate::parse_source`], also giving the file's outline and mentions, with the source lexed
/// once.
pub fn parse_source_with_outline(source: &str) -> Result<OutlinedSource, ParseError> {
    let mut parser = Parser::from_source(source);
    let (file, mentions) = parser.parse_source_file_with_mentions()?;
    let outline = Outline::of(&file);
    Ok(OutlinedSource {
        file,
        outline,
        mentions,
    })
}

/// The word that starts a class declaration where a declaration may start (D1 of `classes`).
const CLASS: &str = "class";

/// The words that are modifiers of a declaration only where one may start.
fn is_modifier_word(word: &str) -> bool {
    matches!(
        word,
        "internal" | "const" | "external" | "intrinsic" | "operator" | "consuming"
    )
}

/// Whether a token of `kind` can be the last of an expression, a type or a declaration, so that
/// a declaration may start after it.
fn can_end(kind: &TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Ident(_)
            | TokenKind::Int(_)
            | TokenKind::Float(_)
            | TokenKind::String(_)
            | TokenKind::Char(_)
            | TokenKind::True
            | TokenKind::False
            | TokenKind::Null
            | TokenKind::This
            | TokenKind::RParen
            | TokenKind::RBracket
            | TokenKind::RBrace
            | TokenKind::Gt
            | TokenKind::Question
            | TokenKind::PlusPlus
            | TokenKind::MinusMinus
            | TokenKind::TemplateEnd
            | TokenKind::Break
            | TokenKind::Continue
            | TokenKind::Return
            // `compose` may name a parameter (`g(compose = 1)`).
            | TokenKind::Compose
    )
}

/// The scan of a file's declarations, after its header.
struct Scanner<'t> {
    tokens: &'t [Token],
    at: usize,
}

impl Scanner<'_> {
    fn kind(&self, at: usize) -> &TokenKind {
        &self.tokens[at.min(self.tokens.len() - 1)].kind
    }

    fn error(&self, at: usize, message: impl Into<String>) -> ParseError {
        let token = &self.tokens[at.min(self.tokens.len() - 1)];
        Parser::surface_lexer_error_at(token, ParseError::new(message, token.span))
    }

    /// Whether a declaration starts at `at`: after any annotations, a visibility, a modifier,
    /// a context parameter or a declaration keyword. An accessor's annotation
    /// (`@Composable get()`) starts none.
    fn starts_declaration(&self, mut at: usize) -> bool {
        while matches!(self.kind(at), TokenKind::Annotation { .. }) {
            at += 1;
        }
        match self.kind(at) {
            TokenKind::Public
            | TokenKind::Private
            | TokenKind::Package
            | TokenKind::Fun
            | TokenKind::Val
            | TokenKind::Var
            | TokenKind::Struct
            | TokenKind::Enum
            | TokenKind::Compose
            | TokenKind::Mut => true,
            TokenKind::Ident(word) if word == "context" => self.kind(at + 1) == &TokenKind::LParen,
            // `class Name` (D1 of `classes`): the word is a name everywhere else.
            TokenKind::Ident(word) if word == CLASS => {
                matches!(self.kind(at + 1), TokenKind::Ident(_))
            }
            TokenKind::Ident(word) => is_modifier_word(word),
            _ => false,
        }
    }

    /// Whether the token at `at` starts a line with something that continues no expression,
    /// type or accessor list: a name, a literal or a statement keyword. After a token that can
    /// end a declaration it is text of the top level, where only a declaration may stand.
    fn starts_statement(&self, at: usize) -> bool {
        match self.kind(at) {
            // An accessor of an extension property, on its own line.
            TokenKind::Ident(word) if word == "get" || word == "set" => {
                self.kind(at + 1) != &TokenKind::LParen
            }
            TokenKind::Ident(_)
            | TokenKind::Int(_)
            | TokenKind::Float(_)
            | TokenKind::String(_)
            | TokenKind::Char(_)
            | TokenKind::True
            | TokenKind::False
            | TokenKind::Null
            | TokenKind::This
            | TokenKind::TemplateStart
            | TokenKind::If
            | TokenKind::When
            | TokenKind::While
            | TokenKind::Do
            | TokenKind::For
            | TokenKind::Return
            | TokenKind::Break
            | TokenKind::Continue
            | TokenKind::Import => true,
            _ => false,
        }
    }

    /// Whether the token at `at` can be the last of an expression, a type or a declaration
    /// ([`can_end`]). A `!is` can when an operand starts there, since it is then `!` before
    /// the name `is`, which the parser splits it into (D8 of `uniform-words`); after an
    /// operand it is the infix test, which a type follows.
    fn can_end_at(&self, at: usize) -> bool {
        match self.kind(at) {
            TokenKind::NotIs => at == 0 || !can_end(self.kind(at - 1)),
            kind => can_end(kind),
        }
    }

    /// Whether the declaration being skipped ends before the token at `at`, which is at depth
    /// 0: it follows a token that can end the declaration and starts another one, on a new line
    /// or with a keyword no expression holds; or it starts a line no expression continues on,
    /// which the next declaration then reports.
    fn ends_before(&self, at: usize) -> bool {
        if at == 0 || !self.can_end_at(at - 1) {
            return false;
        }
        if !self.starts_declaration(at) {
            return self.tokens[at].is_preceded_by_newline && self.starts_statement(at);
        }
        self.tokens[at].is_preceded_by_newline
            || matches!(
                self.kind(at),
                TokenKind::Public
                    | TokenKind::Private
                    | TokenKind::Fun
                    | TokenKind::Val
                    | TokenKind::Var
                    | TokenKind::Struct
                    | TokenKind::Enum
            )
    }

    fn declarations(mut self) -> Result<Vec<OutlinedDeclaration>, ParseError> {
        let mut declarations = Vec::new();
        while self.kind(self.at) != &TokenKind::Eof {
            declarations.push(self.declaration()?);
        }
        Ok(declarations)
    }

    /// Skips a bracketed group that opens at the cursor, leaving the cursor after its close.
    fn skip_group(&mut self) -> Result<(), ParseError> {
        let open = self.at;
        let mut depth = 0usize;
        loop {
            match self.kind(self.at) {
                TokenKind::LParen
                | TokenKind::LBracket
                | TokenKind::LBrace
                | TokenKind::TemplateStart
                | TokenKind::TemplateExpressionStart => depth += 1,
                TokenKind::RParen
                | TokenKind::RBracket
                | TokenKind::RBrace
                | TokenKind::TemplateEnd
                | TokenKind::TemplateExpressionEnd => depth -= 1,
                TokenKind::Eof => {
                    return Err(self.error(
                        open,
                        format!(
                            "'{}' is never closed, so the declarations of this file cannot be told apart",
                            self.kind(open)
                        ),
                    ))
                }
                _ => {}
            }
            self.at += 1;
            if depth == 0 {
                return Ok(());
            }
        }
    }

    /// Skips a `<...>` list at the cursor, of type parameters or of a receiver's type
    /// arguments.
    fn skip_angles(&mut self) -> Result<(), ParseError> {
        let open = self.at;
        let mut depth = 0usize;
        loop {
            match self.kind(self.at) {
                TokenKind::Lt => depth += 1,
                TokenKind::Gt => depth -= 1,
                // `>=` closes a list written against `=`, which no header holds; a shift-like
                // run of `>` is one token per `>`.
                TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => {
                    self.skip_group()?;
                    continue;
                }
                TokenKind::Eof => {
                    return Err(self.error(open, "'<' is never closed by '>'"));
                }
                _ => {}
            }
            self.at += 1;
            if depth == 0 {
                return Ok(());
            }
        }
    }

    fn ident(&mut self, what: &str) -> Result<String, ParseError> {
        match self.kind(self.at) {
            TokenKind::Ident(name) => {
                let name = name.clone();
                self.at += 1;
                Ok(name)
            }
            // As the parser's `expect_ident` reads it: a declaration may be named `compose`.
            TokenKind::Compose => {
                self.at += 1;
                Ok(COMPOSE.to_string())
            }
            other => Err(self.error(self.at, format!("Expected {}, found '{}'", what, other))),
        }
    }

    /// A name, or a receiver type, a dot and a name: what follows `fun`, `val` or `var` and
    /// their type parameters.
    fn receiver_and_name(&mut self) -> Result<(Option<String>, String), ParseError> {
        let first = self.ident("a name")?;
        if self.kind(self.at) == &TokenKind::Lt {
            self.skip_angles()?;
        }
        if self.kind(self.at) == &TokenKind::Dot {
            self.at += 1;
            let name = self.ident("a name after the receiver type")?;
            return Ok((Some(canonical_type_name(&first).to_string()), name));
        }
        Ok((None, first))
    }

    fn declaration(&mut self) -> Result<OutlinedDeclaration, ParseError> {
        while matches!(self.kind(self.at), TokenKind::Annotation { .. }) {
            self.at += 1;
        }
        // `context(name: Type)`, before every modifier.
        let mut context = None;
        if matches!(self.kind(self.at), TokenKind::Ident(word) if word == "context")
            && self.kind(self.at + 1) == &TokenKind::LParen
        {
            if let (TokenKind::Ident(_), TokenKind::Colon, TokenKind::Ident(head)) = (
                self.kind(self.at + 2),
                self.kind(self.at + 3),
                self.kind(self.at + 4),
            ) {
                context = Some(canonical_type_name(head).to_string());
            }
            self.at += 1;
            self.skip_group()?;
        }
        let mut visibility = Visibility::Private;
        loop {
            match self.kind(self.at) {
                TokenKind::Public => visibility = Visibility::Public,
                TokenKind::Package => visibility = Visibility::Package,
                TokenKind::Private => visibility = Visibility::Private,
                TokenKind::Ident(word) if word == "internal" => visibility = Visibility::Internal,
                TokenKind::Compose | TokenKind::Mut => {}
                TokenKind::Ident(word) if is_modifier_word(word) => {}
                _ => break,
            }
            self.at += 1;
        }
        let keyword = self.at;
        let (kind, receiver, name) = match self.kind(keyword) {
            TokenKind::Fun | TokenKind::Val | TokenKind::Var => {
                self.at += 1;
                if self.kind(self.at) == &TokenKind::Lt {
                    self.skip_angles()?;
                }
                let (receiver, name) = self.receiver_and_name()?;
                let kind = match (&receiver, self.kind(keyword)) {
                    (Some(_), _) => OutlineKind::Extension,
                    (None, TokenKind::Fun) => OutlineKind::Function,
                    (None, _) => OutlineKind::Value,
                };
                (kind, receiver, name)
            }
            TokenKind::Struct | TokenKind::Enum => {
                self.at += 1;
                (OutlineKind::Type, None, self.ident("a type name")?)
            }
            TokenKind::Ident(word) if word == CLASS => {
                self.at += 1;
                let name = self.ident("a class name")?;
                // `private constructor(...)`: the visibility is the constructor's and starts
                // no declaration.
                let visibility = matches!(
                    self.kind(self.at),
                    TokenKind::Public | TokenKind::Private | TokenKind::Package
                ) || matches!(self.kind(self.at), TokenKind::Ident(word) if word == "internal");
                let word = self.at + usize::from(visibility);
                if matches!(self.kind(word), TokenKind::Ident(word) if word == "constructor") {
                    self.at = word + 1;
                }
                (OutlineKind::Type, None, name)
            }
            other => {
                return Err(self.error(
                    keyword,
                    format!(
                        "Expected declaration (fun, struct, enum, val), found '{}'",
                        other
                    ),
                ))
            }
        };
        // The rest of the declaration: its parameters, types, body, initializer or accessors.
        loop {
            match self.kind(self.at) {
                TokenKind::Eof => break,
                TokenKind::LParen
                | TokenKind::LBracket
                | TokenKind::LBrace
                | TokenKind::TemplateStart
                | TokenKind::TemplateExpressionStart => self.skip_group()?,
                TokenKind::RParen
                | TokenKind::RBracket
                | TokenKind::RBrace
                | TokenKind::TemplateEnd
                | TokenKind::TemplateExpressionEnd => {
                    return Err(self.error(
                        self.at,
                        format!(
                            "'{}' closes nothing, so the declarations of this file cannot be told apart",
                            self.kind(self.at)
                        ),
                    ))
                }
                _ if self.ends_before(self.at) => break,
                _ => self.at += 1,
            }
        }
        Ok(OutlinedDeclaration {
            name,
            kind,
            receiver,
            context,
            visibility,
        })
    }
}
