//! Class declarations (D1 of `classes`): the header, the primary constructor's parameters and
//! the members of a class body.
//!
//! `class`, `init`, `constructor`, `get`, `set` and `field` are no keywords: each is read as
//! its construct only where a declaration, a member or an accessor may start, and is an
//! identifier everywhere else.

use super::{AnnotationPlace, Parser};
use crate::error::ParseError;
use prism_ast::*;
use prism_lexer::TokenKind;

/// The word that starts a class declaration where a declaration may start.
pub(super) const CLASS: &str = "class";
/// The word that starts an initializer block where a member may start.
const INIT: &str = "init";
/// The word that starts a constructor where a member may start or before a primary
/// constructor's parameter list.
const CONSTRUCTOR: &str = "constructor";
/// The name of the backing field in an accessor.
const FIELD: &str = "field";

/// The modifiers of Kotlin that a class or a member cannot take yet, each with what it is
/// called in the error.
const UNSUPPORTED_MODIFIERS: &[(&str, &str)] = &[
    ("open", "'open' classes and members"),
    ("abstract", "'abstract' classes and members"),
    ("sealed", "'sealed' classes"),
    ("data", "'data' classes"),
    ("value", "'value' classes"),
    ("inner", "'inner' classes"),
    ("annotation", "'annotation' classes"),
    ("override", "'override'"),
    ("protected", "'protected'"),
    ("lateinit", "'lateinit'"),
    ("inline", "'inline'"),
    ("infix", "'infix'"),
    ("suspend", "'suspend'"),
    ("companion", "'companion object'"),
    ("object", "'object' declarations"),
];

/// The error for a form of Kotlin's classes that a later change brings.
fn not_supported_yet(what: &str, span: Span) -> ParseError {
    ParseError::new(format!("{} are not supported yet", what), span)
}

impl Parser {
    /// Whether the word `class` stands at the cursor.
    pub(super) fn at_class_word(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Ident(word) if word == CLASS)
    }

    /// The modifier of [`UNSUPPORTED_MODIFIERS`] at the cursor, when a class or a member
    /// follows it: the error naming it.
    pub(super) fn unsupported_class_modifier(&self) -> Option<ParseError> {
        let TokenKind::Ident(word) = self.peek_kind() else {
            return None;
        };
        let (_, what) = UNSUPPORTED_MODIFIERS
            .iter()
            .find(|(modifier, _)| modifier == word)?;
        Some(not_supported_yet(&capitalized(what), self.peek().span))
    }

    /// Whether one of [`UNSUPPORTED_MODIFIERS`] stands at the cursor before something a
    /// declaration continues with: `class`, another modifier, `fun`, `val` or `var`, or, for
    /// `object` and `companion`, a name or a brace.
    pub(super) fn at_unsupported_class_modifier(&self) -> bool {
        let TokenKind::Ident(word) = self.peek_kind() else {
            return false;
        };
        if !UNSUPPORTED_MODIFIERS
            .iter()
            .any(|(modifier, _)| modifier == word)
        {
            return false;
        }
        match self.peek_ahead(1) {
            TokenKind::Fun | TokenKind::Val | TokenKind::Var | TokenKind::Enum => true,
            TokenKind::LBrace => word == "object" || word == "companion",
            TokenKind::Ident(next) => {
                next == CLASS
                    || word == "object"
                    || word == "companion"
                    || UNSUPPORTED_MODIFIERS
                        .iter()
                        .any(|(modifier, _)| modifier == next)
            }
            _ => false,
        }
    }

    /// A class declaration from the word `class` on. `outer` is the qualified name of the
    /// class whose body holds it.
    pub(super) fn parse_class(
        &mut self,
        visibility: Visibility,
        visibility_written: bool,
        outer: Option<&str>,
        start_span: Span,
    ) -> Result<ClassDecl, ParseError> {
        let class_span = self.bump().span; // `class`
        if !matches!(self.peek_kind(), TokenKind::Ident(_)) || self.at_line_break() {
            return Err(ParseError::new(
                "A class needs a name: 'class Name'",
                class_span,
            ));
        }
        let (name, name_span) = self.expect_ident()?;
        let qualified_name = match outer {
            Some(outer) => format!("{}.{}", outer, name),
            None => name.clone(),
        };
        if self.peek_kind() == &TokenKind::Lt {
            return Err(not_supported_yet(
                "Type parameters on a class",
                self.peek().span,
            ));
        }
        let mut end_span = name_span;

        // The primary constructor: `(parameters)`, or `[visibility] constructor(parameters)`.
        let constructor_start = self.peek().span;
        let mut constructor_visibility = None;
        let mut has_keyword = false;
        if !self.at_line_break() {
            let ahead = usize::from(self.at_member_visibility().is_some());
            if matches!(self.peek_ahead(ahead), TokenKind::Ident(word) if word == CONSTRUCTOR) {
                if ahead == 1 {
                    constructor_visibility = self.at_member_visibility();
                    self.bump();
                }
                self.bump(); // `constructor`
                has_keyword = true;
                if self.peek_kind() != &TokenKind::LParen {
                    return Err(ParseError::new(
                        "Expected '(' after 'constructor': a primary constructor is written 'class Name constructor(parameters)'",
                        self.peek().span,
                    ));
                }
            }
        }
        let constructor =
            if self.peek_kind() == &TokenKind::LParen && (has_keyword || !self.at_line_break()) {
                self.bump();
                let params = self.with_newlines(false, Self::parse_constructor_params)?;
                let rparen = self.expect(TokenKind::RParen)?.span;
                end_span = rparen;
                Some(PrimaryConstructor {
                    visibility: constructor_visibility,
                    has_keyword,
                    params,
                    span: constructor_start.merge(rparen),
                })
            } else {
                None
            };
        if self.peek_kind() == &TokenKind::Colon && !self.at_line_break() {
            return Err(not_supported_yet("Supertypes", self.peek().span));
        }

        let mut members = Vec::new();
        let has_body = self.peek_kind() == &TokenKind::LBrace;
        if has_body {
            self.bump();
            self.with_newlines(true, |parser| {
                while parser.peek_kind() != &TokenKind::RBrace && !parser.is_eof() {
                    members.push(parser.parse_class_member(&qualified_name)?);
                    if parser.peek_kind() == &TokenKind::Semicolon {
                        parser.bump();
                    } else {
                        parser.expect_separated("class members", "a newline or ';'")?;
                    }
                }
                Ok(())
            })?;
            end_span = self.expect(TokenKind::RBrace)?.span;
        }
        Ok(ClassDecl {
            annotations: Vec::new(),
            visibility,
            visibility_written,
            name,
            qualified_name,
            name_span,
            constructor,
            has_body,
            members,
            span: start_span.merge(end_span),
        })
    }

    /// The visibility modifier at the cursor in a class header or body, where no member and
    /// no parameter starts with a name: a keyword, or the word `internal`.
    fn at_member_visibility(&self) -> Option<Visibility> {
        match self.peek_kind() {
            TokenKind::Ident(word) if word == super::INTERNAL => Some(Visibility::Internal),
            other => Self::visibility_of(other),
        }
    }

    /// Takes the visibility modifier at the cursor, if one stands there, rejecting a second
    /// one.
    fn parse_member_visibility(&mut self) -> Result<Option<Visibility>, ParseError> {
        let Some(visibility) = self.at_member_visibility() else {
            return Ok(None);
        };
        self.bump();
        if self.at_member_visibility().is_some() {
            return Err(ParseError::new(
                "A member takes one visibility modifier: 'public', 'internal', 'package' or 'private'",
                self.peek().span,
            ));
        }
        Ok(Some(visibility))
    }

    /// The parameters of a primary constructor up to (not including) the closing `)`: each a
    /// function parameter, optionally preceded by a visibility and `val` or `var`.
    fn parse_constructor_params(&mut self) -> Result<Vec<ConstructorParam>, ParseError> {
        let mut params: Vec<ConstructorParam> = Vec::new();
        // Kept as the list grows, as in `parse_params`: asking the list for each parameter
        // costs `n^2`.
        let mut has_vararg = false;
        while self.peek_kind() != &TokenKind::RParen && !self.is_eof() {
            let start = self.peek().span;
            // Annotations of a property parameter stand before its modifiers.
            let ahead = self.annotations_ahead();
            let annotated_property = ahead > 0
                && matches!(
                    self.peek_ahead(ahead),
                    TokenKind::Val | TokenKind::Var | TokenKind::Private | TokenKind::Public
                );
            let leading = if annotated_property {
                self.parse_annotations(AnnotationPlace::Parameter)?
            } else {
                Vec::new()
            };
            let visibility = self.parse_member_visibility()?;
            let property = match self.peek_kind() {
                TokenKind::Val | TokenKind::Var => {
                    let is_var = self.bump().kind == TokenKind::Var;
                    Some(PropertyModifier { is_var, visibility })
                }
                _ if visibility.is_some() => {
                    return Err(ParseError::new(
                        "A visibility modifier before a constructor parameter is followed by 'val' or 'var', which make it a property, as in 'private val id: Int'",
                        self.peek().span,
                    ));
                }
                _ => None,
            };
            if property.is_some() && self.at_vararg_modifier() {
                return Err(not_supported_yet("'vararg' properties", self.peek().span));
            }
            let mut param = self.parse_param(has_vararg)?;
            has_vararg |= param.is_vararg;
            // A `val` or `var` parameter is stored in the object, which may outlive what a
            // borrow refers to; a plain parameter lives for the construction only.
            if property.is_some() {
                super::reject_stored_borrow(&param.ty, "Properties")?;
            }
            if !leading.is_empty() {
                let mut annotations = leading;
                annotations.append(&mut param.annotations);
                param.annotations = annotations;
            }
            let span = start.merge(param.span);
            params.push(ConstructorParam {
                property,
                param,
                span,
            });
            if self.peek_kind() == &TokenKind::Comma {
                self.bump();
            } else {
                break;
            }
        }
        Ok(params)
    }

    /// One member of the body of the class `class`: a property, an initializer block, a
    /// function, a secondary constructor or a nested class.
    fn parse_class_member(&mut self, class: &str) -> Result<ClassMember, ParseError> {
        let annotations = self.parse_annotations(AnnotationPlace::Declaration)?;
        let composable = Self::composable_annotation(&annotations)?;
        let start_span = annotations
            .first()
            .map_or(self.peek().span, |annotation| annotation.span);
        if let Some(error) = self.unsupported_class_modifier() {
            return Err(error);
        }
        let visibility = self.parse_member_visibility()?;
        if let Some(error) = self.unsupported_class_modifier() {
            return Err(error);
        }
        if self.peek_kind() == &TokenKind::Enum {
            return Err(not_supported_yet("'enum' classes", self.peek().span));
        }
        let no_modifiers = |what: &str, parser: &Self| -> Result<(), ParseError> {
            if let Some(span) = composable {
                return Err(Self::composable_marks_nothing(span));
            }
            if let Some(annotation) = annotations.first() {
                return Err(ParseError::new(
                    format!("{} takes no annotation", what),
                    annotation.span,
                ));
            }
            let _ = parser;
            Ok(())
        };

        match self.peek_kind().clone() {
            TokenKind::Ident(word) if word == INIT && self.peek_ahead(1) == &TokenKind::LBrace => {
                no_modifiers("An initializer block", self)?;
                if visibility.is_some() {
                    return Err(ParseError::new(
                        "An initializer block takes no visibility modifier",
                        start_span,
                    ));
                }
                let init_span = self.bump().span;
                let block = self.parse_block_expr()?;
                let span = init_span.merge(block.span);
                Ok(ClassMember::Init(InitBlock { block, span }))
            }
            TokenKind::Ident(word) if word == CONSTRUCTOR => {
                if let Some(span) = composable {
                    return Err(Self::composable_marks_nothing(span));
                }
                let mut constructor = self.parse_secondary_constructor(visibility, start_span)?;
                constructor.annotations = annotations;
                Ok(ClassMember::Constructor(constructor))
            }
            TokenKind::Ident(word) if word == CLASS => {
                if let Some(span) = composable {
                    return Err(Self::composable_marks_nothing(span));
                }
                let mut nested = self.parse_class(
                    visibility.unwrap_or(Visibility::Public),
                    visibility.is_some(),
                    Some(class),
                    start_span,
                )?;
                nested.annotations = annotations;
                Ok(ClassMember::Class(nested))
            }
            TokenKind::Fun | TokenKind::Ident(_)
                if self.peek_kind() == &TokenKind::Fun
                    || matches!(self.peek_kind(), TokenKind::Ident(word) if word == "operator") =>
            {
                let operator = self.parse_operator_modifier()?;
                if self.peek_kind() != &TokenKind::Fun {
                    return Err(ParseError::new(
                        format!(
                            "Expected 'fun' after 'operator', found '{}'",
                            self.peek_kind()
                        ),
                        self.peek().span,
                    ));
                }
                let fun_span = self.peek().span;
                if self.peek_ahead(1) == &TokenKind::Lt {
                    return Err(not_supported_yet(
                        "Type parameters on a member function",
                        self.peek_ahead_span(1),
                    ));
                }
                let mut function = self.parse_function(
                    visibility.unwrap_or(Visibility::Public),
                    composable.is_some(),
                    None,
                    None,
                    start_span,
                )?;
                if let Some(receiver) = &function.receiver {
                    return Err(not_supported_yet(
                        "Members with a receiver (extensions declared in a class)",
                        receiver.span,
                    ));
                }
                let _ = fun_span;
                function.is_operator = operator.is_some();
                function.annotations = annotations;
                Ok(ClassMember::Function(MemberFunction {
                    visibility_written: visibility.is_some(),
                    function,
                }))
            }
            TokenKind::Val | TokenKind::Var => {
                if let Some(span) = composable {
                    return Err(Self::composable_marks_nothing(span));
                }
                let mut property = self.parse_member_property(visibility, start_span)?;
                property.annotations = annotations;
                Ok(ClassMember::Property(property))
            }
            other => Err(ParseError::new(
                format!(
                    "Expected a member of the class (val, var, fun, init, constructor, class), found '{}'",
                    other
                ),
                self.peek().span,
            )),
        }
    }

    /// The span of the token `ahead` tokens after the cursor.
    fn peek_ahead_span(&self, ahead: usize) -> Span {
        let at = (self.cursor + ahead).min(self.tokens.len() - 1);
        self.tokens[at].span
    }

    /// A secondary constructor from the word `constructor` on:
    /// `constructor(parameters) : this(arguments) { ... }`.
    fn parse_secondary_constructor(
        &mut self,
        visibility: Option<Visibility>,
        start_span: Span,
    ) -> Result<SecondaryConstructor, ParseError> {
        self.bump(); // `constructor`
        if self.peek_kind() != &TokenKind::LParen {
            return Err(ParseError::new(
                "Expected '(' after 'constructor': a secondary constructor is written 'constructor(parameters) : this(arguments) { ... }'",
                self.peek().span,
            ));
        }
        self.bump();
        let params = self.with_newlines(false, Self::parse_params)?;
        let mut end_span = self.expect(TokenKind::RParen)?.span;
        let mut delegation = None;
        if self.peek_kind() == &TokenKind::Colon {
            self.bump();
            if self.peek_kind() != &TokenKind::This {
                return Err(match self.peek_kind() {
                    TokenKind::Ident(word) if word == "super" => {
                        not_supported_yet("Supertypes", self.peek().span)
                    }
                    other => ParseError::new(
                        format!(
                            "Expected 'this(arguments)' after ':' in a secondary constructor, found '{}'",
                            other
                        ),
                        self.peek().span,
                    ),
                });
            }
            let this_span = self.bump().span;
            self.expect(TokenKind::LParen)?;
            let args = self.with_newlines(false, Self::parse_call_args)?;
            let rparen = self.expect(TokenKind::RParen)?.span;
            end_span = rparen;
            delegation = Some((args, this_span.merge(rparen)));
        }
        let body = if self.peek_kind() == &TokenKind::LBrace && !self.at_line_break() {
            let block = self.parse_block_expr()?;
            end_span = block.span;
            Some(block)
        } else {
            None
        };
        Ok(SecondaryConstructor {
            annotations: Vec::new(),
            visibility,
            params,
            delegation,
            body,
            span: start_span.merge(end_span),
        })
    }

    /// A member property from `val` or `var` on: its name, its type, its initializer and its
    /// accessors.
    fn parse_member_property(
        &mut self,
        visibility: Option<Visibility>,
        start_span: Span,
    ) -> Result<PropertyDecl, ParseError> {
        if self.at_extension_property() {
            return Err(not_supported_yet(
                "Members with a receiver (extensions declared in a class)",
                self.peek_ahead_span(1),
            ));
        }
        let is_var = self.bump().kind == TokenKind::Var;
        let (name, name_span) = self.expect_ident()?;
        let mut end_span = name_span;
        let mut ty = None;
        if self.peek_kind() == &TokenKind::Colon {
            self.bump();
            let parsed = self.parse_type()?;
            super::reject_stored_borrow(&parsed, "Properties")?;
            end_span = parsed.span;
            ty = Some(parsed);
        }
        if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "by")
            && !self.at_line_break()
        {
            return Err(not_supported_yet(
                "Property delegates ('by')",
                self.peek().span,
            ));
        }
        let mut initializer = None;
        if self.peek_kind() == &TokenKind::Eq && !self.at_line_break() {
            self.bump();
            let value = self.parse_initializer()?;
            end_span = value.span;
            initializer = Some(value);
        }

        let mut getter: Option<Getter> = None;
        let mut setter: Option<PropertySetter> = None;
        let mut getter_first = true;
        let mut uses_field = false;
        loop {
            let ahead = self.annotations_ahead();
            let has_visibility = match self.peek_ahead(ahead) {
                TokenKind::Ident(word) if word == super::INTERNAL => true,
                other => Self::visibility_of(other).is_some(),
            };
            let word_at = ahead + usize::from(has_visibility);
            let accessor = match self.peek_ahead(word_at) {
                TokenKind::Ident(word) if word == "get" || word == "set" => word.clone(),
                _ => break,
            };
            let written = self.peek_ahead(word_at + 1) == &TokenKind::LParen;
            // `set` alone is the default setter, written only for its visibility.
            if !written && !(accessor == "set" && has_visibility) {
                break;
            }
            if initializer.is_some() && !self.peek().is_preceded_by_newline {
                return Err(ParseError::new(
                    format!(
                        "An accessor after an initializer starts on the next line: write '{}' on the line after the property '{}'",
                        accessor, name
                    ),
                    self.peek().span,
                ));
            }
            let accessor_annotations = self.parse_annotations(AnnotationPlace::Accessor)?;
            let composable = Self::composable_annotation(&accessor_annotations)?;
            let accessor_start = self.peek().span;
            let accessor_visibility = self.parse_member_visibility()?;
            let word_span = self.bump().span; // `get` or `set`
            if accessor == "get" {
                if let Some(visibility) = accessor_visibility {
                    return Err(ParseError::new(
                        format!(
                            "A getter has the visibility of its property: write '{}' before the property '{}', not before 'get'",
                            visibility, name
                        ),
                        accessor_start,
                    ));
                }
                if getter.is_some() {
                    return Err(ParseError::new(
                        format!("The property '{}' already has a getter", name),
                        word_span,
                    ));
                }
                if let (Some(span), true) = (composable, is_var) {
                    return Err(ParseError::new(
                        format!(
                            "The getter of the 'var' property '{}' cannot be '@Composable': only a 'val' property has a composable getter",
                            name
                        ),
                        span,
                    ));
                }
                self.expect(TokenKind::LParen)?;
                self.expect(TokenKind::RParen)?;
                let body_start = self.cursor;
                let (body, body_end) = self.parse_accessor_body("get()")?;
                uses_field |= self.mentions_field(body_start);
                end_span = body_end;
                getter_first = setter.is_none();
                getter = Some(Getter {
                    annotations: accessor_annotations,
                    is_compose: composable.is_some(),
                    body,
                    span: word_span,
                });
            } else {
                if let Some(span) = composable {
                    return Err(Self::composable_marks_nothing(span));
                }
                if setter.is_some() {
                    return Err(ParseError::new(
                        format!("The property '{}' already has a setter", name),
                        word_span,
                    ));
                }
                let written_setter = if written {
                    self.expect(TokenKind::LParen)?;
                    let (parameter, parameter_span) = self.expect_ident()?;
                    let parameter_type = if self.peek_kind() == &TokenKind::Colon {
                        self.bump();
                        Some(self.parse_type()?)
                    } else {
                        None
                    };
                    self.expect(TokenKind::RParen)?;
                    let body_start = self.cursor;
                    let (body, body_end) = self.parse_accessor_body("set(...)")?;
                    uses_field |= self.mentions_field(body_start);
                    end_span = body_end;
                    Some(Setter {
                        annotations: accessor_annotations,
                        parameter,
                        parameter_span,
                        parameter_type,
                        body,
                        span: word_span.merge(body_end),
                    })
                } else {
                    end_span = word_span;
                    None
                };
                setter = Some(PropertySetter {
                    visibility: accessor_visibility,
                    setter: written_setter,
                    span: accessor_start.merge(end_span),
                });
            }
        }
        if ty.is_none() && initializer.is_none() {
            return Err(ParseError::new(
                format!(
                    "The property '{0}' declares its type or has an initializer: 'val {0}: Type' or 'val {0} = value'",
                    name
                ),
                name_span,
            ));
        }
        Ok(PropertyDecl {
            annotations: Vec::new(),
            visibility,
            is_var,
            name,
            name_span,
            ty,
            initializer,
            getter,
            setter,
            getter_first,
            uses_field,
            span: start_span.merge(end_span),
        })
    }

    /// Whether the name `field` occurs among the tokens from `start` to the cursor, the body
    /// of an accessor just parsed (D11 of `classes`).
    fn mentions_field(&self, start: usize) -> bool {
        self.tokens[start..self.cursor]
            .iter()
            .any(|token| matches!(&token.kind, TokenKind::Ident(word) if word == FIELD))
    }
}

/// `text` with its first letter in upper case, for the start of a message.
fn capitalized(text: &str) -> String {
    let mut characters = text.chars();
    match characters.next() {
        // A quoted word keeps its case: the quote starts the message.
        Some(first) => first.to_uppercase().collect::<String>() + characters.as_str(),
        None => String::new(),
    }
}
