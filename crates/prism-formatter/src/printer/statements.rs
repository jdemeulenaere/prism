//! Blocks, statements, loops and the right side of `=`.

use super::{BlankLine, CommaList, Printer};
use crate::document::*;
use prism_ast::*;
use prism_lexer::TokenKind;

/// An item of a block: a statement or the tail expression.
enum BlockItem<'a> {
    Statement(&'a Statement),
    Tail(&'a Expr),
}

impl<'a> Printer<'a> {
    /// Whether `block` was written with braces (an unbraced branch or loop body was not).
    pub(crate) fn is_braced(&self, block: &Block) -> bool {
        self.kind_at(block.span.start) == Some(&TokenKind::LBrace)
            && block.close_brace != block.span
    }

    /// A braced block, always broken over lines, or `{}`.
    pub(crate) fn block(&mut self, block: &Block) -> Document {
        if !self.is_braced(block) {
            let leading = self.comments_before(block.span.start);
            return concat(vec![leading, self.unbraced_body(block)]);
        }
        // Comments before the `{` stay before it only when they are all inline; one that
        // starts or ends its line would put the `{` on another line than its header, so they
        // all move inside the block.
        let leading = if self.comments_break_a_line_before(block.span.start) {
            Document::Empty
        } else {
            self.comments_before(block.span.start)
        };
        let items = self.block_items(block, block.close_brace.start);
        concat(vec![leading, self.braced(items)])
    }

    /// The items of a block or closure body, one per line, with their comments.
    pub(crate) fn block_items(&mut self, block: &Block, close_offset: usize) -> Option<Document> {
        let mut items: Vec<BlockItem> = block.statements.iter().map(BlockItem::Statement).collect();
        if let Some(tail) = &block.tail {
            items.push(BlockItem::Tail(tail));
        }
        self.vertical_list(
            &items,
            |item| match item {
                BlockItem::Statement(statement) => statement.span,
                BlockItem::Tail(tail) => tail.span,
            },
            |printer, item| match item {
                BlockItem::Statement(statement) => printer.statement(statement),
                BlockItem::Tail(tail) => printer.expression_statement(tail),
            },
            close_offset,
            |_| BlankLine::AsWritten,
        )
    }

    /// The single item of an unbraced branch or loop body.
    pub(crate) fn unbraced_body(&mut self, block: &Block) -> Document {
        let mut parts = Vec::new();
        for statement in &block.statements {
            parts.push(self.statement(statement));
        }
        if let Some(tail) = &block.tail {
            parts.push(self.expression_statement(tail));
        }
        concat(parts)
    }

    /// An expression in statement position: a scope block, or any expression.
    fn expression_statement(&mut self, expression: &Expr) -> Document {
        match &expression.kind {
            ExprKind::Block(block) if self.is_braced(block) => self.block(block),
            _ => self.expression(expression),
        }
    }

    pub(crate) fn statement(&mut self, statement: &Statement) -> Document {
        match &statement.kind {
            StatementKind::Local {
                is_var,
                name,
                ty,
                initializer,
                delegate,
            } => {
                let keyword = if *is_var { "var" } else { "val" };
                let annotations = super::annotations::inline_annotations(&statement.annotations);
                let mut parts = vec![text(format!("{}{} {}", annotations, keyword, name))];
                if let Some(ty) = ty {
                    parts.push(text(": "));
                    parts.push(self.ty(ty));
                }
                parts.push(text(if delegate.is_some() { " by" } else { " =" }));
                parts.push(self.right_side(initializer));
                concat(parts)
            }
            StatementKind::Destructure {
                is_var,
                entries,
                initializer,
            } => {
                let keyword = if *is_var { "var" } else { "val" };
                let close_offset = self
                    .token_before(initializer.span.start)
                    .and_then(|equals| self.token_before(equals.span.start))
                    .map_or(initializer.span.start, |close| close.span.start);
                let list = self.comma_list(
                    entries,
                    |entry| entry.field_span.merge(entry.name_span),
                    |_, entry| text(entry.to_string()),
                    CommaList {
                        open: "(",
                        close: ")",
                        close_offset,
                        trailing_comma: true,
                    },
                );
                concat(vec![
                    text(format!("{} ", keyword)),
                    list,
                    text(" ="),
                    self.right_side(initializer),
                ])
            }
            StatementKind::Assign { target, value } => concat(vec![
                self.expression(target),
                self.comments_before_assignment_operator(target.span.end),
                text(" ="),
                self.right_side(value),
            ]),
            StatementKind::CompoundAssign {
                operator,
                target,
                value,
            } => concat(vec![
                self.expression(target),
                self.comments_before_assignment_operator(target.span.end),
                text(format!(" {}=", operator.as_str())),
                self.right_side(value),
            ]),
            StatementKind::Expression(expression) => self.expression_statement(expression),
            StatementKind::While { condition, body } => concat(vec![
                self.condition("while", condition),
                self.loop_body(body),
            ]),
            StatementKind::DoWhile { body, condition } => concat(vec![
                text("do "),
                self.block(body),
                text(" "),
                self.condition("while", condition),
            ]),
            StatementKind::For {
                variable,
                iterable,
                body,
                destructured,
                ..
            } => {
                // `for ((a, b) in xs)`: the declaration that starts the body is the parser's
                // (D7 of `data-enum-sealed`).
                let (variable, body) = match destructured {
                    Some(entries) => {
                        let entries: Vec<String> =
                            entries.iter().map(ToString::to_string).collect();
                        let mut written = body.clone();
                        if !written.statements.is_empty() {
                            written.statements.remove(0);
                        }
                        (
                            format!("({})", entries.join(", ")),
                            std::borrow::Cow::Owned(written),
                        )
                    }
                    None => (variable.clone(), std::borrow::Cow::Borrowed(body)),
                };
                concat(vec![
                    text(format!("for ({} in ", variable)),
                    self.expression(iterable),
                    text(")"),
                    self.loop_body(&body),
                ])
            }
        }
    }

    /// The comments between an assignment's target, ending at `target_end`, and its operator,
    /// when they all stay on the line. One that starts or ends a line would put the operator
    /// on a line of its own, which ends the statement before it: those are left for the
    /// value, which then starts a line after the operator.
    fn comments_before_assignment_operator(&mut self, target_end: usize) -> Document {
        match self.token_at(target_end) {
            Some(operator) if !self.comments_break_a_line_before(operator.span.start) => {
                self.comments_at_end(operator.span.start)
            }
            _ => Document::Empty,
        }
    }

    /// A loop body after its header: ` { ... }`, or an unbraced item on the line when it fits,
    /// otherwise on the next line, indented; a line break written before it is kept.
    fn loop_body(&mut self, body: &Block) -> Document {
        if self.is_braced(body) {
            return concat(vec![text(" "), self.block(body)]);
        }
        let item = self.body_after_header(body.span.start, |printer| printer.unbraced_body(body));
        loose_group(item)
    }

    /// The unbraced body of a branch or loop, starting at `start`, after its header (`if (c)`,
    /// `else`, `while (c)`): on the next line, one level deeper, when the author wrote a line
    /// break before it, and otherwise after a `line` that breaks with the enclosing group (D7
    /// of `kotlin-format`). A comment that ends the header's line stays there.
    pub(crate) fn body_after_header(
        &mut self,
        start: usize,
        print_body: impl FnOnce(&mut Self) -> Document,
    ) -> Document {
        if !self.breaks_before(start) {
            return indent_if_break(concat(vec![line(), print_body(self)]));
        }
        let start = self.annotated_start(start);
        let header_end = self
            .token_before(start)
            .map_or(start, |token| token.span.end);
        let trailing = self.comments_ending_line(header_end, start);
        let body = print_body(self);
        concat(vec![trailing, indent(concat(vec![hard_line(), body]))])
    }

    /// The right side of `=`, `op=` or a `when` branch's `->`, after the operator. A line
    /// break written after the operator is kept (D2 of `kotlin-format`). Otherwise a call,
    /// closure, block, `when` or `if` with a braced branch stays on the line and breaks
    /// inside itself, and anything else moves to the next line, indented, when its first line
    /// does not fit (D6 of `prism-fmt`, D4 of `kotlin-format`).
    pub(crate) fn right_side(&mut self, value: &Expr) -> Document {
        if let Some(kept) = self.kept_break_before(value) {
            kept
        } else if self.stays_on_operator_line(value) && !self.has_comment_before(value.span.start) {
            concat(vec![text(" "), self.expression(value)])
        } else {
            loose_group(indent_if_break(concat(vec![
                line(),
                self.expression(value),
            ])))
        }
    }

    /// The value after the `=` of a named argument, a default value or an accessor, where the
    /// formatter never breaks by itself: on the line of the `=`, or on the next line, one
    /// level deeper, when the author wrote a line break there.
    pub(crate) fn value_after_equals(&mut self, value: &Expr) -> Document {
        match self.kept_break_before(value) {
            Some(kept) => kept,
            None => concat(vec![text(" "), self.expression(value)]),
        }
    }

    /// `value` on the line after its operator, one level deeper, when the author wrote a line
    /// break between the two; a comment that ends the operator's line stays there. A template
    /// written over lines stays on the operator's line, since its later lines are printed as
    /// written (D16 of `string-templates`).
    fn kept_break_before(&mut self, value: &Expr) -> Option<Document> {
        if !self.breaks_before(value.span.start) {
            return None;
        }
        if matches!(value.kind, ExprKind::Template(_))
            && !self.is_parenthesized(value)
            && self.is_multiline_template(value)
        {
            return None;
        }
        let start = self.annotated_start(value.span.start);
        let operator_end = self
            .token_before(start)
            .map_or(start, |token| token.span.end);
        let trailing = self.comments_ending_line(operator_end, start);
        let value = self.expression(value);
        Some(concat(vec![
            trailing,
            indent(concat(vec![hard_line(), value])),
        ]))
    }

    fn stays_on_operator_line(&self, value: &Expr) -> bool {
        if self.is_parenthesized(value) {
            return false;
        }
        match &value.kind {
            ExprKind::Call { .. }
            | ExprKind::Closure { .. }
            | ExprKind::Block(_)
            | ExprKind::When { .. }
            | ExprKind::Try { .. } => true,
            ExprKind::Template(_) => self.is_multiline_template(value),
            ExprKind::If { then_branch, .. } => {
                matches!(&then_branch.kind, ExprKind::Block(block) if self.is_braced(block))
            }
            _ => false,
        }
    }
}
