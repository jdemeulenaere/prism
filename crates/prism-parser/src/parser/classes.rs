//! Class declarations (D1 of `classes`): the header, the primary constructor's parameters and
//! the members of a class body.
//!
//! `class`, `init`, `constructor`, `get`, `set` and `field` are no keywords: each is read as
//! its construct only where a declaration, a member or an accessor may start, and is an
//! identifier everywhere else. So are the words of inheritance (D1 of
//! `interfaces-and-inheritance`): `interface`, `open`, `abstract`, `override`, `final`,
//! `protected`, and `super` and `object` where an expression starts.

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
/// The word that starts an interface declaration where a declaration may start, alone or
/// after `fun`.
pub(super) const INTERFACE: &str = "interface";
/// The word that starts an object expression where an expression starts, before `:` or `{`.
pub(super) const OBJECT: &str = "object";
/// The word of a super expression in the body of a class, an interface or an object.
pub(super) const SUPER: &str = "super";
/// The visibility of a member visible in its class's subclasses.
const PROTECTED: &str = "protected";
/// The inheritance modifiers (D1 of `interfaces-and-inheritance`).
const INHERITANCE_MODIFIERS: [&str; 4] = ["open", "abstract", "override", "final"];
/// The modifier of a data class (D3 of `data-enum-sealed`), a word everywhere else.
const DATA: &str = "data";
/// The modifier of a sealed class or interface (D11 of `data-enum-sealed`).
const SEALED: &str = "sealed";
/// The modifier of a companion object (D10 of `data-enum-sealed`).
const COMPANION: &str = "companion";

/// The modifiers of Kotlin that a class or a member cannot take yet, each with what it is
/// called in the error.
const UNSUPPORTED_MODIFIERS: &[(&str, &str)] = &[
    ("value", "'value' classes"),
    ("inner", "'inner' classes"),
    ("annotation", "'annotation' classes"),
    ("lateinit", "'lateinit'"),
    ("infix", "'infix'"),
    ("suspend", "'suspend'"),
];

/// Where a member is declared: what a body admits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MemberPlace {
    Class,
    Interface,
    Object,
}

/// The error for a form of Kotlin's classes that a later change brings.
fn not_supported_yet(what: &str, span: Span) -> ParseError {
    ParseError::new(format!("{} are not supported yet", what), span)
}

/// What to write for an open, abstract or overriding member of an enum class (`enum-class-bodies`
/// in `ROADMAP.md`).
const ENUM_MEMBER_INSTEAD: &str = "declare a final member, with a 'when (this)' over the entries where they differ; an entry's 'toString()' is its name";

/// [`not_supported_yet`], followed by what to write instead.
fn not_supported_yet_instead(what: &str, instead: &str, span: Span) -> ParseError {
    ParseError::new(format!("{} are not supported yet: {}", what, instead), span)
}

/// Whether `word` is one of the inheritance modifiers.
fn is_inheritance_modifier(word: &str) -> bool {
    INHERITANCE_MODIFIERS.contains(&word)
}

impl Parser {
    /// Whether an enum class starts at the cursor: `enum class Name` (D9 of
    /// `data-enum-sealed`). `enum Name` alone is a Prism enum.
    pub(super) fn at_enum_class(&self) -> bool {
        self.peek_kind() == &TokenKind::Enum
            && matches!(self.peek_ahead(1), TokenKind::Ident(word) if word == CLASS)
            && matches!(self.peek_ahead(2), TokenKind::Ident(_))
    }

    /// Whether the word `class` stands at the cursor.
    pub(super) fn at_class_word(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Ident(word) if word == CLASS)
    }

    /// Whether an interface declaration starts at the cursor: `interface Name`, or
    /// `fun interface Name`.
    pub(super) fn at_interface_declaration(&self) -> bool {
        let ahead = usize::from(self.peek_kind() == &TokenKind::Fun);
        matches!(self.peek_ahead(ahead), TokenKind::Ident(word) if word == INTERFACE)
            && matches!(self.peek_ahead(ahead + 1), TokenKind::Ident(_))
    }

    /// Whether the token `ahead` tokens after the cursor continues a declaration after a
    /// modifier: `class`, `interface`, `fun`, `val`, `var`, `constructor`, `operator`, a
    /// visibility or another modifier.
    fn continues_declaration(&self, ahead: usize) -> bool {
        match self.peek_ahead(ahead) {
            TokenKind::Fun
            | TokenKind::Val
            | TokenKind::Var
            | TokenKind::Private
            | TokenKind::Public
            | TokenKind::Package
            | TokenKind::Compose => true,
            TokenKind::Ident(word) => {
                word == CLASS
                    || word == INTERFACE
                    || word == CONSTRUCTOR
                    || word == "inline"
                    || word == "operator"
                    || word == super::INTERNAL
                    || word == PROTECTED
                    || is_inheritance_modifier(word)
                    || word == DATA
                    || word == SEALED
                    || word == OBJECT
                    || word == COMPANION
                    || UNSUPPORTED_MODIFIERS
                        .iter()
                        .any(|(modifier, _)| modifier == word)
            }
            _ => false,
        }
    }

    /// Whether an inheritance modifier stands at the cursor, before something a declaration
    /// continues with.
    fn at_inheritance_modifier(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Ident(word) if is_inheritance_modifier(word))
            && self.continues_declaration(1)
    }

    /// Takes the inheritance modifier at the cursor into `modifiers`, rejecting one written
    /// twice.
    fn take_inheritance_modifier(&mut self, modifiers: &mut Modifiers) -> Result<(), ParseError> {
        let token = self.bump();
        let TokenKind::Ident(word) = token.kind else {
            unreachable!("the caller saw a modifier");
        };
        if !modifiers.add(&word) {
            return Err(ParseError::new(
                format!("'{}' is written twice", word),
                token.span,
            ));
        }
        Ok(())
    }

    /// The modifiers before a top-level `class` or `interface`: `open` and `abstract`, in any
    /// order. `override` and `final` are members' and are rejected here.
    pub(super) fn parse_declaration_modifiers(&mut self) -> Result<Modifiers, ParseError> {
        let mut modifiers = Modifiers::default();
        while self.at_inheritance_modifier()
            || self.at_data_modifier()?
            || self.at_sealed_modifier()
        {
            let span = self.peek().span;
            self.take_inheritance_modifier(&mut modifiers)?;
            if modifiers.is_override || modifiers.is_final {
                return Err(ParseError::new(
                    "'override' and 'final' mark a member of a class; a class is final unless it is 'open' or 'abstract'",
                    span,
                ));
            }
        }
        Ok(modifiers)
    }

    /// Whether `data` stands at the cursor before `class`, `object` or another modifier (D3
    /// and D10 of `data-enum-sealed`).
    fn at_data_modifier(&self) -> Result<bool, ParseError> {
        if !matches!(self.peek_kind(), TokenKind::Ident(word) if word == DATA) {
            return Ok(false);
        }
        match self.peek_ahead(1) {
            TokenKind::Ident(next) => {
                Ok(next == CLASS || next == OBJECT || is_inheritance_modifier(next))
            }
            _ => Ok(false),
        }
    }

    /// Whether `sealed` stands at the cursor before `class`, `interface` or another modifier
    /// (D11 of `data-enum-sealed`).
    fn at_sealed_modifier(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Ident(word) if word == SEALED)
            && matches!(self.peek_ahead(1), TokenKind::Ident(next)
                if next == CLASS || next == INTERFACE || is_inheritance_modifier(next))
    }

    /// Whether an object declaration starts at the cursor: `object Name` (D10 of
    /// `data-enum-sealed`). `object :` and `object {` are object expressions.
    pub(super) fn at_object_declaration(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Ident(word) if word == OBJECT)
            && matches!(self.peek_ahead(1), TokenKind::Ident(_))
            && !self.tokens[(self.cursor + 1).min(self.tokens.len() - 1)].is_preceded_by_newline
    }

    /// Whether a companion object starts at the cursor: `companion object` (D10 of
    /// `data-enum-sealed`).
    fn at_companion_object(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Ident(word) if word == COMPANION)
            && matches!(self.peek_ahead(1), TokenKind::Ident(word) if word == OBJECT)
    }

    /// An object declaration from `companion` or `object` on (D10 of `data-enum-sealed`): a
    /// final class without a constructor, named, or `Companion` for a companion written
    /// without a name. `outer` is the qualified name of the class whose body holds it.
    pub(super) fn parse_object_declaration(
        &mut self,
        visibility: Visibility,
        visibility_written: bool,
        modifiers: Modifiers,
        modifiers_start: Span,
        outer: Option<&str>,
        start_span: Span,
    ) -> Result<ClassDecl, ParseError> {
        let companion = self.at_companion_object();
        if companion {
            self.bump(); // `companion`
        }
        let object_span = self.bump().span; // `object`
        if modifiers.is_open
            || modifiers.is_abstract
            || modifiers.is_override
            || modifiers.is_final
            || modifiers.is_sealed
            || (companion && modifiers.is_data)
        {
            return Err(ParseError::new(
                "An object is final: it takes no modifier but 'data', as in 'data object Loading'",
                modifiers_start,
            ));
        }
        let (name, name_span) = match self.peek_kind() {
            TokenKind::Ident(_) if !self.at_line_break() => self.expect_ident()?,
            _ if companion => (prism_ast::object::COMPANION.to_string(), object_span),
            _ => {
                return Err(ParseError::new(
                    "An object declaration needs a name: 'object Name'",
                    object_span,
                ))
            }
        };
        let qualified_name = match outer {
            Some(outer) => format!("{}.{}", outer, name),
            None => name.clone(),
        };
        let mut end_span = name_span;
        if self.peek_kind() == &TokenKind::Lt {
            return Err(ParseError::new(
                "An object has no type parameters: it is one value",
                self.peek().span,
            ));
        }
        if self.peek_kind() == &TokenKind::LParen && !self.at_line_break() {
            return Err(ParseError::new(
                "An object has no constructor: its one instance is made on its first use",
                self.peek().span,
            ));
        }
        let supertypes = if self.peek_kind() == &TokenKind::Colon && !self.at_line_break() {
            let supertypes = self.parse_supertypes()?;
            end_span = supertypes.last().map_or(end_span, |last| last.span);
            supertypes
        } else {
            Vec::new()
        };
        let has_body = self.peek_kind() == &TokenKind::LBrace;
        let mut members = Vec::new();
        if has_body {
            let (parsed, end) = self.parse_member_block(&qualified_name, MemberPlace::Class)?;
            if let Some(constructor) = parsed
                .iter()
                .find(|member| matches!(member, ClassMember::Constructor(_)))
            {
                return Err(ParseError::new(
                    "An object has no constructor: its one instance is made on its first use",
                    constructor.span(),
                ));
            }
            members = parsed;
            end_span = end;
        }
        Ok(ClassDecl {
            annotations: Vec::new(),
            kind: ClassKind::Class,
            modifiers,
            visibility,
            visibility_written,
            name,
            qualified_name,
            name_span,
            type_parameters: Vec::new(),
            constructor: None,
            supertypes,
            has_body,
            members,
            entries: None,
            object: Some(if companion {
                prism_ast::ObjectKind::Companion
            } else {
                prism_ast::ObjectKind::Object
            }),
            span: start_span.merge(end_span),
        })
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
        if *word == OBJECT && matches!(self.peek_ahead(1), TokenKind::Colon | TokenKind::LBrace) {
            return None;
        }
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
            TokenKind::LBrace => word == "companion",
            TokenKind::Ident(next) => {
                next == CLASS
                    || next == INTERFACE
                    || word == OBJECT
                    || word == "companion"
                    || is_inheritance_modifier(next)
                    || UNSUPPORTED_MODIFIERS
                        .iter()
                        .any(|(modifier, _)| modifier == next)
            }
            _ => false,
        }
    }

    /// A list of supertypes after `:` (D1 of `interfaces-and-inheritance`): types separated
    /// by commas, each optionally followed by its constructor's arguments. The list may go on
    /// to the next line after a comma.
    pub(super) fn parse_supertypes(&mut self) -> Result<Vec<Supertype>, ParseError> {
        self.bump(); // `:`
        let mut supertypes = Vec::new();
        loop {
            let ty = self.parse_type()?;
            let mut span = ty.span;
            let arguments = if self.peek_kind() == &TokenKind::LParen && !self.at_line_break() {
                self.bump();
                let arguments = self.with_newlines(false, Self::parse_call_args)?;
                span = span.merge(self.expect(TokenKind::RParen)?.span);
                Some(arguments)
            } else {
                None
            };
            if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "by")
                && !self.at_line_break()
            {
                return Err(not_supported_yet(
                    "Delegation to an object ('by')",
                    self.peek().span,
                ));
            }
            supertypes.push(Supertype {
                ty,
                arguments,
                span,
            });
            if self.peek_kind() == &TokenKind::Comma {
                self.bump();
            } else {
                break;
            }
        }
        Ok(supertypes)
    }

    /// The members of a body in braces, from `{` to `}`: of a class (`outer` its qualified
    /// name), an interface or an object expression.
    fn parse_member_block(
        &mut self,
        outer: &str,
        place: MemberPlace,
    ) -> Result<(Vec<ClassMember>, Span), ParseError> {
        self.bump(); // `{`
        let mut members = Vec::new();
        self.class_body_depth += 1;
        let parsed = self.with_newlines(true, |parser| {
            while parser.peek_kind() != &TokenKind::RBrace && !parser.is_eof() {
                members.push(parser.parse_class_member(outer, place)?);
                if parser.peek_kind() == &TokenKind::Semicolon {
                    parser.bump();
                } else {
                    parser.expect_separated("members", "a newline or ';'")?;
                }
            }
            Ok(())
        });
        self.class_body_depth -= 1;
        parsed?;
        let end = self.expect(TokenKind::RBrace)?.span;
        Ok((members, end))
    }

    /// The body of an enum class from its `{` (D9 of `data-enum-sealed`): the entries,
    /// separated by commas with an optional trailing one, then, after a `;`, the members.
    fn parse_enum_body(
        &mut self,
        outer: &str,
    ) -> Result<(Vec<EnumEntry>, Vec<ClassMember>, Span), ParseError> {
        self.bump(); // `{`
        let mut entries = Vec::new();
        let mut members = Vec::new();
        self.class_body_depth += 1;
        let parsed = self.with_newlines(true, |parser| {
            let mut members_follow = false;
            while matches!(parser.peek_kind(), TokenKind::Ident(_)) {
                entries.push(parser.parse_enum_entry(outer)?);
                match parser.peek_kind() {
                    TokenKind::Comma => {
                        parser.bump();
                    }
                    TokenKind::Semicolon => {
                        parser.bump();
                        members_follow = true;
                        break;
                    }
                    TokenKind::RBrace => break,
                    _ => {
                        return Err(ParseError::new(
                            "Expected ',' between the entries of an enum class, or ';' to end them before its members",
                            parser.peek().span,
                        ))
                    }
                }
            }
            if !members_follow && parser.peek_kind() == &TokenKind::Semicolon {
                parser.bump();
                members_follow = true;
            }
            if !members_follow && parser.peek_kind() != &TokenKind::RBrace {
                return Err(ParseError::new(
                    "The entries of an enum class come first, and a ';' ends them before its members, as in 'enum class E { A, B; fun f(): Int = 1 }'",
                    parser.peek().span,
                ));
            }
            while parser.peek_kind() != &TokenKind::RBrace && !parser.is_eof() {
                let member = parser.parse_class_member(outer, MemberPlace::Class)?;
                // What group 5 of `data-enum-sealed` adds: members that entries override, and
                // interfaces; and what a later packet adds.
                match &member {
                    ClassMember::Class(nested) => {
                        return Err(not_supported_yet_instead(
                            "Classes declared in an enum class",
                            "declare the class at the top level of the file",
                            nested.name_span,
                        ));
                    }
                    ClassMember::Function(function)
                        if function.modifiers.is_open
                            || function.modifiers.is_abstract
                            || function.modifiers.is_override =>
                    {
                        return Err(not_supported_yet_instead(
                            "Open, abstract and overriding members of an enum class",
                            ENUM_MEMBER_INSTEAD,
                            function.function.span,
                        ));
                    }
                    ClassMember::Property(property)
                        if property.modifiers.is_open
                            || property.modifiers.is_abstract
                            || property.modifiers.is_override =>
                    {
                        return Err(not_supported_yet_instead(
                            "Open, abstract and overriding members of an enum class",
                            ENUM_MEMBER_INSTEAD,
                            property.span,
                        ));
                    }
                    ClassMember::Property(property) if property.ty.is_none() => {
                        return Err(not_supported_yet_instead(
                            "Properties of an enum class without a written type",
                            &format!(
                                "write its type, as in 'val {}: Int = ...'",
                                property.name
                            ),
                            property.name_span,
                        ));
                    }
                    _ => {}
                }
                members.push(member);
                if parser.peek_kind() == &TokenKind::Semicolon {
                    parser.bump();
                } else {
                    parser.expect_separated("members", "a newline or ';'")?;
                }
            }
            Ok(())
        });
        self.class_body_depth -= 1;
        parsed?;
        let end = self.expect(TokenKind::RBrace)?.span;
        Ok((entries, members, end))
    }

    /// An entry of an enum class: its name, its arguments and its body, each when written.
    fn parse_enum_entry(&mut self, _outer: &str) -> Result<EnumEntry, ParseError> {
        let (name, name_span) = self.expect_ident()?;
        let mut end = name_span;
        let arguments = if self.peek_kind() == &TokenKind::LParen {
            self.bump();
            let arguments = self.with_newlines(false, Self::parse_call_args)?;
            end = self.expect(TokenKind::RParen)?.span;
            Some(arguments)
        } else {
            None
        };
        // Entries with bodies come with group 5 of `data-enum-sealed`.
        if self.peek_kind() == &TokenKind::LBrace {
            return Err(not_supported_yet_instead(
                "Entries with bodies",
                "declare the member once in the enum class's body, with a 'when (this)' over the entries where they differ",
                self.peek().span,
            ));
        }
        let body: Option<Vec<ClassMember>> = None;
        Ok(EnumEntry {
            name,
            name_span,
            arguments,
            body,
            span: name_span.merge(end),
        })
    }

    /// An interface declaration from `fun` or the word `interface` on (D1 of
    /// `interfaces-and-inheritance`).
    /// An interface declaration from the word `interface` (or `fun interface`) on. `outer` is
    /// the qualified name of the class or interface whose body holds it (D16 of
    /// `kotlin-collections`).
    pub(super) fn parse_interface(
        &mut self,
        visibility: Visibility,
        visibility_written: bool,
        outer: Option<&str>,
        start_span: Span,
    ) -> Result<ClassDecl, ParseError> {
        let is_fun = self.peek_kind() == &TokenKind::Fun;
        if is_fun {
            self.bump();
        }
        self.bump(); // `interface`
        let (name, name_span) = self.expect_ident()?;
        let qualified_name = match outer {
            Some(outer) => format!("{}.{}", outer, name),
            None => name.clone(),
        };
        let mut end_span = name_span;
        let type_parameters = if self.peek_kind() == &TokenKind::Lt {
            let parameters =
                self.parse_type_parameter_list(super::TypeParameterPlace::ClassOrInterface)?;
            end_span = self.tokens[self.cursor - 1].span;
            parameters
        } else {
            Vec::new()
        };
        let supertypes = if self.peek_kind() == &TokenKind::Colon && !self.at_line_break() {
            let supertypes = self.parse_supertypes()?;
            end_span = supertypes.last().map_or(end_span, |last| last.span);
            supertypes
        } else {
            Vec::new()
        };
        let has_body = self.peek_kind() == &TokenKind::LBrace;
        let members = if has_body {
            let (members, end) =
                self.parse_member_block(&qualified_name, MemberPlace::Interface)?;
            end_span = end;
            members
        } else {
            Vec::new()
        };
        Ok(ClassDecl {
            annotations: Vec::new(),
            kind: if is_fun {
                ClassKind::FunInterface
            } else {
                ClassKind::Interface
            },
            modifiers: Modifiers::default(),
            visibility,
            visibility_written,
            qualified_name,
            name,
            name_span,
            type_parameters,
            constructor: None,
            supertypes,
            has_body,
            members,
            entries: None,
            object: None,
            span: start_span.merge(end_span),
        })
    }

    /// An object expression from the word `object` on (D18 of `interfaces-and-inheritance`).
    pub(super) fn parse_object_expression(&mut self) -> Result<Expr, ParseError> {
        let object_span = self.bump().span; // `object`
        let supertypes = if self.peek_kind() == &TokenKind::Colon {
            self.parse_supertypes()?
        } else {
            Vec::new()
        };
        if self.peek_kind() != &TokenKind::LBrace {
            return Err(ParseError::new(
                format!(
                    "Expected the body of the object expression, '{{ ... }}', found '{}'",
                    self.peek_kind()
                ),
                self.peek().span,
            ));
        }
        let (members, end) = self.parse_member_block("object", MemberPlace::Object)?;
        Ok(Expr::new(
            ExprKind::Object(Box::new(ObjectExpr {
                supertypes,
                members,
                object_span,
            })),
            object_span.merge(end),
        ))
    }

    /// `super.name` or `super<Type>.name` in a body where `super` is a word (D1 of
    /// `interfaces-and-inheritance`), from `super` on to before the `.`.
    pub(super) fn at_super_expression(&self) -> bool {
        self.class_body_depth > 0
            && matches!(self.peek_kind(), TokenKind::Ident(word) if word == SUPER)
            && matches!(self.peek_ahead(1), TokenKind::Dot | TokenKind::Lt)
    }

    /// The super expression at the cursor ([`Self::at_super_expression`]).
    pub(super) fn parse_super(&mut self) -> Result<Expr, ParseError> {
        let mut span = self.bump().span; // `super`
        let mut qualifier = None;
        if self.peek_kind() == &TokenKind::Lt {
            self.bump();
            let (name, name_span) = self.expect_ident()?;
            span = span.merge(self.expect_closing_angle()?.span);
            qualifier = Some((name, name_span));
        }
        if self.peek_kind() != &TokenKind::Dot {
            return Err(ParseError::new(
                "'super' names a member the class inherits: write 'super.name' or 'super<Type>.name'",
                span,
            ));
        }
        Ok(Expr::new(ExprKind::Super { qualifier }, span))
    }

    /// A class declaration from the word `class` on. `outer` is the qualified name of the
    /// class whose body holds it.
    pub(super) fn parse_class(
        &mut self,
        visibility: Visibility,
        visibility_written: bool,
        modifiers: Modifiers,
        outer: Option<&str>,
        is_enum: bool,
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
        let mut end_span = name_span;
        let type_parameters = if self.peek_kind() == &TokenKind::Lt {
            let parameters =
                self.parse_type_parameter_list(super::TypeParameterPlace::ClassOrInterface)?;
            end_span = self.tokens[self.cursor - 1].span;
            parameters
        } else {
            Vec::new()
        };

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
        let supertypes = if self.peek_kind() == &TokenKind::Colon && !self.at_line_break() {
            let supertypes = self.parse_supertypes()?;
            end_span = supertypes.last().map_or(end_span, |last| last.span);
            supertypes
        } else {
            Vec::new()
        };

        // Enum classes implementing interfaces come with group 5 of `data-enum-sealed`.
        if let (true, Some(supertype)) = (is_enum, supertypes.first()) {
            return Err(not_supported_yet_instead(
                "Enum classes implementing interfaces",
                "declare the members in the enum class without the interface, or pass the entry wrapped in an object that implements it",
                supertype.span,
            ));
        }
        let mut members = Vec::new();
        let mut entries = is_enum.then(Vec::new);
        let has_body = self.peek_kind() == &TokenKind::LBrace;
        if has_body && is_enum {
            let (parsed_entries, parsed, end) = self.parse_enum_body(&qualified_name)?;
            entries = Some(parsed_entries);
            members = parsed;
            end_span = end;
        } else if has_body {
            let (parsed, end) = self.parse_member_block(&qualified_name, MemberPlace::Class)?;
            members = parsed;
            end_span = end;
        }
        let mut class = ClassDecl {
            annotations: Vec::new(),
            kind: ClassKind::Class,
            modifiers,
            visibility,
            visibility_written,
            name,
            qualified_name,
            name_span,
            type_parameters,
            constructor,
            supertypes,
            has_body,
            members,
            entries,
            object: None,
            span: start_span.merge(end_span),
        };
        // A data class's generated members, derived from its header (D6 of
        // `data-enum-sealed`).
        class.add_data_members();
        Ok(class)
    }

    /// The visibility modifier at the cursor in a class header or body, where no member and
    /// no parameter starts with a name: a keyword, or the word `internal`.
    fn at_member_visibility(&self) -> Option<Visibility> {
        match self.peek_kind() {
            TokenKind::Ident(word) if word == super::INTERNAL => Some(Visibility::Internal),
            TokenKind::Ident(word) if word == PROTECTED && self.continues_declaration(1) => {
                Some(Visibility::Protected)
            }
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
                "A member takes one visibility modifier: 'public', 'internal', 'package', 'protected' or 'private'",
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
                && (matches!(
                    self.peek_ahead(ahead),
                    TokenKind::Val
                        | TokenKind::Var
                        | TokenKind::Private
                        | TokenKind::Package
                        | TokenKind::Public
                ) || matches!(self.peek_ahead(ahead), TokenKind::Ident(word)
                        if (is_inheritance_modifier(word)
                            || word == PROTECTED
                            || word == super::INTERNAL)
                            && self.continues_declaration(ahead + 1)));
            let leading = if annotated_property {
                self.parse_annotations(AnnotationPlace::Parameter)?
            } else {
                Vec::new()
            };
            // A visibility and the modifiers `override`, `open` and `final`, in any order.
            let mut visibility = None;
            let mut modifiers = Modifiers::default();
            loop {
                if self.at_inheritance_modifier() {
                    let span = self.peek().span;
                    self.take_inheritance_modifier(&mut modifiers)?;
                    if modifiers.is_abstract {
                        return Err(ParseError::new(
                            "A constructor property has a value, so it cannot be 'abstract'",
                            span,
                        ));
                    }
                } else if self.at_member_visibility().is_some() {
                    if visibility.is_some() {
                        return Err(ParseError::new(
                            "A member takes one visibility modifier: 'public', 'internal', 'package', 'protected' or 'private'",
                            self.peek().span,
                        ));
                    }
                    modifiers.visibility_written_here();
                    visibility = self.parse_member_visibility()?;
                } else {
                    break;
                }
            }
            if let Some(modifier) = self.at_inline_param_modifier() {
                return Err(Self::inline_param_modifier_misplaced(
                    modifier,
                    self.peek().span,
                ));
            }
            // `vararg val xs: Int`, Kotlin's order: read here, and rejected by the type checker,
            // which says why (`E4044`).
            let vararg_property = matches!(self.peek_kind(), TokenKind::Ident(word) if word == "vararg")
                && matches!(self.peek_ahead(1), TokenKind::Val | TokenKind::Var);
            if vararg_property {
                self.bump();
            }
            if !modifiers.is_empty() && !matches!(self.peek_kind(), TokenKind::Val | TokenKind::Var)
            {
                return Err(ParseError::new(
                    "An inheritance modifier before a constructor parameter is followed by 'val' or 'var', which make it a property, as in 'override val id: Int'",
                    self.peek().span,
                ));
            }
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
            let mut param = self.parse_param(has_vararg, false)?;
            param.is_vararg |= vararg_property;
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
                modifiers,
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
    /// function, a secondary constructor or a nested class; of an interface, a function or a
    /// property; of an object expression, a member of a class but a constructor or a class.
    fn parse_class_member(
        &mut self,
        class: &str,
        place: MemberPlace,
    ) -> Result<ClassMember, ParseError> {
        let annotations = self.parse_annotations(AnnotationPlace::Declaration)?;
        let composable = Self::composable_annotation(&annotations)?;
        let start_span = annotations
            .first()
            .map_or(self.peek().span, |annotation| annotation.span);
        // A visibility and the inheritance modifiers, in any order (D1 of
        // `interfaces-and-inheritance`).
        let mut visibility = None;
        let mut modifiers = Modifiers::default();
        let modifiers_start = self.peek().span;
        loop {
            if let Some(error) = self.unsupported_class_modifier() {
                return Err(error);
            }
            if self.at_inheritance_modifier()
                || self.at_data_modifier()?
                || self.at_sealed_modifier()
            {
                self.take_inheritance_modifier(&mut modifiers)?;
            } else if self.at_member_visibility().is_some() {
                if visibility.is_some() {
                    return Err(ParseError::new(
                        "A member takes one visibility modifier: 'public', 'internal', 'package', 'protected' or 'private'",
                        self.peek().span,
                    ));
                }
                modifiers.visibility_written_here();
                visibility = self.parse_member_visibility()?;
            } else {
                break;
            }
        }
        if let Some(error) = self.unsupported_class_modifier() {
            return Err(error);
        }
        // An object or a companion object nested in a class or an interface (D10 of
        // `data-enum-sealed`).
        if self.at_object_declaration() || self.at_companion_object() {
            if place == MemberPlace::Object {
                return Err(not_supported_yet(
                    "Objects declared in an object expression",
                    self.peek().span,
                ));
            }
            if let Some(span) = composable {
                return Err(Self::composable_marks_nothing(span));
            }
            let mut nested = self.parse_object_declaration(
                visibility.unwrap_or(Visibility::Public),
                visibility.is_some(),
                modifiers,
                modifiers_start,
                Some(class),
                start_span,
            )?;
            nested.annotations = annotations;
            return Ok(ClassMember::Class(nested));
        }
        if matches!(self.peek_kind(), TokenKind::Ident(word) if word == INTERFACE)
            || (self.peek_kind() == &TokenKind::Fun
                && matches!(self.peek_ahead(1), TokenKind::Ident(word) if word == INTERFACE)
                && matches!(self.peek_ahead(2), TokenKind::Ident(_)))
        {
            // An interface nested in a class or an interface (D16 of `kotlin-collections`).
            if place == MemberPlace::Object {
                return Err(not_supported_yet(
                    "Interfaces declared in an object expression",
                    self.peek().span,
                ));
            }
            if let Some(span) = composable {
                return Err(Self::composable_marks_nothing(span));
            }
            if !modifiers.is_empty() && !(modifiers.is_sealed && modifiers.written().count() == 1) {
                return Err(ParseError::new(
                    "'open', 'abstract', 'override' and 'final' mark a member function or property, or a class at the top level",
                    modifiers_start,
                ));
            }
            let mut nested = self.parse_interface(
                visibility.unwrap_or(Visibility::Public),
                visibility.is_some(),
                Some(class),
                start_span,
            )?;
            nested.annotations = annotations;
            nested.modifiers = modifiers;
            return Ok(ClassMember::Class(nested));
        }
        let takes_modifiers = matches!(
            self.peek_kind(),
            TokenKind::Fun | TokenKind::Val | TokenKind::Var
        ) || matches!(self.peek_kind(), TokenKind::Ident(word) if word == "operator" || word == "inline");
        let data_class = matches!(self.peek_kind(), TokenKind::Ident(word) if word == CLASS)
            && (modifiers.is_data || modifiers.is_sealed)
            && !(modifiers.is_open
                || modifiers.is_abstract
                || modifiers.is_override
                || modifiers.is_final);
        if modifiers.is_data && !data_class {
            return Err(ParseError::new(
                "'data' marks a class or an object, as in 'data class Point(val x: Int)'",
                modifiers_start,
            ));
        }
        if modifiers.is_sealed && !data_class {
            return Err(ParseError::new(
                "'sealed' marks a class or an interface, as in 'sealed interface State'",
                modifiers_start,
            ));
        }
        if !modifiers.is_empty() && !takes_modifiers && !data_class {
            return Err(ParseError::new(
                "'open', 'abstract', 'override' and 'final' mark a member function or property, or a class at the top level",
                modifiers_start,
            ));
        }
        if self.peek_kind() == &TokenKind::Enum {
            return Err(not_supported_yet_instead(
                "Enum classes declared in a body",
                "declare the enum class at the top level of the file",
                self.peek().span,
            ));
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
                if place == MemberPlace::Interface {
                    return Err(ParseError::new(
                        "An interface holds no state: it has no 'init' block",
                        self.peek().span,
                    ));
                }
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
                if place != MemberPlace::Class {
                    return Err(ParseError::new(
                        match place {
                            MemberPlace::Interface => "An interface has no constructor",
                            _ => "An object expression has no constructor: its object is made where it is written",
                        },
                        self.peek().span,
                    ));
                }
                if let Some(span) = composable {
                    return Err(Self::composable_marks_nothing(span));
                }
                let mut constructor = self.parse_secondary_constructor(visibility, start_span)?;
                constructor.annotations = annotations;
                Ok(ClassMember::Constructor(constructor))
            }
            TokenKind::Ident(word) if word == CLASS => {
                if place == MemberPlace::Object {
                    return Err(not_supported_yet(
                        "Classes declared in an object expression",
                        self.peek().span,
                    ));
                }

                if let Some(span) = composable {
                    return Err(Self::composable_marks_nothing(span));
                }
                let mut nested = self.parse_class(
                    visibility.unwrap_or(Visibility::Public),
                    visibility.is_some(),
                    modifiers,
                    Some(class),
                    false,
                    start_span,
                )?;
                nested.annotations = annotations;
                Ok(ClassMember::Class(nested))
            }
            TokenKind::Fun | TokenKind::Ident(_)
                if self.peek_kind() == &TokenKind::Fun
                    || matches!(self.peek_kind(), TokenKind::Ident(word) if word == "operator" || word == "inline") =>
            {
                let (inline_span, operator) = self.parse_function_modifiers()?;
                if let Some(span) = inline_span {
                    if modifiers.is_open || modifiers.is_abstract || modifiers.is_override {
                        return Err(ParseError::new(
                            "An 'inline' member function must be final: it cannot be 'open', 'abstract' or 'override'",
                            span,
                        ));
                    }
                    if place == MemberPlace::Interface && visibility != Some(Visibility::Private) {
                        return Err(ParseError::new(
                            "An 'inline' member function in an interface must be 'private': interface members are open, so declare an 'inline' extension function on the interface instead",
                            span,
                        ));
                    }
                }
                if self.peek_kind() != &TokenKind::Fun {
                    return Err(ParseError::new(
                        format!(
                            "Expected 'fun' after '{}', found '{}'",
                            if operator.is_some() {
                                "operator"
                            } else {
                                "inline"
                            },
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
                let saved = std::mem::replace(&mut self.member_body_optional, true);
                let function = self.parse_function(
                    visibility.unwrap_or(Visibility::Public),
                    composable.is_some(),
                    inline_span.is_some(),
                    None,
                    None,
                    start_span,
                );
                self.member_body_optional = saved;
                let mut function = function?;
                if let Some(span) = inline_span {
                    if function.body.is_none() {
                        return Err(ParseError::new("An 'inline' function needs a body", span));
                    }
                }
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
                    modifiers,
                    function,
                    generated: None,
                }))
            }
            TokenKind::Val | TokenKind::Var => {
                if let Some(span) = composable {
                    return Err(Self::composable_marks_nothing(span));
                }
                let mut property =
                    self.parse_member_property(visibility, modifiers, place, start_span)?;
                property.annotations = annotations;
                Ok(ClassMember::Property(property))
            }
            // `const val` in an object (D10 of `data-enum-sealed`): `const` directly before
            // `val`, a name everywhere else.
            TokenKind::Ident(word) if word == "const" && self.peek_ahead(1) == &TokenKind::Val => {
                if let Some(span) = composable {
                    return Err(Self::composable_marks_nothing(span));
                }
                if !modifiers.is_empty() {
                    return Err(ParseError::new(
                        "A 'const val' is final: it takes no 'open', 'abstract' or 'override'",
                        modifiers_start,
                    ));
                }
                self.bump(); // `const`
                let mut property =
                    self.parse_member_property(visibility, modifiers, place, start_span)?;
                if let Some(delegate) = &property.delegate {
                    return Err(ParseError::new(
                        "A 'const val' cannot have a delegate ('by')",
                        delegate.by_span,
                    ));
                }
                property.is_const = true;
                property.annotations = annotations;
                Ok(ClassMember::Property(property))
            }

            other => Err(ParseError::new(
                match place {
                    MemberPlace::Interface => format!(
                        "Expected a member of the interface (val, var, fun), found '{}'",
                        other
                    ),
                    _ => format!(
                        "Expected a member of the class (val, var, fun, init, constructor, class), found '{}'",
                        other
                    ),
                },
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
        let params = self.with_newlines(false, |parser| parser.parse_params(false))?;
        let mut end_span = self.expect(TokenKind::RParen)?.span;
        let mut delegation = None;
        let mut super_call = false;
        if self.peek_kind() == &TokenKind::Colon {
            self.bump();
            // `: this(arguments)` or, in a class without a primary constructor,
            // `: super(arguments)` (`class-constructors-and-overloads`).
            super_call = matches!(self.peek_kind(), TokenKind::Ident(word) if word == "super");
            if self.peek_kind() != &TokenKind::This && !super_call {
                return Err(ParseError::new(
                    format!(
                        "Expected 'this(arguments)' or 'super(arguments)' after ':' in a secondary constructor, found '{}'",
                        self.peek_kind()
                    ),
                    self.peek().span,
                ));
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
            super_call,
            body,
            span: start_span.merge(end_span),
        })
    }

    /// A member property from `val` or `var` on: its name, its type, its initializer and its
    /// accessors.
    fn parse_member_property(
        &mut self,
        visibility: Option<Visibility>,
        modifiers: Modifiers,
        place: MemberPlace,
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
        let mut delegate = None;
        let mut initializer = None;
        if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "by") {
            let by_span = self.peek().span;
            if place == MemberPlace::Interface {
                return Err(ParseError::new(
                    "An interface property cannot have a delegate ('by')",
                    by_span,
                ));
            }
            self.bump();
            let expr = self.parse_initializer_with_eq_error(
                "A delegated property cannot have both 'by' and an initializer '='",
            )?;
            end_span = expr.span;
            delegate = Some(PropertyDelegate { by_span, expr });
        } else if self.peek_kind() == &TokenKind::Eq && !self.at_line_break() {
            self.bump();
            let value = self.parse_initializer()?;
            end_span = value.span;
            initializer = Some(value);
            if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "by")
                && !self.at_line_break()
            {
                return Err(ParseError::new(
                    "A property cannot have both an initializer '=' and a delegate ('by')",
                    self.peek().span,
                ));
            }
        }

        let mut getter: Option<Getter> = None;
        let mut setter: Option<PropertySetter> = None;
        let mut getter_first = true;
        let mut uses_field = false;
        loop {
            // Accessors on one line may be separated by `;`, as in Kotlin.
            if self.peek_kind() == &TokenKind::Semicolon
                && matches!(self.peek_ahead(1), TokenKind::Ident(word) if word == "get" || word == "set")
                && self.peek_ahead(2) == &TokenKind::LParen
                && (getter.is_some() || setter.is_some())
            {
                self.bump();
            }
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
            if (initializer.is_some() || delegate.is_some()) && !self.peek().is_preceded_by_newline
            {
                return Err(ParseError::new(
                    format!(
                        "An accessor after {} starts on the next line: write '{}' on the line after the property '{}'",
                        if delegate.is_some() { "a delegate" } else { "an initializer" },
                        accessor,
                        name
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
                if delegate.is_some() {
                    return Err(ParseError::new(
                        format!(
                            "A delegated property cannot have a custom getter 'get()': '{}' delegates its getter to 'by'",
                            name
                        ),
                        word_span,
                    ));
                }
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
                if delegate.is_some() && written {
                    return Err(ParseError::new(
                        format!(
                            "A delegated property cannot have a custom setter 'set(...)': '{}' delegates its setter to 'by' (only a visibility modifier such as 'private set' is allowed)",
                            name
                        ),
                        word_span,
                    ));
                }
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
        if ty.is_none() && initializer.is_none() && delegate.is_none() {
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
            modifiers,
            is_var,
            is_const: false,
            name,
            name_span,
            ty,
            initializer,
            delegate,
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
