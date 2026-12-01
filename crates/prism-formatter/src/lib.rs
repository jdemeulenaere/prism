//! `prism-formatter`: the canonical layout of Prism source, behind `prism fmt`.
//!
//! [`format_source`] parses a file, prints its syntax tree through the document algebra of
//! [`document`] at a width of 100 characters, and checks that the output parses to the same
//! tree, ignoring positions, with the same comments ("Formatting Preserves Meaning" in
//! `openspec/specs/formatting`). Formatting depends only on the file's own text, per the
//! single-file compilation unit invariant: no import is resolved.
//!
//! The layout is the Kotlin coding conventions as Android Studio applies them, and it keeps the
//! author's line breaks (`kotlin-format`): a list is one item per line exactly when it ends
//! with a trailing comma or does not fit; a line break written before a `.`, after an operator,
//! `=` or `->`, around an `else` or before a getter is kept, read from the newline flag the
//! lexer puts on the token after it; a run of operators is continued eight columns from the
//! line it starts on and the `)` of a condition over lines is on its own line, as Android
//! Studio's formatter prints them; and a line that fits is never broken, so code laid out as
//! Kotlin's tools lay it out formats to itself.

pub mod document;
pub mod files;
mod printer;
mod verify;

use prism_lexer::{Comment, Lexer, Token};
use prism_parser::{ParseError, Parser};
use std::fmt;

/// Why a source could not be formatted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatError {
    /// The source does not parse (`E2001` or `E2002`); nothing is formatted.
    Syntax(ParseError),
    /// The formatter's output would not keep the source's meaning or comments. This is a bug in
    /// the formatter, not in the source, so it carries no diagnostic code.
    Internal(String),
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FormatError::Syntax(err) => write!(f, "{}", err),
            FormatError::Internal(reason) => write!(f, "internal formatter error: {}", reason),
        }
    }
}

impl std::error::Error for FormatError {}

/// A lexed and parsed source, with its comments.
struct Parsed {
    tokens: Vec<Token>,
    comments: Vec<Comment>,
    file: prism_ast::SourceFile,
}

fn parse(source: &str) -> Result<Parsed, ParseError> {
    let (tokens, comments) = Lexer::new(source).tokenize_with_comments();
    let file = Parser::new(tokens.clone()).parse_source_file()?;
    Ok(Parsed {
        tokens,
        comments,
        file,
    })
}

/// Formats `source` with the canonical layout. Line endings are normalized to `\n`, a leading
/// byte order mark is dropped, and a non-empty result ends with exactly one newline.
pub fn format_source(source: &str) -> Result<String, FormatError> {
    let source = source
        .strip_prefix('\u{FEFF}')
        .unwrap_or(source)
        .replace("\r\n", "\n");
    let input = parse(&source).map_err(FormatError::Syntax)?;
    let output = printer::print(&source, &input.tokens, &input.comments, &input.file);
    let reparsed = parse(&output).map_err(|err| {
        FormatError::Internal(format!(
            "the formatted source does not parse ({}); the input was left unchanged",
            err
        ))
    })?;
    verify::same_meaning(&source, &input, &output, &reparsed).map_err(FormatError::Internal)?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn throw_formatting_is_idempotent() {
        let input = "fun f(x: String?, e: Throwable): String {\n\
            val a = x ?: throw IllegalArgumentException(\"missing\")\n\
            val b = if (a == \"\") throw e else a\n\
            val c = (throw e).toString()\n\
            val d = (throw e) + 1\n\
            throw e\n\
        }\n";
        let once = format_source(input).expect("formats throw forms");
        let twice = format_source(&once).expect("formatting throw is idempotent");
        assert_eq!(once, twice);
        assert!(once.contains("x ?: throw IllegalArgumentException(\"missing\")"));
        assert!(once.contains("if (a == \"\") throw e else a"));
        assert!(once.contains("(throw e).toString()"));
        assert!(once.contains("(throw e) + 1"));
    }

    #[test]
    fn inline_noinline_crossinline_canonical_order() {
        let input = "\
public operator inline fun Box.invoke(noinline a: () -> Unit, crossinline b: () -> Unit, c: () -> Unit) = c()

@Composable
public inline fun helper(block: () -> Unit) = block()

class Runner {
    public inline fun run(block: () -> Unit, noinline kept: () -> Unit) = block()
}
";
        let expected = "\
public inline operator fun Box.invoke(
    noinline a: () -> Unit,
    crossinline b: () -> Unit,
    c: () -> Unit,
) = c()

@Composable
public inline fun helper(block: () -> Unit) = block()

class Runner {
    public inline fun run(block: () -> Unit, noinline kept: () -> Unit) = block()
}
";
        let formatted = format_source(input).expect("formats cleanly");
        assert_eq!(formatted, expected);
        assert_eq!(
            format_source(&formatted).expect("idempotent"),
            expected,
            "formatting inline modifiers is idempotent"
        );
    }

    #[test]
    fn try_catch_finally_formatting_is_idempotent() {
        let input = "fun f(): Int {\n\
            val x = try {\n\
                parse()\n\
            }\n\
            catch (e: IllegalArgumentException) {\n\
                -1\n\
            } catch (e: Exception) {\n\
                // fallback\n\
                0\n\
            }\n\
            // always clean up\n\
            finally {\n\
                done()\n\
            }\n\
            try { work() } finally { close() }\n\
            return x\n\
        }\n";
        let once = format_source(input).expect("formats try/catch/finally");
        let twice = format_source(&once).expect("formatting try/catch/finally is idempotent");
        assert_eq!(once, twice);
        assert!(once.contains("val x = try {\n"));
        assert!(once.contains("} catch (e: IllegalArgumentException) {\n"));
        assert!(once.contains("} catch (e: Exception) {\n"));
        assert!(once.contains("// always clean up\n    finally {\n"));
        assert!(once.contains("try {\n        work()\n    } finally {\n        close()\n    }"));
    }

    #[test]
    fn delegated_locals_and_properties_format_idempotently() {
        let input = "\
fun screen() {
    var count  by  remember { mutableStateOf(0) }
    val label: String by
        lazy { \"hello\" }
    val withComment by /* note */ provider
}

class Model {
    val lazyVal by lazy { 1 }
    var state: Int  by  mutableStateOf(0)
        private set
    val broken by
        makeDelegate()
}
";
        let expected = "\
fun screen() {
    var count by remember { mutableStateOf(0) }
    val label: String by
        lazy { \"hello\" }
    val withComment by /* note */ provider
}

class Model {
    val lazyVal by lazy { 1 }
    var state: Int by mutableStateOf(0)
        private set
    val broken by
        makeDelegate()
}
";
        let once = format_source(input).expect("formats delegated locals and properties");
        assert_eq!(once, expected);
        let twice = format_source(&once).expect("delegation formatting is idempotent");
        assert_eq!(once, twice);
    }
}
