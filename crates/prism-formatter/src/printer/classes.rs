//! Class declarations (the `formatting` spec, "Class Headers Are Printed" and the
//! requirements after it): the header, the primary constructor's parameters, and the members
//! of the body, one per line.

use super::annotations::{inline_annotations, spells_composable};
use super::{BlankLine, CommaList, Printer};
use crate::document::*;
use prism_ast::*;

/// A visibility modifier as written, with its space; nothing when none is written.
fn written_visibility(visibility: Option<Visibility>) -> Document {
    match visibility {
        Some(visibility) => text(format!("{} ", visibility)),
        None => Document::Empty,
    }
}

/// A visibility and the inheritance modifiers in the order they are written, each with its
/// space (the `formatting` spec, "Inheritance Modifiers Are Printed as Written").
fn written_modifiers(visibility: Option<Visibility>, modifiers: &Modifiers) -> Document {
    let mut written = String::new();
    for (index, word) in modifiers.written().enumerate() {
        if index == usize::from(modifiers.before_visibility) {
            if let Some(visibility) = visibility {
                written.push_str(&format!("{} ", visibility));
            }
        }
        written.push_str(word);
        written.push(' ');
    }
    if usize::from(modifiers.before_visibility) >= modifiers.written().count() {
        if let Some(visibility) = visibility {
            written.push_str(&format!("{} ", visibility));
        }
    }
    text(written)
}

impl<'a> Printer<'a> {
    /// A class: its header, then its body when one is written.
    pub(crate) fn class(&mut self, class: &ClassDecl) -> Document {
        // An interface (the `formatting` spec, "Interfaces Are Printed") has the header of a
        // class with `interface` for `class`, type parameters and no constructor.
        let word = match class.kind {
            ClassKind::Class => "class",
            ClassKind::Interface => "interface",
            ClassKind::FunInterface => "fun interface",
        };
        let mut parts = vec![
            written_modifiers(
                class.visibility_written.then_some(class.visibility),
                &class.modifiers,
            ),
            text(format!("{} {}", word, class.name)),
            self.type_parameters(&class.type_parameters),
        ];
        if let Some(constructor) = &class.constructor {
            if constructor.has_keyword {
                parts.push(text(" "));
                parts.push(written_visibility(constructor.visibility));
                parts.push(text("constructor"));
            }
            parts.push(self.comma_list(
                &constructor.params,
                |parameter| parameter.span,
                |printer, parameter| printer.constructor_parameter(parameter),
                CommaList {
                    open: "(",
                    close: ")",
                    close_offset: constructor.span.end - 1,
                    trailing_comma: true,
                },
            ));
        }
        parts.push(self.supertype_list(&class.supertypes));
        if class.has_body {
            parts.push(text(" "));
            // A data class's generated members are no source (D6 of `data-enum-sealed`).
            let written: Vec<ClassMember> = class
                .members
                .iter()
                .filter(|member| {
                    !matches!(member, ClassMember::Function(function) if function.generated.is_some())
                })
                .cloned()
                .collect();
            parts.push(self.class_member_body(&written, class.span.end - 1));
        }
        concat(parts)
    }

    /// The braced members of a class, an interface or an object expression body, whose
    /// closing brace is at `close`.
    fn class_member_body(&mut self, members: &[ClassMember], close: usize) -> Document {
        let members = self.vertical_list(
            members,
            ClassMember::span,
            |printer, member| printer.class_member(member),
            close,
            |_| BlankLine::AsWritten,
        );
        self.braced(members)
    }

    /// ` : A(), B` after a header, or nothing (the `formatting` spec, "Supertype Lists Are
    /// Printed"): a list that does not fit breaks after its commas, and a break written after
    /// a comma is kept.
    fn supertype_list(&mut self, supertypes: &[Supertype]) -> Document {
        if supertypes.is_empty() {
            return Document::Empty;
        }
        let mut items = vec![text(" : ")];
        let mut rest = Vec::new();
        for (index, supertype) in supertypes.iter().enumerate() {
            let entry = self.supertype(supertype);
            if index == 0 {
                items.push(entry);
                continue;
            }
            rest.push(text(","));
            rest.push(if self.breaks_before(supertype.ty.span.start) {
                hard_line()
            } else {
                line()
            });
            rest.push(entry);
        }
        items.push(indent(concat(rest)));
        group(concat(items))
    }

    /// One supertype: its type, and its constructor's arguments when written.
    fn supertype(&mut self, supertype: &Supertype) -> Document {
        let ty = self.ty(&supertype.ty);
        let Some(arguments) = &supertype.arguments else {
            return ty;
        };
        let call = Expr::new(
            ExprKind::Call {
                callee: Box::new(Expr::new(ExprKind::Ident(String::new()), supertype.ty.span)),
                type_arguments: Vec::new(),
                args: arguments.clone(),
            },
            supertype.span,
        );
        concat(vec![ty, self.call_suffix(&call)])
    }

    /// An object expression: `object`, its supertypes and its body.
    pub(crate) fn object_expression(&mut self, object: &ObjectExpr, span: Span) -> Document {
        concat(vec![
            text("object"),
            self.supertype_list(&object.supertypes),
            text(" "),
            self.class_member_body(&object.members, span.end - 1),
        ])
    }

    /// A parameter of a primary constructor, with its visibility and `val` or `var` as
    /// written.
    fn constructor_parameter(&mut self, parameter: &ConstructorParam) -> Document {
        let Some(property) = parameter.property else {
            return self.parameter(&parameter.param);
        };
        // The annotations come before the property's modifiers.
        let mut plain = parameter.param.clone();
        let annotations = inline_annotations(&plain.annotations);
        plain.annotations.clear();
        // `vararg val xs: Int`, Kotlin's order, which the type checker rejects.
        let vararg = std::mem::take(&mut plain.is_vararg);
        concat(vec![
            text(annotations),
            written_modifiers(property.visibility, &parameter.modifiers),
            text(if vararg { "vararg " } else { "" }),
            text(if property.is_var { "var " } else { "val " }),
            self.parameter(&plain),
        ])
    }

    /// A member of a class body, after its annotations on their own lines.
    fn class_member(&mut self, member: &ClassMember) -> Document {
        let annotations: &[Annotation] = match member {
            ClassMember::Property(property) => &property.annotations,
            ClassMember::Function(function) => &function.function.annotations,
            ClassMember::Constructor(constructor) => &constructor.annotations,
            ClassMember::Class(class) => &class.annotations,
            ClassMember::Init(_) => &[],
        };
        let mut parts = Vec::new();
        let mut rest_start = member.span().start;
        if let Some(last) = annotations.last() {
            for (index, annotation) in annotations.iter().enumerate() {
                if index > 0 {
                    parts.push(self.comments_before(annotation.span.start));
                }
                parts.push(text(annotation.to_string()));
                parts.push(hard_line());
            }
            rest_start = self
                .token_at(last.span.end)
                .map_or(last.span.end, |token| token.span.start);
            parts.push(self.comments_before(rest_start));
        }
        parts.push(match member {
            ClassMember::Property(property) => self.member_property(property),
            ClassMember::Init(init) => self.initializer_block(init),
            ClassMember::Function(member) => {
                let mut function = member.function.clone();
                function.span.start = rest_start;
                // `@Composable`, printed above, is not printed again as `compose`.
                if spells_composable(annotations) {
                    function.is_compose = false;
                }
                let visibility = written_modifiers(
                    member.visibility_written.then_some(function.visibility),
                    &member.modifiers,
                );
                self.function_after_visibility(&function, visibility)
            }
            ClassMember::Constructor(constructor) => self.secondary_constructor(constructor),
            ClassMember::Class(class) => self.class(class),
        });
        concat(parts)
    }

    /// `init` and its block.
    fn initializer_block(&mut self, init: &InitBlock) -> Document {
        concat(vec![text("init "), self.block(&init.block)])
    }

    /// A secondary constructor: its parameters, its delegation and its block.
    fn secondary_constructor(&mut self, constructor: &SecondaryConstructor) -> Document {
        let mut parts = vec![
            written_visibility(constructor.visibility),
            text("constructor"),
        ];
        let open = self
            .find_token(constructor.span.start, &prism_lexer::TokenKind::LParen)
            .map_or(constructor.span.start, |token| token.span.end);
        let close_search = constructor
            .params
            .last()
            .map_or(open, |parameter| parameter.span.end);
        let close_offset = self
            .find_token(close_search, &prism_lexer::TokenKind::RParen)
            .map_or(close_search, |token| token.span.start);
        parts.push(self.comma_list(
            &constructor.params,
            |parameter| parameter.span,
            |printer, parameter| printer.parameter(parameter),
            CommaList {
                open: "(",
                close: ")",
                close_offset,
                trailing_comma: true,
            },
        ));
        if let Some((arguments, span)) = &constructor.delegation {
            // `this(arguments)` is printed as the call it is written as.
            let width = if constructor.super_call { 5 } else { 4 };
            let this_span = Span::new(span.start, span.start + width, span.line, span.column);
            let callee = if constructor.super_call {
                ExprKind::Super { qualifier: None }
            } else {
                ExprKind::This
            };
            let call = Expr::new(
                ExprKind::Call {
                    callee: Box::new(Expr::new(callee, this_span)),
                    type_arguments: Vec::new(),
                    args: arguments.clone(),
                },
                *span,
            );
            parts.push(text(" : "));
            parts.push(self.expression(&call));
        }
        if let Some(body) = &constructor.body {
            parts.push(text(" "));
            parts.push(self.block(body));
        }
        concat(parts)
    }

    /// A member property: its header, its initializer and its accessors in the order written.
    /// An accessor after an initializer starts the next line; a setter always does.
    fn member_property(&mut self, property: &PropertyDecl) -> Document {
        let mut parts = vec![
            written_modifiers(property.visibility, &property.modifiers),
            text(format!(
                "{} {}",
                if property.is_var { "var" } else { "val" },
                property.name
            )),
        ];
        if let Some(ty) = &property.ty {
            parts.push(text(": "));
            parts.push(self.ty(ty));
        }
        if let Some(initializer) = &property.initializer {
            parts.push(text(" ="));
            parts.push(self.right_side(initializer));
        }
        let has_initializer = property.initializer.is_some();
        if property.getter_first {
            if let Some(getter) = &property.getter {
                parts.push(self.member_getter(getter, has_initializer, property.setter.is_some()));
            }
            if let Some(setter) = &property.setter {
                parts.push(self.member_setter(setter));
            }
        } else {
            if let Some(setter) = &property.setter {
                parts.push(self.member_setter(setter));
            }
            if let Some(getter) = &property.getter {
                parts.push(self.member_getter(getter, true, true));
            }
        }
        concat(parts)
    }

    /// A written getter: on the property's line when it was written there, fits and follows no
    /// initializer; otherwise on the next line, indented one level.
    fn member_getter(&mut self, getter: &Getter, own_line: bool, beside_setter: bool) -> Document {
        let start = getter
            .annotations
            .first()
            .map_or(getter.span.start, |annotation| annotation.span.start);
        let get = format!("{}get()", inline_annotations(&getter.annotations));
        let on_its_line = own_line || self.breaks_before(start);
        let comments = self.comments_before(start);
        match &getter.body {
            FunctionBody::Expr(body) => {
                let accessor = concat(vec![
                    comments,
                    text(format!("{} =", get)),
                    self.value_after_equals(body),
                ]);
                if on_its_line {
                    indent(concat(vec![hard_line(), accessor]))
                } else {
                    loose_group(indent_if_break(concat(vec![line(), accessor])))
                }
            }
            FunctionBody::Block(block) if beside_setter || on_its_line => {
                let block = self.block(block);
                indent(concat(vec![
                    hard_line(),
                    comments,
                    text(format!("{} ", get)),
                    block,
                ]))
            }
            FunctionBody::Block(block) => concat(vec![
                text(" "),
                comments,
                text(format!("{} ", get)),
                self.block(block),
            ]),
        }
    }

    /// A setter clause on its own line, indented one level: `private set`, or a written
    /// setter with its visibility.
    fn member_setter(&mut self, clause: &PropertySetter) -> Document {
        let start = clause
            .setter
            .as_ref()
            .and_then(|setter| setter.annotations.first())
            .map_or(clause.span.start, |annotation| annotation.span.start);
        let comments = self.comments_before(start);
        let mut header = vec![hard_line(), comments];
        let Some(setter) = &clause.setter else {
            header.push(written_visibility(clause.visibility));
            header.push(text("set"));
            return indent(concat(header));
        };
        header.push(text(inline_annotations(&setter.annotations)));
        header.push(written_visibility(clause.visibility));
        header.push(text(format!("set({}", setter.parameter)));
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
        indent(concat(header))
    }
}
