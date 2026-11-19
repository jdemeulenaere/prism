//! "Formatting Preserves Meaning" and "Formatting Is Idempotent" (`openspec/specs/formatting`)
//! over every `.prism` file in the repository: the `prism check` fixtures, the examples, the
//! library, the design studies and the formatter's golden files and Kotlin layouts.
//!
//! `format_source` itself checks that its output parses to the input's tree and keeps its
//! comments, so a file that formats without an internal error keeps its meaning. These tests add
//! that formatting the output again changes nothing, and check the meaning a second way, without
//! the parser: the output holds the input's tokens and comments, apart from the commas,
//! semicolons and parentheses the layout rules add or remove ([`check`]).
//!
//! Each test formats a variant of every file: with comments before every token or at the end of
//! every line, with long names, and with the layout `kotlin-format` reads changed: a line break
//! at every place where a written one is kept, around every list item, a trailing comma on
//! every list, comments at those places, and seeded mixes of them all.

use prism_formatter::{format_source, FormatError};
use prism_lexer::{Lexer, Token, TokenKind};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn prism_files(directory: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            prism_files(&path, out);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "prism")
        {
            out.push(path);
        }
    }
}

fn corpus() -> Vec<PathBuf> {
    let root = repository_root();
    let mut files = Vec::new();
    for directory in [
        "crates/prism-cli/tests/fixtures",
        "examples",
        "library",
        "docs/design/studies",
        "crates/prism-formatter/tests/golden",
        "crates/prism-formatter/tests/kotlin-layouts",
    ] {
        prism_files(&root.join(directory), &mut files);
    }
    files
}

/// What `source` says, whatever its layout: the characters of its tokens, and its comments.
///
/// The formatter adds a trailing comma to a list it breaks, removes the commas of a struct or
/// enum body it breaks, the semicolons, the parentheses around a type or doubled around an
/// expression, and the empty parentheses before a trailing lambda; it splits a joined operator
/// where the grammar reads its parts (`>=` after a type argument); and it sorts the imports.
/// So commas, semicolons and parentheses are left out, the tokens are compared as one run of
/// characters, and the imports as a sorted list. Line comments are compared without the
/// whitespace that ends them.
fn tokens_and_comments(source: &str) -> (String, Vec<String>) {
    let (tokens, comments) = Lexer::new(source).tokenize_with_comments();
    // Each import line's tokens; a group's are read to its closing brace, over lines.
    let mut lines: Vec<Vec<&str>> = Vec::new();
    let mut rest = String::new();
    let mut in_import = false;
    let mut in_group = false;
    for token in &tokens {
        if token.kind == TokenKind::Eof {
            break;
        }
        if token.is_preceded_by_newline && !in_group {
            in_import = false;
        }
        if token.kind == TokenKind::Import {
            // An import is its line: `import` is a keyword, and nothing else starts with it.
            in_import = true;
            lines.push(Vec::new());
        }
        let text = &source[token.span.start..token.span.end];
        if in_import {
            match token.kind {
                TokenKind::LBrace => in_group = true,
                TokenKind::RBrace => in_group = false,
                _ => {}
            }
            if token.kind != TokenKind::Comma {
                lines.last_mut().unwrap().push(text);
            }
            continue;
        }
        if matches!(
            token.kind,
            TokenKind::Comma | TokenKind::Semicolon | TokenKind::LParen | TokenKind::RParen
        ) {
            continue;
        }
        rest.push_str(text);
    }
    // The formatter sorts import lines and the names of a group, and prints a group of one as
    // a plain line (D6 of `grouped-imports`): the imports are compared as the sorted list of
    // the files they name, and which lines are groups apart.
    let mut imports: Vec<String> = Vec::new();
    let mut grouped: Vec<String> = Vec::new();
    for line in &lines {
        match line.iter().position(|text| *text == "{") {
            Some(open) => {
                let directory = line[..open].concat();
                let names = &line[open + 1..line.len() - 1];
                for name in names {
                    imports.push(format!("{}{}", directory, name));
                }
                if names.len() > 1 {
                    grouped.push(directory);
                }
            }
            None => imports.push(line.concat()),
        }
    }
    imports.sort();
    grouped.sort();
    imports.extend(
        grouped
            .into_iter()
            .map(|directory| format!("group {}", directory)),
    );
    let comments = comments
        .iter()
        .map(|comment| {
            source[comment.span.start..comment.span.end]
                .trim_end()
                .to_string()
        })
        .collect();
    (format!("{}\n{}", imports.join("\n"), rest), comments)
}

/// Formats `source`, expecting no internal error, the same output from formatting it again, and
/// the tokens and comments of `source` in it. `Ok(false)` when `source` does not parse.
fn check(source: &str) -> Result<bool, String> {
    let formatted = match format_source(source) {
        Ok(formatted) => formatted,
        Err(FormatError::Syntax(_)) if prism_parser::parse_source(source).is_err() => {
            return Ok(false)
        }
        Err(FormatError::Syntax(_)) => {
            return Err("reported as a syntax error but parses".to_string())
        }
        Err(FormatError::Internal(reason)) => return Err(reason),
    };
    match format_source(&formatted) {
        Ok(again) if again == formatted => {}
        Ok(again) => {
            return Err(format!(
                "not idempotent\n--- once:\n{}\n--- twice:\n{}",
                formatted, again
            ))
        }
        Err(err) => {
            return Err(format!(
                "formatting the output failed: {}\n--- output:\n{}",
                err, formatted
            ))
        }
    }
    let source = source
        .strip_prefix('\u{FEFF}')
        .unwrap_or(source)
        .replace("\r\n", "\n");
    let (tokens, comments) = tokens_and_comments(&source);
    let (formatted_tokens, formatted_comments) = tokens_and_comments(&formatted);
    if tokens != formatted_tokens {
        let common = tokens
            .chars()
            .zip(formatted_tokens.chars())
            .take_while(|(a, b)| a == b)
            .count();
        let around = |text: &str| -> String {
            text.chars()
                .skip(common.saturating_sub(40))
                .take(80)
                .collect()
        };
        return Err(format!(
            "the output does not hold the input's tokens\n--- input, around the difference:\n\
             {}\n--- output:\n{}",
            around(&tokens),
            around(&formatted_tokens)
        ));
    }
    if comments != formatted_comments {
        return Err("the output does not hold the input's comments in order".to_string());
    }
    Ok(true)
}

/// `source` with a comment inserted before every token: a block comment on the token's line,
/// and also a line comment on a line of its own before each token that starts a line. Neither
/// changes the parse.
fn with_comments_everywhere(source: &str) -> Option<String> {
    let tokens = Lexer::new(source).tokenize_all();
    if tokens.iter().any(|t| matches!(t.kind, TokenKind::Error(_))) {
        return None;
    }
    let mut out = String::new();
    let mut copied = 0;
    for (index, token) in tokens.iter().enumerate() {
        if token.kind == TokenKind::Eof {
            break;
        }
        out.push_str(&source[copied..token.span.start]);
        if !is_template_text_level(&token.kind) && !is_return_label(&tokens, index) {
            if token.is_preceded_by_newline {
                out.push_str(&format!("// line {}\n", index));
            }
            out.push_str(&format!(" /* block {} */ ", index));
        }
        out.push_str(&source[token.span.start..token.span.end]);
        copied = token.span.end;
    }
    out.push_str(&source[copied..]);
    Some(out)
}

/// Whether token `index` is the label of a `return@label`: the `@name` written against the
/// keyword, which anything inserted between them would turn into an annotation of what follows
/// (`syntax`, "Return with a label").
fn is_return_label(tokens: &[Token], index: usize) -> bool {
    index > 0
        && matches!(tokens[index].kind, TokenKind::Annotation { .. })
        && tokens[index - 1].kind == TokenKind::Return
        && tokens[index - 1].span.end == tokens[index].span.start
}

/// Whether a token sits at the text level of a string template, where anything inserted before
/// it would change the template's text (D14 of `string-templates`).
fn is_template_text_level(kind: &TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::TemplateText(_)
            | TokenKind::TemplateName(_)
            | TokenKind::TemplateExpressionStart
            | TokenKind::TemplateEnd
    )
}

/// `source` without comments and with its tokens joined by one space, or by one newline where
/// a newline preceded the token, which keeps the parse.
fn squeezed(source: &str) -> Option<String> {
    let tokens = Lexer::new(source).tokenize_all();
    let mut out = String::new();
    for (index, token) in tokens.iter().enumerate() {
        match token.kind {
            TokenKind::Eof => break,
            TokenKind::Error(_) => return None,
            _ => {}
        }
        if !out.is_empty()
            && !is_template_text_level(&token.kind)
            && !is_return_label(&tokens, index)
        {
            out.push(if token.is_preceded_by_newline {
                '\n'
            } else {
                ' '
            });
        }
        out.push_str(&source[token.span.start..token.span.end]);
    }
    Some(out)
}

/// `source` with a line comment at the end of every line that ends after a token, which keeps
/// the parse since the newline after it is kept.
fn with_trailing_comments(source: &str) -> Option<String> {
    let tokens = Lexer::new(source).tokenize_all();
    let mut out = String::new();
    let mut copied = 0;
    for (index, pair) in tokens.windows(2).enumerate() {
        if matches!(pair[0].kind, TokenKind::Error(_)) {
            return None;
        }
        if pair[1].is_preceded_by_newline || pair[1].kind == TokenKind::Eof {
            out.push_str(&source[copied..pair[0].span.end]);
            out.push_str(&format!(" // trailing {}", index));
            copied = pair[0].span.end;
        }
    }
    out.push_str(&source[copied..]);
    Some(out)
}

/// `source` with every identifier made 24 characters longer, which forces the width-aware
/// breaks everywhere.
fn with_long_names(source: &str) -> Option<String> {
    let tokens = Lexer::new(source).tokenize_all();
    let mut out = String::new();
    let mut copied = 0;
    for token in &tokens {
        match &token.kind {
            TokenKind::Error(_) => return None,
            TokenKind::Ident(_) => {
                out.push_str(&source[copied..token.span.end]);
                out.push_str("_abcdefghijklmnopqrstuvw");
                copied = token.span.end;
            }
            TokenKind::TemplateName(name) if name != "this" => {
                out.push_str(&source[copied..token.span.end]);
                out.push_str("_abcdefghijklmnopqrstuvw");
                copied = token.span.end;
            }
            _ => {}
        }
    }
    out.push_str(&source[copied..]);
    prism_parser::parse_source(&out).ok()?;
    Some(out)
}

// --- Variants that change the layout `kotlin-format` reads ---

/// Text inserted at an offset of a source.
type Insertion = (usize, &'static str);

fn apply(source: &str, insertions: &[Insertion]) -> String {
    let mut out = String::new();
    let mut copied = 0;
    for (offset, text) in insertions {
        out.push_str(&source[copied..*offset]);
        out.push_str(text);
        copied = *offset;
    }
    out.push_str(&source[copied..]);
    out
}

/// `source` with as many of `insertions` as it still parses with: all of them, or, by halves,
/// those that keep it parsing beside the ones already accepted. An insertion may end a
/// statement or split a name from its `(`; which ones do depends on the construct around them,
/// which only the parser knows.
fn with_insertions(source: &str, mut insertions: Vec<Insertion>) -> String {
    fn accept(source: &str, accepted: &mut Vec<Insertion>, candidates: &[Insertion]) {
        let mut with = accepted.clone();
        with.extend_from_slice(candidates);
        with.sort_by_key(|insertion| insertion.0);
        if prism_parser::parse_source(&apply(source, &with)).is_ok() {
            *accepted = with;
        } else if candidates.len() > 1 {
            let (left, right) = candidates.split_at(candidates.len() / 2);
            accept(source, accepted, left);
            accept(source, accepted, right);
        }
    }
    insertions.sort_by_key(|insertion| insertion.0);
    insertions.dedup_by_key(|insertion| insertion.0);
    let mut accepted = Vec::new();
    accept(source, &mut accepted, &insertions);
    apply(source, &accepted)
}

/// The offsets of a source where the layout `kotlin-format` reads can be changed.
#[derive(Default)]
struct Places {
    /// Before a token where a written line break is kept: a `.`, `?.`, `?:` or `else`, what
    /// follows a binary operator, `=`, an assignment operator or `->`, what follows a `)` (the
    /// unbraced body of a branch or loop), and a `get`.
    kept: Vec<usize>,
    /// Around the items of a list: after its opening delimiter and its commas, and before
    /// its closing delimiter.
    list: Vec<usize>,
    /// Before the closing delimiter of a list whose last item no comma follows.
    comma: Vec<usize>,
    /// Before any token outside a template and an import.
    any: Vec<usize>,
}

fn places(source: &str) -> Option<Places> {
    let tokens: Vec<Token> = Lexer::new(source).tokenize_all();
    let mut places = Places::default();
    let mut template_depth = 0usize;
    // The token before each delimiter that is open.
    let mut opens: Vec<&TokenKind> = Vec::new();
    let mut in_header = false;
    // Whether the token is inside an import group's braces, a list of names (D7 of
    // `grouped-imports`).
    let mut in_import_group = false;
    for (index, token) in tokens.iter().enumerate() {
        match &token.kind {
            TokenKind::Error(_) => return None,
            TokenKind::Eof => break,
            TokenKind::TemplateStart => template_depth += 1,
            TokenKind::TemplateEnd => template_depth -= 1,
            _ => {}
        }
        if (index == 0 || token.is_preceded_by_newline) && !in_import_group {
            in_header = matches!(token.kind, TokenKind::Import | TokenKind::Package);
        }
        let Some(previous) = index.checked_sub(1).map(|index| &tokens[index]) else {
            continue;
        };
        if in_import_group {
            let offset = token.span.start;
            places.any.push(offset);
            if matches!(previous.kind, TokenKind::LBrace | TokenKind::Comma)
                || token.kind == TokenKind::RBrace
            {
                places.list.push(offset);
            }
            if token.kind == TokenKind::RBrace {
                if previous.kind != TokenKind::Comma {
                    places.comma.push(previous.span.end);
                }
                in_import_group = false;
            }
            continue;
        }
        if in_header && token.kind == TokenKind::LBrace {
            in_import_group = true;
        }
        if matches!(token.kind, TokenKind::LParen | TokenKind::LBracket) {
            opens.push(&previous.kind);
        }
        let before_open = match token.kind {
            TokenKind::RParen | TokenKind::RBracket => opens.pop(),
            _ => None,
        };
        // Inside a template, a line break or a comment would change the text or keep the
        // template verbatim.
        if template_depth > 0 || is_template_text_level(&token.kind) || in_header {
            continue;
        }
        let offset = token.span.start;
        places.any.push(offset);
        if token.is_preceded_by_newline {
            continue;
        }
        let kept = matches!(
            token.kind,
            TokenKind::Dot | TokenKind::QuestionDot | TokenKind::QuestionColon | TokenKind::Else
        ) || matches!(
            previous.kind,
            TokenKind::Plus
                | TokenKind::Minus
                | TokenKind::Star
                | TokenKind::Slash
                | TokenKind::Percent
                | TokenKind::EqEq
                | TokenKind::BangEq
                | TokenKind::LtEq
                | TokenKind::GtEq
                | TokenKind::AmpAmp
                | TokenKind::PipePipe
                | TokenKind::QuestionColon
                | TokenKind::Eq
                | TokenKind::PlusEqual
                | TokenKind::MinusEqual
                | TokenKind::StarEqual
                | TokenKind::SlashEqual
                | TokenKind::PercentEqual
                | TokenKind::Arrow
        ) || previous.kind == TokenKind::RParen && token.kind != TokenKind::LBrace
            || matches!(&token.kind, TokenKind::Ident(name) if name == "get");
        if kept {
            places.kept.push(offset);
        }
        if matches!(
            previous.kind,
            TokenKind::LParen | TokenKind::LBracket | TokenKind::Comma
        ) {
            places.list.push(offset);
        } else if let Some(before_open) = before_open {
            places.list.push(offset);
            // After a name, a type argument, a call or `val`: a list, not a condition or a
            // parenthesized expression.
            if matches!(
                before_open,
                TokenKind::Ident(_)
                    | TokenKind::Gt
                    | TokenKind::RParen
                    | TokenKind::RBracket
                    | TokenKind::Val
                    | TokenKind::Var
            ) {
                places.comma.push(previous.span.end);
            }
        }
    }
    Some(places)
}

fn at(offsets: &[usize], text: &'static str) -> Vec<Insertion> {
    offsets.iter().map(|offset| (*offset, text)).collect()
}

/// `source` with a line break at every place where a written one is kept.
fn with_kept_line_breaks(source: &str) -> Option<String> {
    let places = places(source)?;
    Some(with_insertions(source, at(&places.kept, "\n")))
}

/// `source` with every list written one item per line, without a trailing comma, and with a
/// line break at every place where a written one is kept.
fn with_line_breaks_everywhere(source: &str) -> Option<String> {
    let places = places(source)?;
    let mut insertions = at(&places.kept, "\n");
    insertions.extend(at(&places.list, "\n"));
    Some(with_insertions(source, insertions))
}

/// `source` with a trailing comma on every list.
fn with_trailing_commas(source: &str) -> Option<String> {
    let places = places(source)?;
    Some(with_insertions(source, at(&places.comma, ",")))
}

/// `source` with a trailing comma on every list and a line break at every kept place.
fn with_trailing_commas_and_kept_line_breaks(source: &str) -> Option<String> {
    let places = places(source)?;
    let mut insertions = at(&places.comma, ",");
    insertions.extend(at(&places.kept, "\n"));
    Some(with_insertions(source, insertions))
}

/// `source` with `comment` at every place where a written line break is kept.
fn with_comments_at_kept_places(comment: &'static str) -> impl Fn(&str) -> Option<String> {
    move |source| {
        let places = places(source)?;
        Some(with_insertions(source, at(&places.kept, comment)))
    }
}

/// `source` with `comment` around every list item, on lists with a trailing comma or not.
fn with_comments_in_lists(
    comment: &'static str,
    trailing_commas: bool,
) -> impl Fn(&str) -> Option<String> {
    move |source| {
        let places = places(source)?;
        let mut insertions = at(&places.list, comment);
        if trailing_commas {
            insertions.extend(at(&places.comma, ","));
        }
        Some(with_insertions(source, insertions))
    }
}

/// `source` with a seeded mix: a line break at one kept place in three and around one list
/// item in four, a trailing comma on one list in four, and a comment of some kind before one
/// token in twelve.
fn with_a_mix(seed: u64) -> impl Fn(&str) -> Option<String> {
    const COMMENTS: [&str; 6] = [
        " // c\n",
        "\n// c\n",
        " /* c */ ",
        "\n/* c */\n",
        "\n/* c */ ",
        " /* c */\n",
    ];
    move |source| {
        let places = places(source)?;
        // Xorshift: the same mix on every run.
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..8 {
            next();
        }
        let mut insertions: Vec<Insertion> = Vec::new();
        for (offsets, text, one_in) in [
            (&places.kept, "\n", 3),
            (&places.list, "\n", 4),
            (&places.comma, ",", 4),
        ] {
            for offset in offsets {
                if next() % one_in == 0 {
                    insertions.push((*offset, text));
                }
            }
        }
        for offset in &places.any {
            if next() % 12 == 0 {
                insertions.push((*offset, COMMENTS[(next() % 6) as usize]));
            }
        }
        Some(with_insertions(source, insertions))
    }
}

#[test]
fn trailing_comments_on_every_line_keep_their_order_and_the_meaning() {
    check_variants(with_trailing_comments);
}

#[test]
fn long_names_break_without_changing_the_meaning() {
    check_variants(with_long_names);
}

#[test]
fn comments_anywhere_keep_their_order_and_the_meaning() {
    check_variants(with_comments_everywhere);
}

#[test]
fn squeezed_layouts_format_like_their_sources() {
    check_variants(squeezed);
}

#[test]
fn line_breaks_at_kept_places_keep_the_meaning() {
    check_variants(with_kept_line_breaks);
    check_variants(with_line_breaks_everywhere);
}

#[test]
fn trailing_commas_on_every_list_keep_the_meaning() {
    check_variants(with_trailing_commas);
    check_variants(with_trailing_commas_and_kept_line_breaks);
}

#[test]
fn long_names_with_line_breaks_and_trailing_commas_keep_the_meaning() {
    check_variants(|source| with_long_names(&with_line_breaks_everywhere(source)?));
    check_variants(|source| with_long_names(&with_trailing_commas(source)?));
}

#[test]
fn comments_at_kept_places_keep_their_order_and_the_meaning() {
    // At the end of the line before the place, on a line of their own, and before what
    // follows the place on its line.
    for comment in [" // k\n", "\n// k\n", " /* k */\n", "\n/* k */ "] {
        check_variants(with_comments_at_kept_places(comment));
    }
}

#[test]
fn comments_in_lists_keep_their_order_and_the_meaning() {
    for trailing_commas in [false, true] {
        check_variants(with_comments_in_lists(" // l\n", trailing_commas));
    }
    check_variants(with_comments_in_lists(" /* l */ ", false));
}

#[test]
fn mixes_of_line_breaks_commas_and_comments_keep_the_meaning() {
    for seed in 1..=6 {
        check_variants(with_a_mix(seed));
    }
}

/// Checks `variant` of every corpus file that parses ([`check`]), sharing the files out between
/// threads.
fn check_variants(variant: impl Fn(&str) -> Option<String> + Sync) {
    let files = corpus();
    let failures = Mutex::new(Vec::new());
    let checked = Mutex::new(0usize);
    let threads = std::thread::available_parallelism().map_or(4, |count| count.get());
    std::thread::scope(|scope| {
        for thread in 0..threads {
            let (files, failures, checked, variant) = (&files, &failures, &checked, &variant);
            scope.spawn(move || {
                for path in files.iter().skip(thread).step_by(threads) {
                    let source = fs::read_to_string(path).unwrap();
                    if prism_parser::parse_source(&source).is_err() {
                        continue;
                    }
                    let Some(input) = variant(&source) else {
                        continue;
                    };
                    match check(&input) {
                        Ok(true) => *checked.lock().unwrap() += 1,
                        Ok(false) => {}
                        Err(reason) => failures.lock().unwrap().push(format!(
                            "{}: {}\n--- input:\n{}",
                            path.display(),
                            reason,
                            input
                        )),
                    }
                }
            });
        }
    });
    let checked = checked.into_inner().unwrap();
    let mut failures = failures.into_inner().unwrap();
    failures.sort();
    assert!(checked > 500, "too few files checked");
    assert!(
        failures.is_empty(),
        "{} of {} files failed, the first:\n\n{}",
        failures.len(),
        checked,
        failures[0]
    );
}

#[test]
fn every_fixture_and_example_keeps_its_meaning_and_formats_idempotently() {
    let files = corpus();
    assert!(files.len() > 1000, "the corpus is missing files");
    let mut failures = Vec::new();
    let mut formatted_count = 0;
    for path in &files {
        let source = fs::read_to_string(path).unwrap();
        match check(&source) {
            Ok(true) => formatted_count += 1,
            Ok(false) => {}
            Err(reason) => failures.push(format!("{}: {}", path.display(), reason)),
        }
    }
    assert!(formatted_count > 500, "too few files formatted");
    assert!(
        failures.is_empty(),
        "{} of {} files failed:\n\n{}",
        failures.len(),
        files.len(),
        failures.join("\n\n")
    );
}
