//! The document algebra the printer builds and the width-aware renderer that lays it out
//! (Wadler's "prettier printer", with Prettier's `fits` rule).
//!
//! A [`Document`] describes every layout the printer allows: a [`Document::Group`] is printed
//! flat (each [`Document::Line`] a space, each [`Document::SoftLine`] nothing) when it fits in
//! the rest of the line, and broken (each line a newline) otherwise. A group that contains a
//! hard line or a comment that ends its line is always broken, unless it is a loose group
//! ([`loose_group`]), which is laid out without breaking its own lines when its text up to
//! that first forced line break fits: this is how a line that fits is never broken around a
//! closure written over lines or a line break the author wrote (D4 of `kotlin-format`).
//!
//! Two layouts follow Android Studio's formatter where indentation alone cannot say them. The
//! continuation lines of a run of operators are indented from the line the run starts on,
//! however deep in the run they are written: an [`Document::Anchor`] marks that indentation
//! and each [`Document::Continuation`] inside is [`CONTINUATION_LEVELS`] deeper than it. And
//! the `)` of a condition goes on its own line exactly when the condition is printed over
//! several lines, closures not counted: [`Document::BreakAfterLines`] ends with a newline
//! when its contents held one outside their [`Document::Uncounted`] parts, whether a written
//! break or the width put it there.

/// Spaces per indentation level.
pub const INDENT_WIDTH: usize = 4;

/// The line width the renderer fills, in characters.
pub const LINE_WIDTH: usize = 100;

/// Indentation levels between the line a run of operators starts on and its continuation
/// lines: eight columns, as Android Studio indents them.
pub const CONTINUATION_LEVELS: usize = 2;

/// A layout description. Build it with the helper functions of this module, which keep the
/// broken flag of each group up to date.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Document {
    /// Nothing.
    #[default]
    Empty,
    /// Text without newlines.
    Text(String),
    /// A space when flat, a newline when broken.
    Line,
    /// Nothing when flat, a newline when broken.
    SoftLine,
    /// Always a newline.
    HardLine,
    /// The contents, one indentation level deeper after each newline.
    Indent(Box<Document>),
    /// The contents, one indentation level deeper after each newline when the enclosing group
    /// is broken, and not otherwise: what a loose group holds stays at its indentation.
    IndentIfBreak(Box<Document>),
    /// The contents, with the indentation at this point as the anchor of the continuations
    /// inside them.
    Anchor(Box<Document>),
    /// The contents, [`CONTINUATION_LEVELS`] deeper than the enclosing anchor after each
    /// newline, whatever the indentation around them. With `if_break`, only when the enclosing
    /// group is broken; otherwise the contents are at the anchor's indentation, as what
    /// follows on the line of a run's operand is laid out from the line the run starts on.
    Continuation {
        contents: Box<Document>,
        if_break: bool,
    },
    /// The contents, then a newline when they were printed over several lines, not counting
    /// the lines of their [`Document::Uncounted`] parts.
    BreakAfterLines(Box<Document>),
    /// The contents, whose lines do not count for an enclosing [`Document::BreakAfterLines`]
    /// (a closure).
    Uncounted(Box<Document>),
    /// Laid out flat when it fits, otherwise broken. `broken` is set when the contents force a
    /// break (a hard line, a comment ending its line, a broken group) or the printer asks for
    /// it ([`broken_group`]). `loose` is set instead when the contents force a break and the
    /// group still keeps its own lines unbroken when its text up to that break fits.
    Group {
        contents: Box<Document>,
        broken: bool,
        loose: bool,
    },
    /// `broken` in a broken group, `flat` in a flat one.
    IfBreak {
        broken: Box<Document>,
        flat: Box<Document>,
    },
    /// A sequence.
    Concat(Vec<Document>),
    /// The contents laid out flat whatever the width, for what is never broken across lines
    /// (the expression parts of a string template, D14 of `string-templates`).
    Flat(Box<Document>),
    /// Source text printed exactly as written: its later lines are not indented, and a newline
    /// in it breaks its enclosing groups (a string template kept as written).
    Verbatim(String),
    /// A comment, printed verbatim (a block comment may span lines). With `newline_before`, it
    /// starts a new line unless the current line is still empty; with `newline_after`, it ends
    /// its line: whatever is printed next starts on a new line.
    Comment {
        text: String,
        newline_before: bool,
        newline_after: bool,
    },
}

pub fn text(value: impl Into<String>) -> Document {
    Document::Text(value.into())
}

pub fn line() -> Document {
    Document::Line
}

pub fn soft_line() -> Document {
    Document::SoftLine
}

pub fn hard_line() -> Document {
    Document::HardLine
}

pub fn indent(contents: Document) -> Document {
    Document::Indent(Box::new(contents))
}

pub fn indent_if_break(contents: Document) -> Document {
    Document::IndentIfBreak(Box::new(contents))
}

pub fn anchor(contents: Document) -> Document {
    Document::Anchor(Box::new(contents))
}

pub fn continuation(contents: Document) -> Document {
    Document::Continuation {
        contents: Box::new(contents),
        if_break: false,
    }
}

pub fn continuation_if_break(contents: Document) -> Document {
    Document::Continuation {
        contents: Box::new(contents),
        if_break: true,
    }
}

pub fn break_after_lines(contents: Document) -> Document {
    Document::BreakAfterLines(Box::new(contents))
}

pub fn uncounted(contents: Document) -> Document {
    Document::Uncounted(Box::new(contents))
}

pub fn group(contents: Document) -> Document {
    let broken = contents.forces_break();
    Document::Group {
        contents: Box::new(contents),
        broken,
        loose: false,
    }
}

/// A group that its contents do not break: when they force a line break, it is laid out
/// without breaking its own lines if its text up to that break fits, and broken otherwise.
/// When that first break is a comment on a line of its own, the group is broken as an
/// ordinary group is, so that the comment is indented with what it precedes.
pub fn loose_group(contents: Document) -> Document {
    let forced = contents.forces_break();
    let broken =
        forced && contents.first_break(false, &mut false) == Some(FirstBreak::OwnLineComment);
    Document::Group {
        contents: Box::new(contents),
        broken,
        loose: forced && !broken,
    }
}

/// A group that is broken whatever its width (a list with a trailing comma).
pub fn broken_group(contents: Document) -> Document {
    Document::Group {
        contents: Box::new(contents),
        broken: true,
        loose: false,
    }
}

pub fn if_break(broken: Document, flat: Document) -> Document {
    Document::IfBreak {
        broken: Box::new(broken),
        flat: Box::new(flat),
    }
}

pub fn concat(parts: Vec<Document>) -> Document {
    Document::Concat(parts)
}

pub fn flat(contents: Document) -> Document {
    Document::Flat(Box::new(contents))
}

pub fn verbatim(value: impl Into<String>) -> Document {
    Document::Verbatim(value.into())
}

pub fn comment(text: impl Into<String>, newline_before: bool, newline_after: bool) -> Document {
    Document::Comment {
        text: text.into(),
        newline_before,
        newline_after,
    }
}

impl Document {
    /// Whether this document prints nothing at all.
    pub fn is_empty(&self) -> bool {
        match self {
            Document::Empty => true,
            Document::Text(value) => value.is_empty(),
            Document::Concat(parts) => parts.iter().all(Document::is_empty),
            _ => false,
        }
    }

    /// Whether laying this document out always breaks its enclosing groups. Nested groups
    /// answer from their cached flag, so building a tree bottom-up stays linear.
    pub(crate) fn forces_break(&self) -> bool {
        match self {
            Document::Empty | Document::Text(_) | Document::Line | Document::SoftLine => false,
            Document::HardLine => true,
            Document::Indent(contents)
            | Document::IndentIfBreak(contents)
            | Document::Anchor(contents)
            | Document::Continuation { contents, .. }
            | Document::BreakAfterLines(contents)
            | Document::Uncounted(contents)
            | Document::Flat(contents) => contents.forces_break(),
            Document::Verbatim(value) => value.contains('\n'),
            Document::Group { broken, loose, .. } => *broken || *loose,
            Document::IfBreak { broken, flat } => broken.forces_break() || flat.forces_break(),
            Document::Concat(parts) => parts.iter().any(Document::forces_break),
            Document::Comment {
                newline_before,
                newline_after,
                ..
            } => *newline_before || *newline_after,
        }
    }
}

impl Document {
    /// Whether the first line of this document, which forces a line break, ends with a
    /// comment: the first break is a comment's, or follows one. The walk stops at that break.
    pub(crate) fn first_line_ends_with_comment(&self) -> bool {
        matches!(
            self.first_break(false, &mut false),
            Some(FirstBreak::AfterComment | FirstBreak::OwnLineComment)
        )
    }

    /// Walks to the first forced line break, in a broken group or not, and says what forces
    /// it. `after_comment` is whether the last thing printed so far is a comment.
    fn first_break(&self, in_broken_group: bool, after_comment: &mut bool) -> Option<FirstBreak> {
        let line = |after_comment: bool| {
            if after_comment {
                FirstBreak::AfterComment
            } else {
                FirstBreak::Line
            }
        };
        match self {
            Document::Empty => None,
            Document::Text(value) => {
                if !value.trim().is_empty() {
                    *after_comment = false;
                }
                None
            }
            Document::Line | Document::SoftLine => in_broken_group.then(|| line(*after_comment)),
            Document::HardLine => Some(line(*after_comment)),
            Document::Indent(contents)
            | Document::IndentIfBreak(contents)
            | Document::Anchor(contents)
            | Document::Continuation { contents, .. }
            | Document::BreakAfterLines(contents)
            | Document::Uncounted(contents) => contents.first_break(in_broken_group, after_comment),
            Document::Flat(contents) => contents.first_break(false, after_comment),
            Document::Verbatim(value) => {
                *after_comment = false;
                value.contains('\n').then_some(FirstBreak::Line)
            }
            Document::Group {
                contents, broken, ..
            } => contents.first_break(*broken, after_comment),
            Document::IfBreak { broken, flat } => {
                let chosen = if in_broken_group { broken } else { flat };
                chosen.first_break(in_broken_group, after_comment)
            }
            Document::Concat(parts) => parts
                .iter()
                .find_map(|part| part.first_break(in_broken_group, after_comment)),
            Document::Comment {
                newline_before,
                newline_after,
                ..
            } => {
                *after_comment = true;
                if *newline_before {
                    Some(FirstBreak::OwnLineComment)
                } else {
                    newline_after.then_some(FirstBreak::AfterComment)
                }
            }
        }
    }
}

/// What forces the first line break of a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FirstBreak {
    /// A hard line, a line of a broken group, or text written over lines.
    Line,
    /// The same after a comment, or a comment that ends its line: the first line ends with a
    /// comment.
    AfterComment,
    /// A comment on a line of its own.
    OwnLineComment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Every line of the group is a space or nothing, and so are its nested groups' lines.
    Flat,
    /// Every line of the group is a newline.
    Break,
    /// A loose group whose first line fits: its own lines are spaces or nothing, and each
    /// nested group measures itself, since only the first line was measured.
    Loose,
}

/// One pending piece of work for the renderer: a document at an indentation, in the mode of
/// its enclosing group, or the end of a part whose lines are counted.
#[derive(Clone, Copy)]
struct Command<'a> {
    indent: usize,
    /// The indentation of the enclosing [`Document::Anchor`].
    anchor: usize,
    mode: Mode,
    work: Work<'a>,
}

impl<'a> Command<'a> {
    /// The command that prints `contents` where this one is.
    fn print(self, contents: &'a Document) -> Self {
        Command {
            work: Work::Print(contents),
            ..self
        }
    }
}

#[derive(Clone, Copy)]
enum Work<'a> {
    Print(&'a Document),
    /// The end of a [`Document::BreakAfterLines`]: a newline when its contents held one.
    EndCounted,
    /// The end of a [`Document::Uncounted`].
    EndUncounted,
}

/// A part of the output being printed whose lines are counted, or left out of the count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// The contents of a [`Document::BreakAfterLines`]: whether they hold a counted newline
    /// so far, and whether newlines are counted where the output is.
    Counted { broke: bool, counting: bool },
    /// The contents of a [`Document::Uncounted`].
    Uncounted,
}

impl Scope {
    fn broke(self) -> bool {
        matches!(self, Scope::Counted { broke: true, .. })
    }
}

/// Lays `document` out at [`LINE_WIDTH`]. Lines never end in whitespace.
pub fn render(document: &Document) -> String {
    let mut output = Output::default();
    let mut commands = vec![Command {
        indent: 0,
        anchor: 0,
        mode: Mode::Break,
        work: Work::Print(document),
    }];
    while let Some(command) = commands.pop() {
        let document = match command.work {
            Work::Print(document) => document,
            Work::EndCounted => {
                // The newline is printed outside the contents, so it counts as a line of the
                // part that holds them.
                if output.scopes.pop().is_some_and(Scope::broke) {
                    output.newline();
                }
                continue;
            }
            Work::EndUncounted => {
                output.scopes.pop();
                output.stop_counting();
                continue;
            }
        };
        match document {
            Document::Empty => {}
            Document::Text(value) | Document::Verbatim(value) => {
                output.write(value, command.indent);
                output.line_holds_code |= !value.trim().is_empty();
            }
            Document::Flat(contents) => commands.push(Command {
                mode: Mode::Flat,
                ..command.print(contents)
            }),
            Document::Line | Document::SoftLine | Document::HardLine => {
                let breaks = command.mode == Mode::Break
                    || matches!(document, Document::HardLine)
                    || output.pending_newline;
                if breaks {
                    output.newline();
                } else if matches!(document, Document::Line) {
                    output.write(" ", command.indent);
                }
            }
            Document::Indent(contents) => commands.push(Command {
                indent: command.indent + 1,
                ..command.print(contents)
            }),
            Document::IndentIfBreak(contents) => commands.push(Command {
                indent: command.indent + usize::from(command.mode == Mode::Break),
                ..command.print(contents)
            }),
            Document::Anchor(contents) => commands.push(Command {
                anchor: command.indent,
                ..command.print(contents)
            }),
            Document::Continuation { contents, if_break } => commands.push(Command {
                indent: if !*if_break || command.mode == Mode::Break {
                    command.anchor + CONTINUATION_LEVELS
                } else {
                    command.anchor
                },
                ..command.print(contents)
            }),
            Document::BreakAfterLines(contents) => {
                output.scopes.push(Scope::Counted {
                    broke: false,
                    counting: true,
                });
                commands.push(Command {
                    work: Work::EndCounted,
                    ..command
                });
                commands.push(command.print(contents));
            }
            Document::Uncounted(contents) => {
                output.scopes.push(Scope::Uncounted);
                commands.push(Command {
                    work: Work::EndUncounted,
                    ..command
                });
                commands.push(command.print(contents));
            }
            Document::Group {
                contents,
                broken,
                loose,
            } => {
                let flat = Command {
                    mode: Mode::Flat,
                    ..command.print(contents)
                };
                // At the start of a line (indentation is written lazily), or after a comment
                // that ends its line, the group starts at its indentation.
                let column = if output.pending_newline || output.line_is_blank() {
                    command.indent * INDENT_WIDTH
                } else {
                    output.column
                };
                // Inside a flat group, a group that is not forced to break is flat too. A
                // loose group is measured up to its first forced line break.
                let is_flat = !broken
                    && (command.mode == Mode::Flat && !loose
                        || fits(
                            flat,
                            &commands,
                            &output.scopes,
                            LINE_WIDTH.saturating_sub(column),
                        ));
                let mode = match (is_flat, loose) {
                    (true, false) => Mode::Flat,
                    (true, true) => Mode::Loose,
                    (false, _) => Mode::Break,
                };
                commands.push(Command { mode, ..flat });
            }
            Document::IfBreak { broken, flat } => {
                commands.push(command.print(if command.mode == Mode::Break {
                    broken
                } else {
                    flat
                }))
            }
            Document::Concat(parts) => {
                for part in parts.iter().rev() {
                    commands.push(command.print(part));
                }
            }
            Document::Comment {
                text,
                newline_before,
                newline_after,
            } => {
                // A comment after one that ended its line starts a line, as the next run
                // will read it.
                if (*newline_before || output.pending_newline) && !output.line_is_blank() {
                    output.newline();
                } else if text.starts_with("//")
                    && !output.pending_newline
                    && !output.line_is_blank()
                    && !output.text.ends_with(' ')
                {
                    // A line comment after code is separated from it by one space.
                    output.write(" ", command.indent);
                }
                let after_code = !output.pending_newline && output.line_holds_code;
                let line_indent = output.line_indent();
                output.write(text, command.indent);
                if *newline_after {
                    output.pending_newline = true;
                    // The newline belongs to the part the comment is printed in, wherever
                    // the text that follows it is.
                    output.count_line();
                    if after_code {
                        // What the comment pushes to the next line continues the code of the
                        // line the comment ends, so it is indented one level deeper than
                        // that line. After a line of comments only, it starts a line as it
                        // does after a comment on a line of its own.
                        output.continuation_indent = line_indent + 1;
                    }
                }
            }
        }
    }
    output.finish()
}

/// Whether `next`, laid out flat, and then the `rest` of the commands up to their first line
/// break, fit in `width` characters (Prettier's rule). `scopes` are the counted parts being
/// printed, innermost last: the end of one that holds a newline is a line break.
fn fits(next: Command, rest: &[Command], scopes: &[Scope], mut width: usize) -> bool {
    let mut stack = vec![next];
    let mut rest_index = rest.len();
    // The parts of `scopes` still open where the measure is: each end met in `rest` closes
    // the innermost. The parts `next` and `rest` open themselves hold no newline when the
    // measure reaches their end, so they are measured as their contents.
    let mut open = scopes.len();
    loop {
        let command = match stack.pop() {
            Some(command) => command,
            None if rest_index == 0 => return true,
            None => {
                rest_index -= 1;
                rest[rest_index]
            }
        };
        let document = match command.work {
            Work::Print(document) => document,
            Work::EndCounted | Work::EndUncounted => {
                open = open.saturating_sub(1);
                if matches!(command.work, Work::EndCounted)
                    && scopes.get(open).is_some_and(|scope| scope.broke())
                {
                    return true;
                }
                continue;
            }
        };
        match document {
            Document::Empty => {}
            Document::Text(value) => match width.checked_sub(value.chars().count()) {
                Some(left) => width = left,
                None => return false,
            },
            Document::Verbatim(value) => {
                let first_line = value.split('\n').next().unwrap_or_default();
                match width.checked_sub(first_line.chars().count()) {
                    Some(left) => width = left,
                    None => return false,
                }
                if value.contains('\n') {
                    return true;
                }
            }
            Document::Flat(contents) => stack.push(Command {
                mode: Mode::Flat,
                ..command.print(contents)
            }),
            Document::Line | Document::SoftLine | Document::HardLine => {
                if command.mode == Mode::Break || matches!(document, Document::HardLine) {
                    return true;
                }
                if matches!(document, Document::Line) {
                    match width.checked_sub(1) {
                        Some(left) => width = left,
                        None => return false,
                    }
                }
            }
            Document::Indent(contents)
            | Document::IndentIfBreak(contents)
            | Document::Anchor(contents)
            | Document::Continuation { contents, .. }
            | Document::BreakAfterLines(contents)
            | Document::Uncounted(contents) => stack.push(command.print(contents)),
            // A group inside a flat one is flat up to its first forced line break; inside a
            // broken or loose one it may break, so its first line ends the measure.
            Document::Group {
                contents, broken, ..
            } => stack.push(Command {
                mode: if !*broken && command.mode == Mode::Flat {
                    Mode::Flat
                } else {
                    Mode::Break
                },
                ..command.print(contents)
            }),
            Document::IfBreak { broken, flat } => {
                stack.push(command.print(if command.mode == Mode::Break {
                    broken
                } else {
                    flat
                }))
            }
            Document::Concat(parts) => {
                for part in parts.iter().rev() {
                    stack.push(command.print(part));
                }
            }
            Document::Comment {
                text,
                newline_before,
                newline_after,
            } => {
                if *newline_before {
                    return true;
                }
                let first_line = text.split('\n').next().unwrap_or_default();
                match width.checked_sub(first_line.chars().count()) {
                    Some(left) => width = left,
                    None => return false,
                }
                if *newline_after || text.contains('\n') {
                    return true;
                }
            }
        }
    }
}

/// The text being rendered, with the state the layout rules need.
#[derive(Default)]
struct Output {
    text: String,
    /// Characters on the current line.
    column: usize,
    /// Set by a comment that ends its line: the next text starts on a new line.
    pending_newline: bool,
    /// The least indentation of the line that a pending newline starts, when the comment that
    /// set it followed code.
    continuation_indent: usize,
    /// Whether the current line holds text other than comments.
    line_holds_code: bool,
    /// The counted parts being printed, innermost last.
    scopes: Vec<Scope>,
    /// The length of the text where an uncounted part ended, until something is printed
    /// after it.
    uncounted_end: Option<usize>,
}

impl Output {
    fn write(&mut self, value: &str, mut indent: usize) {
        // The space that separates a comment from what precedes it is not written at the
        // start of the line a comment pushed it to.
        if value.is_empty() || self.pending_newline && value.trim().is_empty() {
            return;
        }
        if self.pending_newline {
            indent = indent.max(self.continuation_indent);
            self.newline();
        }
        if self.uncounted_end.take() == Some(self.text.len()) && !value.starts_with(' ') {
            self.resume_counting();
        }
        if self.column == 0 && self.text.ends_with('\n') || self.text.is_empty() {
            // Indentation is written lazily, so a blank line holds no spaces.
            self.text.push_str(&" ".repeat(indent * INDENT_WIDTH));
            self.column = indent * INDENT_WIDTH;
        }
        self.text.push_str(value);
        match value.rfind('\n') {
            Some(index) => {
                self.column = value[index + 1..].chars().count();
                self.count_line();
            }
            None => self.column += value.chars().count(),
        }
    }

    fn newline(&mut self) {
        let trimmed = self.text.trim_end_matches(' ').len();
        self.text.truncate(trimmed);
        self.text.push('\n');
        self.column = 0;
        self.pending_newline = false;
        self.continuation_indent = 0;
        self.line_holds_code = false;
        self.count_line();
    }

    /// Records a newline in the counted parts around the output that are counting, out to
    /// the nearest uncounted one: a line of a condition is a line of the condition that holds
    /// it too, wherever the inner one ends.
    fn count_line(&mut self) {
        for scope in self.scopes.iter_mut().rev() {
            match scope {
                Scope::Counted { broke, counting } => *broke |= *counting,
                Scope::Uncounted => break,
            }
        }
    }

    /// An uncounted part ended. In the counted parts that hold it, the lines after it are
    /// not counted either, up to the next uncounted part, unless text follows it directly
    /// (`}.size`, `})`): Android Studio's formatter looks for line breaks from the token that
    /// starts where a closure ends, and finds none to look from when a space or a line break
    /// follows the closure, so `if (items.any { it > 0 } &&⏎` keeps its `)` where it is.
    fn stop_counting(&mut self) {
        self.set_counting(false);
        self.uncounted_end = Some(self.text.len());
    }

    fn resume_counting(&mut self) {
        self.set_counting(true);
    }

    /// Sets whether lines are counted in the counted parts around the output, out to the
    /// nearest uncounted one, whose own end decides for the parts around it.
    fn set_counting(&mut self, value: bool) {
        for scope in self.scopes.iter_mut().rev() {
            match scope {
                Scope::Counted { counting, .. } => *counting = value,
                Scope::Uncounted => break,
            }
        }
    }

    /// The indentation level of the current line.
    fn line_indent(&self) -> usize {
        let line_start = self.text.rfind('\n').map_or(0, |index| index + 1);
        let line = &self.text[line_start..];
        (line.len() - line.trim_start_matches(' ').len()) / INDENT_WIDTH
    }

    /// Whether nothing but indentation has been written on the current line.
    fn line_is_blank(&self) -> bool {
        self.text.is_empty() || self.text.ends_with('\n')
    }

    fn finish(mut self) -> String {
        let trimmed = self.text.trim_end_matches(' ').len();
        self.text.truncate(trimmed);
        self.text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(arguments: &[&str]) -> Document {
        let mut items = Vec::new();
        for (index, argument) in arguments.iter().enumerate() {
            if index > 0 {
                items.push(text(","));
                items.push(line());
            }
            items.push(text(*argument));
        }
        items.push(if_break(text(","), Document::Empty));
        group(concat(vec![
            text("f("),
            indent(concat(vec![soft_line(), concat(items)])),
            soft_line(),
            text(")"),
        ]))
    }

    #[test]
    fn a_group_that_fits_stays_flat() {
        assert_eq!(render(&call(&["a", "b"])), "f(a, b)");
    }

    #[test]
    fn a_group_that_does_not_fit_breaks_with_its_if_break() {
        let long = "x".repeat(60);
        assert_eq!(
            render(&call(&[&long, &long])),
            format!("f(\n    {},\n    {},\n)", long, long)
        );
    }

    #[test]
    fn the_rest_of_the_line_counts_towards_fitting() {
        let argument = "x".repeat(94);
        let flat = concat(vec![call(&[&argument]), text(" {")]);
        // `f(` + 94 + `)` is 97 characters, and ` {` makes 99: it fits.
        assert_eq!(render(&flat), format!("f({}) {{", argument));
        let too_long = concat(vec![call(&[&argument]), text(" {}}")]);
        assert!(render(&too_long).starts_with("f(\n"));
    }

    #[test]
    fn a_line_comment_ends_its_line_and_breaks_its_groups() {
        let document = group(concat(vec![
            text("a"),
            line(),
            comment("// note", false, true),
            text("b"),
        ]));
        assert_eq!(render(&document), "a\n// note\nb");
    }

    #[test]
    fn an_own_line_comment_starts_a_line_unless_the_line_is_empty() {
        let document = concat(vec![
            text("a"),
            comment("/* x */", true, false),
            text(" b"),
            hard_line(),
            comment("/* y */", true, false),
        ]);
        assert_eq!(render(&document), "a\n/* x */ b\n/* y */");
    }

    #[test]
    fn a_flat_document_stays_on_one_line_whatever_the_width() {
        let long = "x".repeat(60);
        let document = concat(vec![text("\"${"), flat(call(&[&long, &long])), text("}\"")]);
        assert_eq!(render(&document), format!("\"${{f({}, {})}}\"", long, long));
        // Its width still counts towards the fitting of an enclosing group.
        let enclosing = group(concat(vec![
            text("g("),
            indent(concat(vec![soft_line(), document])),
            soft_line(),
            text(")"),
        ]));
        assert!(render(&enclosing).starts_with("g(\n    \"${f("));
    }

    #[test]
    fn a_verbatim_text_keeps_its_lines_and_breaks_its_groups() {
        let source = "\"a ${when (n) {\n    1 -> \"one\"\n}} b\"";
        let document = indent(concat(vec![
            hard_line(),
            group(concat(vec![text("val s ="), line(), verbatim(source)])),
        ]));
        assert_eq!(render(&document), format!("\n    val s =\n    {}", source));
        assert!(verbatim(source).forces_break());
        assert!(!verbatim("\"one line\"").forces_break());
    }

    /// `{`, the statements on their own lines, `}`: a closure written over lines.
    fn block(statements: &[&str]) -> Document {
        let mut items = Vec::new();
        for statement in statements {
            items.push(hard_line());
            items.push(text(*statement));
        }
        concat(vec![
            text("{"),
            indent(concat(items)),
            hard_line(),
            text("}"),
        ])
    }

    #[test]
    fn a_loose_group_keeps_its_lines_when_its_first_line_fits() {
        // `a.b {` fits, so the line before `.c()` does not break although the block does.
        let chain = |receiver: &str| {
            loose_group(concat(vec![
                text(receiver),
                indent_if_break(concat(vec![
                    soft_line(),
                    text(".b "),
                    block(&["x"]),
                    soft_line(),
                    text(".c()"),
                ])),
            ]))
        };
        assert_eq!(render(&chain("a")), "a.b {\n    x\n}.c()");
        assert!(chain("a").forces_break());
        // A first line that does not fit breaks the group's own lines, indented.
        let long = "a".repeat(98);
        assert_eq!(
            render(&chain(&long)),
            format!("{}\n    .b {{\n        x\n    }}\n    .c()", long)
        );
    }

    #[test]
    fn a_loose_group_without_a_forced_break_is_an_ordinary_group() {
        assert_eq!(loose_group(text("a")), group(text("a")));
        let long = "x".repeat(60);
        let document = loose_group(concat(vec![text(long.clone()), line(), text(long.clone())]));
        assert_eq!(render(&document), format!("{}\n{}", long, long));
    }

    #[test]
    fn a_group_after_the_first_line_of_a_loose_group_breaks_on_its_own() {
        // The second argument list was not measured with the first line: it still breaks.
        let long = "x".repeat(60);
        let document = loose_group(concat(vec![
            text("f("),
            indent_if_break(concat(vec![
                soft_line(),
                block(&["y"]),
                text(","),
                line(),
                call(&[&long, &long]),
            ])),
            soft_line(),
            text(")"),
        ]));
        assert_eq!(
            render(&document),
            format!("f({{\n    y\n}}, f(\n    {},\n    {},\n))", long, long)
        );
    }

    #[test]
    fn a_broken_group_breaks_whatever_its_width() {
        let document = broken_group(concat(vec![
            text("f("),
            indent_if_break(concat(vec![
                soft_line(),
                text("a"),
                if_break(text(","), Document::Empty),
            ])),
            soft_line(),
            text(")"),
        ]));
        assert_eq!(render(&document), "f(\n    a,\n)");
    }

    #[test]
    fn a_continuation_is_two_levels_from_its_anchor_however_deep_it_is() {
        // `a +⏎ b * (⏎ c)`: the inner continuation does not add to the outer one.
        let inner = concat(vec![
            text("b *"),
            continuation(concat(vec![hard_line(), text("c")])),
        ]);
        let run = |inner: Document| {
            indent(concat(vec![
                hard_line(),
                text("val x = "),
                anchor(concat(vec![
                    text("a +"),
                    continuation(concat(vec![hard_line(), inner])),
                ])),
            ]))
        };
        assert_eq!(
            render(&run(inner)),
            "\n    val x = a +\n            b *\n            c"
        );
        // An indentation inside a continuation counts from it.
        let list = concat(vec![
            text("f("),
            indent(concat(vec![hard_line(), text("c")])),
            hard_line(),
            text(")"),
        ]);
        assert_eq!(
            render(&run(list)),
            "\n    val x = a +\n            f(\n                c\n            )"
        );
    }

    #[test]
    fn a_continuation_if_break_is_at_the_anchor_in_a_group_that_stays_on_its_line() {
        let row = |first: &str| {
            anchor(concat(vec![
                text("a +"),
                continuation(concat(vec![
                    hard_line(),
                    loose_group(concat(vec![
                        text(first),
                        continuation_if_break(concat(vec![line(), text("f "), block(&["x"])])),
                    ])),
                ])),
            ]))
        };
        // The row fits up to the block: what follows its first cell is laid out from the
        // anchor, as Android Studio lays out what does not start a line.
        assert_eq!(render(&row("b +")), "a +\n        b + f {\n    x\n}");
        // The row does not fit: its cells are continuation lines.
        let long = "b".repeat(96);
        assert_eq!(
            render(&row(&long)),
            format!(
                "a +\n        {}\n        f {{\n            x\n        }}",
                long
            )
        );
    }

    /// `if (` contents `)`, the `)` on its own line when the contents hold a counted line.
    fn condition(contents: Document) -> Document {
        concat(vec![
            text("if ("),
            break_after_lines(indent(contents)),
            text(") {"),
        ])
    }

    #[test]
    fn a_break_after_lines_follows_a_written_or_a_fitted_line_break() {
        assert_eq!(render(&condition(text("a && b"))), "if (a && b) {");
        let written = concat(vec![text("a &&"), hard_line(), text("b")]);
        assert_eq!(render(&condition(written)), "if (a &&\n    b\n) {");
        // A group that the width breaks counts too, and one that fits does not.
        let long = "a".repeat(60);
        let fitted = |operand: &str| group(concat(vec![text(operand), line(), text(operand)]));
        assert_eq!(
            render(&condition(fitted(&long))),
            format!("if ({}\n    {}\n) {{", long, long)
        );
        assert_eq!(render(&condition(fitted("a"))), "if (a a) {");
    }

    #[test]
    fn the_lines_of_an_uncounted_part_do_not_count() {
        let closure = || uncounted(block(&["x"]));
        assert_eq!(
            render(&condition(concat(vec![text("a.b "), closure()]))),
            "if (a.b {\n        x\n    }) {"
        );
        // Text directly after the part resumes the count; a space after it does not.
        let after = |next: &str| {
            condition(concat(vec![
                text("a.b "),
                closure(),
                text(next),
                hard_line(),
                text("c"),
            ]))
        };
        assert_eq!(
            render(&after(".d &&")),
            "if (a.b {\n        x\n    }.d &&\n    c\n) {"
        );
        assert_eq!(
            render(&after(" &&")),
            "if (a.b {\n        x\n    } &&\n    c) {"
        );
    }

    #[test]
    fn a_group_measures_the_rest_of_its_line_up_to_a_break_after_lines() {
        // The `)` goes on its own line, so only `b` must fit after the group's flat form.
        let long = "b".repeat(94);
        let document = condition(concat(vec![
            text("a &&"),
            hard_line(),
            group(concat(vec![text(long.clone()), soft_line(), text("()")])),
        ]));
        assert_eq!(render(&document), format!("if (a &&\n    {}()\n) {{", long));
    }

    #[test]
    fn blank_lines_and_line_ends_hold_no_spaces() {
        let document = indent(concat(vec![
            hard_line(),
            text("a "),
            hard_line(),
            hard_line(),
            text("b"),
        ]));
        assert_eq!(render(&document), "\n    a\n\n    b");
    }
}
