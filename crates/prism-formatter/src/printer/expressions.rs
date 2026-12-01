//! Expressions: operators, calls and chains, control flow, closures and literals.

use super::annotations::inline_annotations;
use super::{BlankLine, CommaList, Printer, Row, RowIndent};
use crate::document::*;
use prism_ast::*;
use prism_lexer::TokenKind;

/// The binding strength of a binary operator, as in the parser's `Precedence`.
fn precedence(operator: BinaryOp) -> u8 {
    match operator {
        BinaryOp::Or => 2,
        BinaryOp::And => 3,
        BinaryOp::Eq | BinaryOp::NotEq | BinaryOp::Identical | BinaryOp::NotIdentical => 4,
        BinaryOp::Lt | BinaryOp::LtEq | BinaryOp::Gt | BinaryOp::GtEq => COMPARISON,
        BinaryOp::In | BinaryOp::NotIn => MEMBERSHIP,
        BinaryOp::Elvis => 7,
        BinaryOp::Range | BinaryOp::HalfOpenRange => 9,
        BinaryOp::Add | BinaryOp::Sub => 10,
        BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => 11,
    }
}

/// The precedence of a call written infix (`a shl b`, D7 of `numeric-tower`): between `?:` and
/// a range, left-associative.
const INFIX: u8 = 8;

/// The precedence of comparisons, which are non-associative.
const COMPARISON: u8 = 5;

/// The precedence of `in` and `!in`, which are non-associative like comparisons.
const MEMBERSHIP: u8 = 6;

/// Which operand of a binary operator an expression is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

/// One postfix step of a call chain, in source order.
enum Link<'e> {
    Member {
        name: &'e str,
        is_safe_navigation: bool,
        /// Where the member access's target ends; its `.` or `?.` follows.
        target_end: usize,
    },
    Call(&'e Expr),
    Index(&'e Expr),
}

/// A member access of a chain with the calls and indexes after it.
struct Segment {
    has_call: bool,
    /// The author wrote a line break before its `.` or `?.`.
    starts_row: bool,
    /// The comments before its `.` or `?.`.
    leading: Document,
    parts: Vec<Document>,
}

/// What a chain prints between two of its break places.
struct Cell {
    parts: Vec<Document>,
    /// The chain's receiver, with the field accesses after it.
    is_receiver: bool,
    has_call: bool,
}

impl Cell {
    fn member(segment: Segment) -> Self {
        Cell {
            parts: segment.parts,
            is_receiver: false,
            has_call: segment.has_call,
        }
    }
}

/// Whether an expression extends as far to the right as it can (an `if` whose last branch is
/// unbraced, a `return` with a value), so that an operator after it would be absorbed.
fn is_open_ended(expression: &Expr) -> bool {
    match &expression.kind {
        ExprKind::If {
            then_branch,
            else_branch,
            ..
        } => match else_branch {
            Some(else_branch) => !matches!(else_branch.kind, ExprKind::Block(_)),
            None => !matches!(then_branch.kind, ExprKind::Block(_)),
        },
        ExprKind::Return(_, value) => value.is_some(),
        ExprKind::Throw(_) => true,
        ExprKind::Unary { expr, .. } => is_open_ended(expr),
        ExprKind::Binary { right, .. } => is_open_ended(right),
        _ => false,
    }
}

impl<'a> Printer<'a> {
    /// An expression, after the comments that precede it, in the parentheses it was written in
    /// (D5).
    pub(crate) fn expression(&mut self, expression: &Expr) -> Document {
        if let ExprKind::Block(block) = &expression.kind {
            if self.is_braced(block) && !self.is_parenthesized(expression) {
                // A block places the comments before its `{` itself.
                return self.block(block);
            }
        }
        let leading = self.comments_before(expression.span.start);
        // Annotations stay inline before what they annotate (D11 of `kotlin-spellings`).
        let annotations = text(inline_annotations(expression.annotations()));
        let printed = self.expression_kind(expression);
        if self.is_parenthesized(expression) {
            // A comment before the `)` stays before it: after it, a comment that ends its line
            // would end the expression there, before an operator or a `.` that follows.
            let closing = self.comments_before_closing_parenthesis(expression);
            concat(vec![
                leading,
                annotations,
                text("("),
                printed,
                closing,
                text(")"),
            ])
        } else {
            concat(vec![leading, annotations, printed])
        }
    }

    /// The comments before the `)` that closes the parenthesized `expression`, after what
    /// precedes them.
    fn comments_before_closing_parenthesis(&mut self, expression: &Expr) -> Document {
        match self.token_before(expression.span.end) {
            Some(close) if close.kind == TokenKind::RParen => {
                let offset = close.span.start;
                self.comments_dangling(offset, true)
            }
            _ => Document::Empty,
        }
    }

    /// An expression in parentheses if `needed` and it was not written in them.
    fn expression_in_parentheses_if(&mut self, expression: &Expr, needed: bool) -> Document {
        if needed && !self.is_parenthesized(expression) {
            let leading = self.comments_before(expression.span.start);
            let annotations = text(inline_annotations(expression.annotations()));
            let printed = self.expression_kind(expression);
            concat(vec![leading, annotations, text("("), printed, text(")")])
        } else {
            self.expression(expression)
        }
    }

    /// Whether `expression` was written in parentheses: its span then starts before its left
    /// operand, or at a `(` for an expression without one.
    pub(crate) fn is_parenthesized(&self, expression: &Expr) -> bool {
        let leftmost = match &expression.kind {
            ExprKind::Binary { left, .. } => Some(left),
            ExprKind::Call { callee, .. } if expression.is_infix_call() => match &callee.kind {
                ExprKind::MemberAccess { target, .. } => Some(target),
                _ => Some(callee),
            },
            ExprKind::Call { callee, .. } => Some(callee),
            ExprKind::MemberAccess { target, .. } | ExprKind::Index { target, .. } => Some(target),
            ExprKind::TypeTest { expr, .. } | ExprKind::Cast { expr, .. } => Some(expr),
            _ => None,
        };
        match leftmost {
            Some(child) => expression.span.start < child.span.start,
            None => self.kind_at(expression.span.start) == Some(&TokenKind::LParen),
        }
    }

    /// The start of the last token of `expression` itself: the `)`, `]` or `}` that closes a
    /// call, an index or a `when`, before the `)` of each pair of parentheses the expression
    /// was written in, which its span includes.
    fn closing_token_start(&self, expression: &Expr) -> usize {
        let leftmost = match &expression.kind {
            ExprKind::Binary { left, .. } => Some(left),
            ExprKind::Call { callee, .. } if expression.is_infix_call() => match &callee.kind {
                ExprKind::MemberAccess { target, .. } => Some(target),
                _ => Some(callee),
            },
            ExprKind::Call { callee, .. } => Some(callee),
            ExprKind::MemberAccess { target, .. } | ExprKind::Index { target, .. } => Some(target),
            ExprKind::TypeTest { expr, .. } | ExprKind::Cast { expr, .. } => Some(expr),
            _ => None,
        };
        // The `(`s before the expression's own first token.
        let own_start = leftmost.map_or(usize::MAX, |child| child.span.start);
        let wrapping = self.tokens[self.token_index_at(expression.span.start)..]
            .iter()
            .take_while(|token| {
                token.span.start < own_start
                    && matches!(token.kind, TokenKind::LParen | TokenKind::Annotation { .. })
            })
            .filter(|token| token.kind == TokenKind::LParen)
            .count();
        let after = self
            .tokens
            .partition_point(|token| token.span.end <= expression.span.end);
        match after.checked_sub(1 + wrapping) {
            Some(index) => self.tokens[index].span.start,
            None => expression.span.end.saturating_sub(1),
        }
    }

    fn expression_kind(&mut self, expression: &Expr) -> Document {
        match &expression.kind {
            ExprKind::Literal(_) => text(self.literal_text(expression)),
            ExprKind::Ident(name) => text(name.clone()),
            ExprKind::This => text("this"),
            ExprKind::Super { qualifier: None } => text("super"),
            ExprKind::Super {
                qualifier: Some((name, _)),
            } => text(format!("super<{}>", name)),
            ExprKind::Object(object) => self.object_expression(object, expression.span),
            ExprKind::Break => text("break"),
            ExprKind::Continue => text("continue"),
            ExprKind::Binary { .. } => self.binary(expression),
            ExprKind::Unary { op, expr } => {
                // A cast binds looser than a prefix operator: `-(x as Double)`.
                let needs_parentheses = matches!(
                    expr.kind,
                    ExprKind::Binary { .. } | ExprKind::TypeTest { .. } | ExprKind::Cast { .. }
                );
                let starts_with_minus = *op == UnaryOp::Neg && self.starts_with_minus(expr);
                let operator = if starts_with_minus { "- " } else { op.as_str() };
                concat(vec![
                    text(operator),
                    self.expression_in_parentheses_if(expr, needs_parentheses),
                ])
            }
            ExprKind::Call { .. } if expression.is_infix_call() => self.infix_call(expression),
            ExprKind::Call { .. } | ExprKind::MemberAccess { .. } | ExprKind::Index { .. } => {
                self.chain(expression)
            }
            ExprKind::Block(block) => self.block(block),
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => self.if_expression(cond, then_branch, else_branch.as_deref()),
            ExprKind::When {
                subject,
                target,
                branches,
            } => {
                let close_offset = self.closing_token_start(expression);
                self.when(
                    subject.as_deref(),
                    target.as_deref(),
                    branches,
                    close_offset,
                )
            }
            ExprKind::Return(label, value) => {
                let keyword = match label {
                    Some(label) => format!("return@{}", label.name),
                    None => "return".to_string(),
                };
                match value {
                    Some(value) => concat(vec![text(keyword + " "), self.expression(value)]),
                    None => text(keyword),
                }
            }
            ExprKind::Throw(value) => concat(vec![text("throw "), self.expression(value)]),
            ExprKind::Try {
                body,
                catches,
                finally,
            } => self.try_expression(body, catches, finally.as_deref()),
            ExprKind::Closure {
                params,
                arrow,
                body,
            } => self.closure(params, arrow.is_some(), body, expression.span),
            ExprKind::Template(parts) => self.template(expression, parts),
            ExprKind::Increment {
                target,
                decrement,
                prefix,
            } => self.increment(target, *decrement, *prefix),
            // A type test binds like `in`: an operand that binds no tighter is in parentheses.
            ExprKind::TypeTest { expr, ty, negated } => {
                let needed = match &expr.kind {
                    ExprKind::Binary { op, .. } => precedence(*op) <= MEMBERSHIP,
                    _ => is_open_ended(expr),
                };
                self.type_operator(expr, needed, if *negated { " !is " } else { " is " }, ty)
            }
            // A cast binds tighter than every binary operator and looser than a prefix one.
            ExprKind::Cast { expr, ty, safe } => {
                let needed = matches!(
                    expr.kind,
                    ExprKind::Binary { .. } | ExprKind::TypeTest { .. }
                ) || is_open_ended(expr);
                self.type_operator(expr, needed, if *safe { " as? " } else { " as " }, ty)
            }
        }
    }

    /// A type test or a cast (`formatting`, "Type Tests and Casts Are Printed"): the operand,
    /// the operator with one space on each side, and the type, with no place for a line break
    /// between them: a break before the operator would end the expression.
    fn type_operator(
        &mut self,
        operand: &Expr,
        needs_parentheses: bool,
        operator: &'static str,
        ty: &Type,
    ) -> Document {
        let operand = self.expression_in_parentheses_if(operand, needs_parentheses);
        concat(vec![operand, text(operator), self.ty(ty)])
    }

    // --- String templates ---

    /// The indices of the `TemplateStart` and `TemplateEnd` tokens of `template`, past the
    /// parentheses it may be written in.
    fn template_tokens(&self, template: &Expr) -> (usize, usize) {
        let start = self.token_index_at(template.span.start)
            + self.tokens[self.token_index_at(template.span.start)..]
                .iter()
                .position(|token| token.kind == TokenKind::TemplateStart)
                .expect("a template starts with a TemplateStart token");
        let mut depth = 0usize;
        for (index, token) in self.tokens.iter().enumerate().skip(start) {
            match token.kind {
                TokenKind::TemplateStart => depth += 1,
                TokenKind::TemplateEnd => {
                    depth -= 1;
                    if depth == 0 {
                        return (start, index);
                    }
                }
                _ => {}
            }
        }
        unreachable!("a parsed template ends with a TemplateEnd token")
    }

    /// Whether `template` was written over several lines, so that it is kept as written and
    /// stays on the line of the operator before it.
    pub(crate) fn is_multiline_template(&self, template: &Expr) -> bool {
        let (start, end) = self.template_tokens(template);
        !self.same_line(self.tokens[start].span.start, self.tokens[end].span.end)
    }

    /// A string template (D14 of `string-templates`): its text runs and `$name` parts exactly as
    /// written, and each `${...}` part's expression formatted flat, so a template never breaks
    /// across lines. A template whose expression parts hold a comment or a newline, or an
    /// expression that always breaks, is printed exactly as written, and the comments inside it
    /// are passed.
    fn template(&mut self, template: &Expr, parts: &[TemplatePart]) -> Document {
        let (start, end) = self.template_tokens(template);
        let source_start = self.tokens[start].span.start;
        let source_end = self.tokens[end].span.end;
        let verbatim_source = |printer: &mut Self| {
            while printer.has_comment_before(source_end) {
                printer.take_comment();
            }
            verbatim(printer.slice(Span::new(source_start, source_end, 0, 0)))
        };
        let first_comment_after = self
            .comments
            .partition_point(|comment| comment.span.start < source_start);
        let holds_comment = self
            .comments
            .get(first_comment_after)
            .is_some_and(|comment| comment.span.start < source_end);
        if !self.same_line(source_start, source_end) || holds_comment {
            return verbatim_source(self);
        }
        let mut expressions = parts.iter().filter_map(|part| match part {
            TemplatePart::Expression(expression) => Some(expression),
            TemplatePart::Text(_) => None,
        });
        let mut printed = vec![text("\"")];
        let mut index = start + 1;
        while index < end {
            let token = &self.tokens[index];
            match token.kind {
                TokenKind::TemplateText(_) => printed.push(text(self.slice(token.span))),
                TokenKind::TemplateName(_) => {
                    expressions.next();
                    printed.push(text(self.slice(token.span)));
                }
                TokenKind::TemplateExpressionStart => {
                    let expression = expressions
                        .next()
                        .expect("every '${' of a template holds an expression part");
                    let part = self.expression(expression);
                    if part.forces_break() {
                        return verbatim_source(self);
                    }
                    printed.push(concat(vec![text("${"), flat(part), text("}")]));
                    // Skip the part's tokens, up to its matching `}`.
                    let mut depth = 0usize;
                    loop {
                        index += 1;
                        match self.tokens[index].kind {
                            TokenKind::TemplateExpressionStart => depth += 1,
                            TokenKind::TemplateExpressionEnd if depth == 0 => break,
                            TokenKind::TemplateExpressionEnd => depth -= 1,
                            _ => {}
                        }
                    }
                }
                _ => unreachable!("a template's own tokens are text, names and parts"),
            }
            index += 1;
        }
        printed.push(text("\""));
        concat(printed)
    }

    /// Whether an operand printed after a prefix `-` starts with `-`, which would join into
    /// `--`.
    fn starts_with_minus(&self, operand: &Expr) -> bool {
        if self.is_parenthesized(operand) {
            return false;
        }
        match &operand.kind {
            ExprKind::Unary {
                op: UnaryOp::Neg, ..
            } => true,
            // `- --x`: a `-` directly before a prefix decrement would lex as `--` and `-`.
            ExprKind::Increment {
                decrement: true,
                prefix: true,
                ..
            } => operand.annotations().is_empty(),
            ExprKind::Literal(_) => self.literal_text(operand).starts_with('-'),
            ExprKind::Binary { left, .. } => self.starts_with_minus(left),
            _ => false,
        }
    }

    /// A literal's source text (D5), past the parentheses around it; the `i64::MIN` literal is
    /// its `-` and its digits.
    fn literal_text(&self, literal: &Expr) -> String {
        let mut index = self
            .tokens
            .partition_point(|t| t.span.start < literal.span.start);
        while self.tokens[index].kind == TokenKind::LParen {
            index += 1;
        }
        let token = &self.tokens[index];
        if token.kind == TokenKind::Minus {
            format!("-{}", self.slice(self.tokens[index + 1].span))
        } else {
            self.slice(token.span).to_string()
        }
    }

    // --- Operators ---

    /// A binary expression and the operators of its precedence chained to its left, in rows
    /// (D5 of `kotlin-format`): a row breaks after each of its operators, or before `?:`, when
    /// it does not fit (D6 of `prism-fmt`). Ranges never break.
    ///
    /// Operators written with no parentheses between them are one run, whatever their
    /// precedences, and its outermost operator decides the indentation of every continuation
    /// line in it, as in Android Studio's formatter: two levels from the line the run starts
    /// on; none of its own in the condition of an `if` or a `while`, which is indented as a
    /// whole; and for `?:`, one level before each `?:` and none for the operators under it.
    fn binary(&mut self, expression: &Expr) -> Document {
        let inherited = self.run_indent.take();
        let ExprKind::Binary { op, .. } = &expression.kind else {
            unreachable!("binary is only called on binary expressions");
        };
        let level = precedence(*op);
        let mut rest = Vec::new();
        let mut first = expression;
        while let ExprKind::Binary { op, left, right } = &first.kind {
            let chains = std::ptr::eq(first, expression)
                || precedence(*op) == level && !self.is_parenthesized(first);
            if !chains {
                break;
            }
            rest.push((*op, right.as_ref()));
            first = left;
        }
        rest.reverse();
        if std::ptr::eq(first, expression) {
            unreachable!("a binary expression has a left operand");
        }
        if matches!(op, BinaryOp::Range | BinaryOp::HalfOpenRange) {
            // A range has no line of its own: a run in one of its operands is laid out as
            // the range would be.
            let mut parts = vec![self.operand(first, level, Side::Left, inherited)];
            for (operator, right) in rest {
                parts.push(text(operator.as_str()));
                parts.push(self.operand(right, level, Side::Right, inherited));
            }
            return concat(parts);
        }
        // This run's rows, and the runs that are its operands.
        let (indentation, nested) = match inherited {
            Some(inherited) => (inherited, inherited),
            None if *op == BinaryOp::Elvis => (RowIndent::Level, RowIndent::None),
            None => (RowIndent::Continuation, RowIndent::Continuation),
        };
        let first_document = self.operand(first, level, Side::Left, Some(nested));
        // Each operand is a cell, with the operator that follows it, or after the `?:` that
        // precedes it. A line break written on either side of an operator starts a row.
        let mut rows = vec![Row::default()];
        let mut cell = vec![first_document];
        let mut previous_end = first.span.end;
        for (operator, right) in rest {
            // The operator ends a row, and `?:` starts one: the comments around the operator
            // go where they stay on the next run.
            let is_elvis = operator == BinaryOp::Elvis;
            let operator_start = self
                .token_at(previous_end)
                .map_or(previous_end, |token| token.span.start);
            // A comment that starts or ends a line, printed before the right operand, starts a
            // row as a written line break does.
            let starts_row = self.breaks_between(previous_end, right.span.start)
                || self.comments_break_a_line_before(right.span.start);
            let operator_text = if is_elvis {
                Document::Empty
            } else {
                text(format!(" {}", operator.as_str()))
            };
            // The comments before `?:` belong to the row it ends; those after it stay with
            // its operand.
            let row_end = if is_elvis {
                operator_start
            } else {
                right.span.start
            };
            if self.comments_break_a_line_before(operator_start) {
                // A comment that ends the operand's line stays there, after the operator.
                cell.push(operator_text);
                cell.push(self.inline_comments_at_end(row_end));
            } else {
                // A comment between the operand and the operator stays before the operator.
                cell.push(self.comments_at_end(operator_start));
                cell.push(operator_text);
                if starts_row {
                    // A comment after the operator, on its line, stays there.
                    cell.push(self.inline_comments_at_end(row_end));
                }
            }
            let finished = std::mem::take(&mut cell);
            rows.last_mut()
                .expect("there is always a row")
                .cells
                .push(concat(finished));
            if starts_row {
                // The comments on lines of their own go before the next row.
                rows.push(Row {
                    leading: self.comments_before(row_end),
                    cells: Vec::new(),
                });
            }
            if operator == BinaryOp::Elvis {
                cell.push(text("?: "));
            }
            cell.push(self.operand(right, level, Side::Right, Some(nested)));
            previous_end = right.span.end;
        }
        rows.last_mut()
            .expect("there is always a row")
            .cells
            .push(concat(cell));
        let printed = Self::rows(rows, line, indentation);
        if inherited.is_none() && indentation == RowIndent::Continuation {
            // The outermost run: its continuation lines, and those of the runs in its
            // operands, are indented from here.
            anchor(printed)
        } else {
            printed
        }
    }

    /// An operand of a binary operator of precedence `level`, in parentheses where the
    /// grammar needs them. An operand that is itself a run of operators, with no parentheses
    /// around it, belongs to the run it is an operand of and indents its lines as `nested`
    /// says; `None` when nothing holds it (the bounds of a range pattern).
    fn operand(
        &mut self,
        operand: &Expr,
        level: u8,
        side: Side,
        nested: Option<RowIndent>,
    ) -> Document {
        let needed = match &operand.kind {
            ExprKind::Binary { op, .. } => {
                let inner = precedence(*op);
                inner < level
                    || inner == level
                        && (side == Side::Right || level == COMPARISON || level == MEMBERSHIP)
            }
            // A type test binds like `in`; its right operand is a type, so it chains to the
            // left.
            ExprKind::TypeTest { .. } => {
                MEMBERSHIP < level || MEMBERSHIP == level && side == Side::Right
            }
            _ if operand.is_infix_call() => INFIX < level || INFIX == level && side == Side::Right,
            _ => side == Side::Left && is_open_ended(operand),
        };
        if !needed
            && matches!(operand.kind, ExprKind::Binary { .. })
            && !self.is_parenthesized(operand)
        {
            self.run_indent = nested;
        }
        self.expression_in_parentheses_if(operand, needed)
    }

    /// A call written infix, `left word right`, as written (D7 of `numeric-tower`): an operand
    /// that binds no tighter than the call is in parentheses, the right one also at the call's
    /// own precedence, since infix calls chain to the left.
    fn infix_call(&mut self, expression: &Expr) -> Document {
        let ExprKind::Call { callee, args, .. } = &expression.kind else {
            unreachable!("an infix call is a call");
        };
        let ExprKind::MemberAccess { target, member, .. } = &callee.kind else {
            unreachable!("an infix call's callee is a member access");
        };
        let left = self.operand(target, INFIX, Side::Left, None);
        let right = self.operand(&args[0].value, INFIX, Side::Right, None);
        concat(vec![left, text(format!(" {} ", member)), right])
    }

    // --- Calls and chains ---

    /// A chain of member accesses, calls and indexes, in rows (D5 of `kotlin-format`): a line
    /// break written before a `.` or `?.` is kept, and a row of a chain with two or more calls
    /// that does not fit breaks before each `.` or `?.` starting a call, keeping the receiver
    /// and its field accesses on the first line (D6 of `prism-fmt`).
    fn chain(&mut self, expression: &Expr) -> Document {
        let mut links = Vec::new();
        let mut root = expression;
        loop {
            let next = match &root.kind {
                ExprKind::MemberAccess {
                    target,
                    member,
                    is_safe_nav,
                } => {
                    links.push(Link::Member {
                        name: member,
                        is_safe_navigation: *is_safe_nav,
                        target_end: target.span.end,
                    });
                    target
                }
                // A call written infix is a chain's receiver, never one of its links.
                ExprKind::Call { .. } if root.is_infix_call() => break,
                ExprKind::Call { callee, .. } => {
                    links.push(Link::Call(root));
                    callee
                }
                ExprKind::Index { target, .. } => {
                    links.push(Link::Index(root));
                    target
                }
                _ => break,
            };
            root = next;
            if self.is_parenthesized(root) {
                break;
            }
        }
        links.reverse();

        let needs_parentheses = root.is_infix_call()
            || matches!(
                root.kind,
                ExprKind::Binary { .. }
                    | ExprKind::Unary { .. }
                    | ExprKind::TypeTest { .. }
                    | ExprKind::Cast { .. }
                    | ExprKind::If { .. }
                    | ExprKind::Return(..)
                    | ExprKind::Throw(_)
            )
            || matches!(root.kind, ExprKind::Literal(_))
                && self.literal_text(root).starts_with('-');
        let root_document = self.expression_in_parentheses_if(root, needs_parentheses);

        // Segments: the links before the first member access belong to the head; each member
        // access starts a segment holding the calls and indexes after it.
        let mut head = vec![root_document];
        let mut segments: Vec<Segment> = Vec::new();
        for link in &links {
            match link {
                Link::Member {
                    name,
                    is_safe_navigation,
                    target_end,
                } => {
                    let dot_token = self.tokens[self.token_index_at(*target_end)..]
                        .iter()
                        .find(|t| matches!(t.kind, TokenKind::Dot | TokenKind::QuestionDot));
                    let dot_offset = dot_token.map_or(*target_end, |t| t.span.start);
                    // The member's name follows the `.`; a comment between the two is printed
                    // before the `.`, the only place of the two where a line may break.
                    let name_offset = dot_token.map_or(dot_offset, |t| {
                        self.token_at(t.span.end)
                            .map_or(t.span.end, |name| name.span.start)
                    });
                    // The author wrote a line break before the `.` (D1 of `kotlin-format`), or
                    // a comment printed before it starts or ends a line.
                    let starts_row = self.breaks_before(dot_offset)
                        || self.comments_break_a_line_before(name_offset);
                    // The comments written on the line of what precedes a member that starts
                    // a row stay there; any other stays before the member.
                    let trailing = if starts_row {
                        self.inline_comments_at_end(name_offset)
                    } else {
                        Document::Empty
                    };
                    match segments.last_mut() {
                        Some(segment) => segment.parts.push(trailing),
                        None => head.push(trailing),
                    }
                    let leading = self.comments_before(name_offset);
                    let dot = if *is_safe_navigation { "?." } else { "." };
                    segments.push(Segment {
                        has_call: false,
                        starts_row,
                        leading,
                        parts: vec![text(format!("{}{}", dot, name))],
                    });
                }
                Link::Call(call) => {
                    let suffix = self.call_suffix(call);
                    match segments.last_mut() {
                        Some(segment) => {
                            segment.has_call = true;
                            segment.parts.push(suffix);
                        }
                        None => head.push(suffix),
                    }
                }
                Link::Index(index_expression) => {
                    let suffix = self.index_suffix(index_expression);
                    match segments.last_mut() {
                        Some(segment) => segment.parts.push(suffix),
                        None => head.push(suffix),
                    }
                }
            }
        }
        // Cells: a chain of two calls or more may break before each `.` that starts a call, so
        // the field accesses before the first call stay with the receiver and, after it, each
        // run of field accesses joins the call that ends it, or the last call. A member
        // written at the start of a line starts a row, and a cell of its own.
        let breakable = segments.iter().filter(|segment| segment.has_call).count() >= 2;
        let mut rows = vec![Row::default()];
        let mut cell = Cell {
            parts: head,
            is_receiver: true,
            has_call: false,
        };
        // Field accesses after a call, until the call that ends them or the end of the row.
        let mut pending: Vec<Document> = Vec::new();
        for mut segment in segments {
            if segment.starts_row {
                cell.parts.append(&mut pending);
                let leading = std::mem::take(&mut segment.leading);
                let finished = std::mem::replace(&mut cell, Cell::member(segment));
                let row = rows.last_mut().expect("there is always a row");
                row.cells.push(concat(finished.parts));
                rows.push(Row {
                    leading,
                    cells: Vec::new(),
                });
                continue;
            }
            // Within a row, the comments before a member stay before it.
            segment
                .parts
                .insert(0, std::mem::take(&mut segment.leading));
            if !breakable {
                cell.parts.extend(segment.parts);
            } else if !segment.has_call {
                if cell.has_call {
                    pending.extend(segment.parts);
                } else {
                    cell.parts.extend(segment.parts);
                }
            } else if cell.has_call || cell.is_receiver {
                let mut next = Cell::member(segment);
                pending.append(&mut next.parts);
                next.parts = std::mem::take(&mut pending);
                let finished = std::mem::replace(&mut cell, next);
                let row = rows.last_mut().expect("there is always a row");
                row.cells.push(concat(finished.parts));
            } else {
                cell.has_call = true;
                cell.parts.extend(segment.parts);
            }
        }
        cell.parts.append(&mut pending);
        rows.last_mut()
            .expect("there is always a row")
            .cells
            .push(concat(cell.parts));
        Self::rows(rows, soft_line, RowIndent::Level)
    }

    /// A call's type arguments, argument list and trailing lambda. An empty argument list
    /// before a trailing lambda is dropped (D5).
    pub(crate) fn call_suffix(&mut self, call: &Expr) -> Document {
        let ExprKind::Call {
            type_arguments,
            args,
            ..
        } = &call.kind
        else {
            unreachable!("a call link is a call expression");
        };
        let mut parts = Vec::new();
        if !type_arguments.is_empty() {
            parts.push(self.type_arguments(type_arguments));
        }
        let trailing = args.last().filter(|argument| argument.is_trailing_lambda);
        let regular = match trailing {
            Some(_) => &args[..args.len() - 1],
            None => &args[..],
        };
        // The parentheses stay when a comment lies between them and the lambda: without
        // them, a comment that ends its line would separate the lambda from its call.
        let holds_comment =
            trailing.is_some_and(|lambda| self.has_comment_before(lambda.value.span.start));
        if trailing.is_none() || !regular.is_empty() || holds_comment {
            let close_offset = match trailing {
                Some(lambda) => {
                    let start = self.annotated_start(lambda.value.span.start);
                    self.token_before(start).map_or(start, |t| t.span.start)
                }
                None => self.closing_token_start(call),
            };
            parts.push(self.comma_list(
                regular,
                |argument| argument.span,
                |printer, argument| printer.argument(argument),
                CommaList {
                    open: "(",
                    close: ")",
                    close_offset,
                    trailing_comma: true,
                },
            ));
        }
        if let Some(lambda) = trailing {
            parts.push(text(" "));
            parts.push(self.expression(&lambda.value));
        }
        concat(parts)
    }

    /// The `[...]` of an index expression: one index as written, several as an argument list
    /// (D17 of `operator-conventions`).
    fn index_suffix(&mut self, index_expression: &Expr) -> Document {
        let ExprKind::Index { indices, .. } = &index_expression.kind else {
            unreachable!("an index link is an index expression");
        };
        if let [index] = &indices[..] {
            // A comment between the index and the `]` stays before the `]`: after it, it would
            // put a newline before whatever follows the index, such as the `=` of an
            // assignment, which would end the statement there.
            let index = self.expression(index);
            let close_offset = self.closing_token_start(index_expression);
            let comments = self.comments_dangling(close_offset, true);
            return concat(vec![text("["), index, comments, text("]")]);
        }
        self.comma_list(
            indices,
            |index| index.span,
            |printer, index| printer.expression(index),
            CommaList {
                open: "[",
                close: "]",
                close_offset: self.closing_token_start(index_expression),
                trailing_comma: true,
            },
        )
    }

    fn argument(&mut self, argument: &CallArg) -> Document {
        // A spread's `*` sits directly before its expression, after `name = ` when named (D15
        // of `vararg`).
        let spread = if argument.is_spread { "*" } else { "" };
        match &argument.name {
            Some(name) if argument.is_spread => concat(vec![
                text(format!("{} = {}", name, spread)),
                self.expression(&argument.value),
            ]),
            // A line break written after the `=` is kept.
            Some(name) => concat(vec![
                text(format!("{} =", name)),
                self.value_after_equals(&argument.value),
            ]),
            None if argument.is_spread => {
                concat(vec![text(spread), self.expression(&argument.value)])
            }
            None => self.expression(&argument.value),
        }
    }

    // --- Control flow ---

    /// The body of an `if` branch: a braced block, or the item of an unbraced one.
    fn branch_body(&mut self, branch: &Expr) -> Document {
        match &branch.kind {
            ExprKind::Block(block) if !self.is_braced(block) && !self.is_parenthesized(branch) => {
                self.unbraced_body(block)
            }
            _ => self.expression(branch),
        }
    }

    fn is_braced_branch(&self, branch: &Expr) -> bool {
        matches!(&branch.kind, ExprKind::Block(block) if self.is_braced(block))
            && !self.is_parenthesized(branch)
    }

    /// An unbraced branch after `if (c)` or `else`.
    fn unbraced_branch(&mut self, branch: &Expr) -> Document {
        self.body_after_header(branch.span.start, |printer| printer.branch_body(branch))
    }

    /// `if (c) { ... } else { ... }`, or with unbraced branches on one line when they fit,
    /// otherwise each on its own indented line after `if (c)` and `else` (D6 of `prism-fmt`).
    /// A line break written before an unbraced branch or before its `else` is kept (D7 of
    /// `kotlin-format`).
    fn if_expression(
        &mut self,
        condition: &Expr,
        then_branch: &Expr,
        else_branch: Option<&Expr>,
    ) -> Document {
        let head = self.condition("if", condition);
        if self.is_braced_branch(then_branch) {
            let mut parts = vec![head, text(" "), self.expression(then_branch)];
            if let Some(else_branch) = else_branch {
                if self.is_braced_branch(else_branch)
                    || matches!(else_branch.kind, ExprKind::If { .. })
                        && !self.is_parenthesized(else_branch)
                {
                    parts.push(text(" else "));
                    parts.push(self.expression(else_branch));
                } else {
                    parts.push(text(" else"));
                    let body = self.unbraced_branch(else_branch);
                    parts.push(loose_group(body));
                }
            }
            return concat(parts);
        }
        let mut parts = vec![head, self.unbraced_branch(then_branch)];
        let Some(else_branch) = else_branch else {
            return loose_group(concat(parts));
        };
        // The comments before `else` stay before it.
        let else_token = self.find_token(then_branch.span.end, &TokenKind::Else);
        if let Some(token) = else_token {
            let start = token.span.start;
            parts.push(self.comments_at_end(start));
        }
        parts.push(if else_token.is_some_and(|t| t.is_preceded_by_newline) {
            hard_line()
        } else {
            line()
        });
        if self.is_braced_branch(else_branch) {
            parts.push(text("else"));
            let header = loose_group(concat(parts));
            return concat(vec![header, text(" "), self.expression(else_branch)]);
        }
        if matches!(else_branch.kind, ExprKind::If { .. }) && !self.is_parenthesized(else_branch) {
            parts.push(text("else "));
            parts.push(self.expression(else_branch));
        } else {
            parts.push(text("else"));
            parts.push(self.unbraced_branch(else_branch));
        }
        loose_group(concat(parts))
    }

    /// `try { ... } catch (e: T) { ... } finally { ... }` in Kotlin's style, keeping any comments
    /// written before `catch` or `finally`.
    fn try_expression(
        &mut self,
        body: &prism_ast::Block,
        catches: &[prism_ast::CatchClause],
        finally: Option<&prism_ast::Block>,
    ) -> Document {
        let mut parts = vec![text("try "), self.block(body)];
        let mut previous_end = body.span.end;
        for clause in catches {
            let before = clause.span.start;
            if self.comment_before(before).is_some() {
                let inline = self.inline_comments_at_end(before);
                parts.push(inline);
                parts.push(hard_line());
                parts.push(self.comments_before(before));
            } else {
                parts.push(text(" "));
            }
            parts.push(text(format!("catch ({}: ", clause.name)));
            parts.push(self.ty(&clause.ty));
            parts.push(text(") "));
            parts.push(self.block(&clause.body));
            previous_end = clause.body.span.end;
        }
        if let Some(finally_block) = finally {
            let finally_start = self
                .find_token(previous_end, &TokenKind::Finally)
                .map_or(finally_block.span.start, |token| token.span.start);
            if self.comment_before(finally_start).is_some() {
                let inline = self.inline_comments_at_end(finally_start);
                parts.push(inline);
                parts.push(hard_line());
                parts.push(self.comments_before(finally_start));
            } else {
                parts.push(text(" "));
            }
            parts.push(text("finally "));
            parts.push(self.block(finally_block));
        }
        concat(parts)
    }

    /// `keyword (condition)`, the header of an `if`, a `while` or a `do`/`while`, as Android
    /// Studio's formatter lays it out. What the condition prints after its first line is one
    /// level deeper than the keyword, whatever it is, and a run of operators adds nothing to
    /// that. The `)` goes on a line of its own when the condition is printed over several
    /// lines, the lines of closures not counted, whether the author or the width broke it;
    /// otherwise it stays after the condition, or on its own line after a closure over lines
    /// when the author wrote it there. A comment before the `)` stays before it.
    pub(crate) fn condition(&mut self, keyword: &str, condition: &Expr) -> Document {
        let close = self.find_token(condition.span.end, &TokenKind::RParen);
        let close_offset = close.map_or(condition.span.end, |token| token.span.start);
        // A run of `?:` keeps its own level under the condition's.
        if matches!(&condition.kind, ExprKind::Binary { op, .. } if *op != BinaryOp::Elvis)
            && !self.is_parenthesized(condition)
        {
            self.run_indent = Some(RowIndent::None);
        }
        let printed = self.expression(condition);
        let closes_a_line = self.breaks_before(close_offset);
        let comments = self.comments_dangling(close_offset, true);
        let inside = indent(concat(vec![printed, comments]));
        let inside = if closes_a_line && inside.forces_break() {
            concat(vec![inside, hard_line()])
        } else {
            break_after_lines(inside)
        };
        concat(vec![text(format!("{} (", keyword)), inside, text(")")])
    }

    /// `when (subject)`. A run of operators that does not fit breaks after its operators and
    /// its `)` goes on a line of its own; around a subject written over lines, the `)` stays
    /// on the line the author wrote it on, as Android Studio's formatter leaves it. A comment
    /// before the `)` stays before it.
    fn when_subject(&mut self, declaration: Option<&WhenSubject>, subject: &Expr) -> Document {
        // A declared subject is printed as a local's declaration, inside the parentheses
        // (`smart-casts` D9): `when (val name: Type = expression)`.
        let declared = match declaration {
            Some(declaration) => {
                let mut parts = vec![text(format!("val {}", declaration.name))];
                if let Some(ty) = &declaration.ty {
                    parts.push(text(": "));
                    parts.push(self.ty(ty));
                }
                parts.push(text(" = "));
                concat(parts)
            }
            None => Document::Empty,
        };
        let close = self.find_token(subject.span.end, &TokenKind::RParen);
        let close_offset = close.map_or(subject.span.end, |token| token.span.start);
        let breaks_after_operators = !self.is_parenthesized(subject)
            && matches!(
                &subject.kind,
                ExprKind::Binary { op, .. }
                    if !matches!(op, BinaryOp::Range | BinaryOp::HalfOpenRange)
            );
        let printed = self.expression(subject);
        let closes_a_line = self.breaks_before(close_offset);
        let comments = self.comments_dangling(close_offset, true);
        let inside = concat(vec![printed, comments]);
        let before_close = if closes_a_line && inside.forces_break() {
            hard_line()
        } else if breaks_after_operators {
            soft_line()
        } else {
            Document::Empty
        };
        loose_group(concat(vec![
            text("when ("),
            declared,
            inside,
            before_close,
            text(")"),
        ]))
    }

    /// `when (subject) { ... }` with one branch per line (D6).
    fn when(
        &mut self,
        declaration: Option<&WhenSubject>,
        subject: Option<&Expr>,
        branches: &[WhenBranch],
        close_offset: usize,
    ) -> Document {
        let mut parts = Vec::new();
        match subject {
            Some(subject) => {
                parts.push(self.when_subject(declaration, subject));
                parts.push(text(" "));
            }
            None => parts.push(text("when ")),
        }
        let list = self.vertical_list(
            branches,
            |branch| branch.span,
            |printer, branch| printer.when_branch(branch),
            close_offset,
            |_| BlankLine::AsWritten,
        );
        parts.push(self.braced(list));
        concat(parts)
    }

    fn when_branch(&mut self, branch: &WhenBranch) -> Document {
        let mut parts = Vec::new();
        for (index, pattern) in branch.patterns.iter().enumerate() {
            if index > 0 {
                parts.push(text(", "));
            }
            match pattern {
                WhenPattern::Pattern(pattern) => parts.push(self.pattern(pattern)),
                WhenPattern::Else => parts.push(text("else")),
            }
        }
        if let Some(guard) = &branch.guard {
            parts.push(text(" if "));
            parts.push(self.expression(guard));
        }
        parts.push(text(" ->"));
        let body = &branch.body;
        match &body.kind {
            ExprKind::Block(block) if !self.is_parenthesized(body) => {
                parts.push(text(" "));
                if self.is_braced(block) {
                    parts.push(self.expression(body));
                } else {
                    parts.push(self.unbraced_body(block));
                }
            }
            _ => parts.push(self.right_side(body)),
        }
        concat(parts)
    }

    /// A pattern, as written: constructor patterns in the spacing of calls, their sub-patterns
    /// breaking like arguments (the `formatting` spec, "Patterns and Destructuring Are Printed").
    pub(crate) fn pattern(&mut self, pattern: &Pattern) -> Document {
        match &pattern.kind {
            PatternKind::Wildcard => text("_"),
            PatternKind::Binding { is_var, name } => {
                text(format!("{} {}", if *is_var { "var" } else { "val" }, name))
            }
            PatternKind::Value(expression) => self.expression(expression),
            PatternKind::IsType { ty, negated } => concat(vec![
                text(if *negated { "!is " } else { "is " }),
                self.ty(ty),
            ]),
            PatternKind::In {
                collection,
                negated,
            } => concat(vec![
                text(if *negated { "!in " } else { "in " }),
                self.expression(collection),
            ]),
            PatternKind::InRange {
                start,
                end,
                end_inclusive,
            } => {
                let level = precedence(BinaryOp::Range);
                concat(vec![
                    text("in "),
                    self.operand(start, level, Side::Left, None),
                    text(if *end_inclusive { ".." } else { "..<" }),
                    self.operand(end, level, Side::Right, None),
                ])
            }
            PatternKind::Constructor { callee, arguments } => {
                let callee = self.expression(callee);
                let close_offset = pattern.span.end.saturating_sub(1);
                let list = self.comma_list(
                    arguments,
                    |argument| argument.span,
                    |printer, argument| {
                        let pattern = printer.pattern(&argument.pattern);
                        match &argument.name {
                            Some(name) => concat(vec![text(format!("{} = ", name)), pattern]),
                            None => pattern,
                        }
                    },
                    CommaList {
                        open: "(",
                        close: ")",
                        close_offset,
                        trailing_comma: true,
                    },
                );
                concat(vec![callee, list])
            }
        }
    }

    /// `{ a, b -> body }`: on one line when its body is a single statement or expression, it
    /// was written on one line and it fits; otherwise broken, with the parameters after the `{`
    /// (D9). A header is printed exactly when one was written, so `{ -> body }` keeps its empty
    /// header and `{ body }` never gains one (D2 of `implicit-it`).
    fn closure(
        &mut self,
        parameters: &[ClosureParameter],
        has_header: bool,
        body: &Block,
        span: Span,
    ) -> Document {
        let header = if !has_header {
            String::new()
        } else if parameters.is_empty() {
            " ->".to_string()
        } else {
            // A parameter's written type follows its name (D11 of `overloads`).
            let names: Vec<String> = parameters.iter().map(|p| p.to_string()).collect();
            format!(" {} ->", names.join(", "))
        };
        // The declarations of the destructuring parameters are the parser's, not the
        // source's (D7 of `data-enum-sealed`).
        let destructured = parameters
            .iter()
            .filter(|parameter| parameter.destructured.is_some())
            .count();
        let written;
        let body = if destructured > 0 {
            let mut copy = body.clone();
            copy.statements
                .drain(..destructured.min(copy.statements.len()));
            written = copy;
            &written
        } else {
            body
        };
        let single_item = body.statements.len() + usize::from(body.tail.is_some()) == 1;
        let written_on_one_line = self.same_line(span.start, span.end);
        let items = self.block_items(body, body.close_brace.start);
        // A closure's lines do not make the condition that holds it one over several lines.
        match items {
            None if header.is_empty() => text("{}"),
            None => text(format!("{{{} }}", header)),
            Some(items) if single_item && written_on_one_line => uncounted(group(concat(vec![
                text(format!("{{{}", header)),
                indent(concat(vec![line(), items])),
                line(),
                text("}"),
            ]))),
            Some(items) => uncounted(concat(vec![
                text(format!("{{{}", header)),
                indent(concat(vec![hard_line(), items])),
                hard_line(),
                text("}"),
            ])),
        }
    }
}
