//! Scenario coverage for `openspec/specs/syntax` (lexical requirements): token-level assertions.
//! The accept/reject forms of the same scenarios are fixtures in `prism-cli/tests/fixtures/syntax`.

use prism_lexer::{Lexer, Token, TokenKind};

fn tokens(src: &str) -> Vec<Token> {
    Lexer::new(src).tokenize_all()
}

fn kinds(src: &str) -> Vec<TokenKind> {
    tokens(src).into_iter().map(|t| t.kind).collect()
}

fn is_error(kind: &TokenKind) -> bool {
    matches!(kind, TokenKind::Error(_))
}

#[test]
fn escape_and_braced_unicode_sequence_decode_inside_one_string() {
    assert_eq!(
        kinds(r#""Hello\n\u{1F680}""#),
        vec![TokenKind::String("Hello\n🚀".to_string()), TokenKind::Eof]
    );
}

#[test]
fn every_simple_escape_decodes() {
    assert_eq!(
        kinds(r#""a\tb\rc\\d\"e\'f\0g""#),
        vec![
            TokenKind::String("a\tb\rc\\d\"e'f\0g".to_string()),
            TokenKind::Eof
        ]
    );
}

#[test]
fn braced_and_fixed_width_unicode_escapes_agree() {
    assert_eq!(kinds(r#""\u{41}""#)[0], kinds(r#""A""#)[0]);
    assert_eq!(kinds(r#""\u{41}""#)[0], TokenKind::String("A".to_string()));
}

#[test]
fn malformed_unicode_escapes_are_error_tokens() {
    for src in [
        r#""\u12""#,
        r#""\u{1F680""#,
        r#""\u{}""#,
        r#""\u{D800}""#,
        r#""\u{110000}""#,
        r#""\uZZZZ""#,
    ] {
        assert!(
            kinds(src).iter().any(is_error),
            "{} must produce an error token, got {:?}",
            src,
            kinds(src)
        );
    }
}

#[test]
fn raw_newline_error_covers_only_the_first_line() {
    let src = "val s = \"hello\nval next = 42";
    let toks = tokens(src);
    let error = toks
        .iter()
        .find(|t| is_error(&t.kind))
        .expect("error token");
    assert_eq!(error.span.line, 1);
    assert!(
        error.span.end <= src.find('\n').unwrap() + 1,
        "the error must not consume the second line: {:?}",
        error.span
    );
    // The next line still lexes normally.
    assert!(toks
        .iter()
        .any(|t| t.kind == TokenKind::Ident("next".to_string())));
}

#[test]
fn unterminated_string_at_end_of_file_is_an_error_token_without_panic() {
    for src in ["\"never closed", "\"", "val s = \"ab\\"] {
        let toks = tokens(src);
        assert!(
            toks.iter().any(|t| is_error(&t.kind)),
            "{:?} must produce an error token",
            src
        );
        assert_eq!(toks.last().unwrap().kind, TokenKind::Eof);
    }
}

#[test]
fn unknown_escapes_and_empty_char_literal_are_error_tokens() {
    for src in [r#""\q""#, r#"'\é'"#, r#"'\q'"#, "''"] {
        assert!(
            kinds(src).iter().any(is_error),
            "{} must produce an error token",
            src
        );
    }
}

#[test]
fn numeric_literal_values() {
    assert_eq!(
        kinds("0xFF_FF 0b1010_0001 1_000 3.14e-2 1e10 4..10"),
        vec![
            TokenKind::Int(65535),
            TokenKind::Int(161),
            TokenKind::Int(1000),
            TokenKind::Double(0.0314),
            TokenKind::Double(1e10),
            TokenKind::Int(4),
            TokenKind::DotDot,
            TokenKind::Int(10),
            TokenKind::Eof,
        ]
    );
}

#[test]
fn out_of_range_numeric_literals_are_error_tokens() {
    for src in ["1e999", "18446744073709551616", "0xFFFFFFFFFFFFFFFFF"] {
        assert!(
            kinds(src).iter().any(is_error),
            "{} must produce an error token",
            src
        );
    }
    assert_eq!(
        kinds("9223372036854775807")[0],
        TokenKind::Int(i64::MAX as u64)
    );
}

// --- Half-Open Range Operator (`statements-and-loops`)

#[test]
fn half_open_range_tokens() {
    assert_eq!(
        kinds("4..<10 4..10 4.10 a..<b"),
        vec![
            TokenKind::Int(4),
            TokenKind::DotDotLess,
            TokenKind::Int(10),
            TokenKind::Int(4),
            TokenKind::DotDot,
            TokenKind::Int(10),
            TokenKind::Double(4.10),
            TokenKind::Ident("a".to_string()),
            TokenKind::DotDotLess,
            TokenKind::Ident("b".to_string()),
            TokenKind::Eof,
        ]
    );
}

// --- Reserved Loop Keywords (`statements-and-loops`)

#[test]
fn loop_keywords_are_reserved() {
    assert_eq!(
        kinds("while do for break continue"),
        vec![
            TokenKind::While,
            TokenKind::Do,
            TokenKind::For,
            TokenKind::Break,
            TokenKind::Continue,
            TokenKind::Eof,
        ]
    );
}

// --- Compound Assignment (`compound-assignment`)

fn ident(name: &str) -> TokenKind {
    TokenKind::Ident(name.to_string())
}

#[test]
fn compound_operators_are_single_tokens() {
    let joined = [
        ("a+=b", TokenKind::PlusEqual),
        ("a-=b", TokenKind::MinusEqual),
        ("a*=b", TokenKind::StarEqual),
        ("a/=b", TokenKind::SlashEqual),
        ("a%=b", TokenKind::PercentEqual),
    ];
    for (source, operator) in joined {
        assert_eq!(
            kinds(source),
            vec![ident("a"), operator, ident("b"), TokenKind::Eof],
            "{}",
            source
        );
    }
    assert_eq!(
        kinds("a = -b"),
        vec![
            ident("a"),
            TokenKind::Eq,
            TokenKind::Minus,
            ident("b"),
            TokenKind::Eof
        ]
    );
    assert_eq!(
        kinds("a->b"),
        vec![ident("a"), TokenKind::Arrow, ident("b"), TokenKind::Eof]
    );
    assert_eq!(
        kinds("a == b"),
        vec![ident("a"), TokenKind::EqEq, ident("b"), TokenKind::Eof]
    );
    assert_eq!(
        kinds("a /* c */ = b"),
        vec![ident("a"), TokenKind::Eq, ident("b"), TokenKind::Eof]
    );
}

// --- No Increment or Decrement Operators (`compound-assignment`)

#[test]
fn increment_and_decrement_are_single_tokens() {
    assert_eq!(
        kinds("x++ --y"),
        vec![
            ident("x"),
            TokenKind::PlusPlus,
            TokenKind::MinusMinus,
            ident("y"),
            TokenKind::Eof
        ]
    );
    assert_eq!(
        kinds("a - -b"),
        vec![
            ident("a"),
            TokenKind::Minus,
            TokenKind::Minus,
            ident("b"),
            TokenKind::Eof
        ]
    );
}

// --- Comments Are Available to Tools (`prism-fmt`)

#[test]
fn comment_collecting_lexer_yields_the_same_tokens() {
    use prism_lexer::CommentKind;
    let source = "a /* b /* c */ d */ + // e\nf";
    let (with_comments, comments) = Lexer::new(source).tokenize_with_comments();
    assert_eq!(with_comments, tokens(source));
    assert_eq!(
        with_comments.iter().map(|t| &t.kind).collect::<Vec<_>>(),
        vec![&ident("a"), &TokenKind::Plus, &ident("f"), &TokenKind::Eof]
    );
    assert!(with_comments[2].is_preceded_by_newline);
    let found: Vec<(CommentKind, &str, u32, u32)> = comments
        .iter()
        .map(|c| {
            let text = &source[c.span.start..c.span.end];
            (c.kind, text, c.span.line, c.span.column)
        })
        .collect();
    assert_eq!(
        found,
        vec![
            (CommentKind::Block, "/* b /* c */ d */", 1, 3),
            (CommentKind::Line, "// e", 1, 23),
        ]
    );
}

#[test]
fn comment_markers_inside_literals_are_not_comments() {
    let source = r#"val s = "// not a comment /* either */""#;
    let (with_comments, comments) = Lexer::new(source).tokenize_with_comments();
    assert!(comments.is_empty());
    assert_eq!(with_comments, tokens(source));
    assert_eq!(
        with_comments[3].kind,
        TokenKind::String("// not a comment /* either */".to_string())
    );
}

#[test]
fn leading_byte_order_mark_ignored() {
    let plain = tokens("package app\nfun main() {}");
    let marked = tokens("\u{FEFF}package app\nfun main() {}");
    assert_eq!(marked[0].kind, TokenKind::Package);
    assert_eq!(
        (marked[0].span.line, marked[0].span.column),
        (1, 1),
        "the mark takes no column"
    );
    assert_eq!(marked.len(), plain.len());
    for (marked, plain) in marked.iter().zip(&plain) {
        assert_eq!(marked.kind, plain.kind);
        assert_eq!(
            (marked.span.line, marked.span.column),
            (plain.span.line, plain.span.column)
        );
        // Spans index the source as given, so the mark's three bytes shift the offsets.
        assert_eq!(marked.span.start, plain.span.start + 3);
        assert_eq!(marked.span.end, plain.span.end + 3);
    }

    // The comment-collecting mode skips the mark too.
    let (collected, comments) = Lexer::new("\u{FEFF}// note\nval x = 1").tokenize_with_comments();
    assert!(collected.iter().all(|token| !is_error(&token.kind)));
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].span.column, 1);

    // A file of only a mark is empty.
    assert_eq!(kinds("\u{FEFF}"), vec![TokenKind::Eof]);
}

#[test]
fn byte_order_mark_elsewhere_rejected() {
    for source in [
        "val x = 1\n\u{FEFF}val y = 2",
        "\u{FEFF}\u{FEFF}val x = 1",
        " \u{FEFF}val x = 1",
        "val x = \u{FEFF}1",
    ] {
        assert_eq!(
            kinds(source).iter().filter(|kind| is_error(kind)).count(),
            1,
            "{:?}",
            source
        );
    }
}

// --- String Templates (`string-templates`)

fn text(run: &str) -> TokenKind {
    TokenKind::TemplateText(run.to_string())
}

fn name(part: &str) -> TokenKind {
    TokenKind::TemplateName(part.to_string())
}

#[test]
fn dollar_sign_escape() {
    assert_eq!(
        kinds(r#""\$count costs \$5" '\$'"#),
        vec![
            TokenKind::String("$count costs $5".to_string()),
            TokenKind::Char('$' as u16),
            TokenKind::Eof
        ]
    );
}

#[test]
fn template_tokens() {
    let source = r#""a $b ${c + d}!""#;
    let found: Vec<(TokenKind, &str)> = tokens(source)
        .into_iter()
        .map(|t| {
            let slice = &source[t.span.start..t.span.end];
            (t.kind, slice)
        })
        .collect();
    assert_eq!(
        found,
        vec![
            (TokenKind::TemplateStart, "\""),
            (text("a "), "a "),
            (name("b"), "$b"),
            (text(" "), " "),
            (TokenKind::TemplateExpressionStart, "${"),
            (ident("c"), "c"),
            (TokenKind::Plus, "+"),
            (ident("d"), "d"),
            (TokenKind::TemplateExpressionEnd, "}"),
            (text("!"), "!"),
            (TokenKind::TemplateEnd, "\""),
            (TokenKind::Eof, ""),
        ]
    );
    // Columns count characters inside templates too.
    let toks = tokens(r#"val s = "é $x""#);
    let part = toks.iter().find(|t| t.kind == name("x")).unwrap();
    assert_eq!((part.span.line, part.span.column), (1, 12));
}

#[test]
fn adjacent_parts_and_this() {
    assert_eq!(
        kinds(r#""$a$b" "[$this]""#),
        vec![
            TokenKind::TemplateStart,
            name("a"),
            name("b"),
            TokenKind::TemplateEnd,
            TokenKind::TemplateStart,
            text("["),
            name("this"),
            text("]"),
            TokenKind::TemplateEnd,
            TokenKind::Eof
        ]
    );
}

#[test]
fn a_dollar_sign_that_starts_no_part() {
    assert_eq!(
        kinds(r#""$5, $ x, a$, $$y, $é""#),
        vec![
            TokenKind::TemplateStart,
            text("$5, $ x, a$, $"),
            name("y"),
            text(", $é"),
            TokenKind::TemplateEnd,
            TokenKind::Eof
        ]
    );
    assert_eq!(
        kinds(r#""cost: $5" "$" "a$""#),
        vec![
            TokenKind::String("cost: $5".to_string()),
            TokenKind::String("$".to_string()),
            TokenKind::String("a$".to_string()),
            TokenKind::Eof
        ]
    );
    // A name is the longest run of identifier characters, ASCII only.
    assert_eq!(
        kinds(r#""$a.b $name's $x_1é""#),
        vec![
            TokenKind::TemplateStart,
            name("a"),
            text(".b "),
            name("name"),
            text("'s "),
            name("x_1"),
            text("é"),
            TokenKind::TemplateEnd,
            TokenKind::Eof
        ]
    );
}

#[test]
fn braces_and_strings_inside_an_expression_part() {
    assert_eq!(
        kinds(r#""${when (n) { 1 -> "}" else -> "$n {" }} done""#),
        vec![
            TokenKind::TemplateStart,
            TokenKind::TemplateExpressionStart,
            TokenKind::When,
            TokenKind::LParen,
            ident("n"),
            TokenKind::RParen,
            TokenKind::LBrace,
            TokenKind::Int(1),
            TokenKind::Arrow,
            TokenKind::String("}".to_string()),
            TokenKind::Else,
            TokenKind::Arrow,
            TokenKind::TemplateStart,
            name("n"),
            text(" {"),
            TokenKind::TemplateEnd,
            TokenKind::RBrace,
            TokenKind::TemplateExpressionEnd,
            text(" done"),
            TokenKind::TemplateEnd,
            TokenKind::Eof
        ]
    );
    // Braces in char literals and comments are not counted either.
    assert_eq!(
        kinds("\"${f('}') /* } */}\""),
        vec![
            TokenKind::TemplateStart,
            TokenKind::TemplateExpressionStart,
            ident("f"),
            TokenKind::LParen,
            TokenKind::Char('}' as u16),
            TokenKind::RParen,
            TokenKind::TemplateExpressionEnd,
            TokenKind::TemplateEnd,
            TokenKind::Eof
        ]
    );
}

#[test]
fn a_keyword_after_a_dollar_sign_rejected() {
    for (source, keyword) in [(r#"val s = "$if""#, "if"), (r#"val t = "$null""#, "null")] {
        let found = kinds(source);
        let errors: Vec<&String> = found
            .iter()
            .filter_map(|kind| match kind {
                TokenKind::Error(message) => Some(message),
                _ => None,
            })
            .collect();
        assert_eq!(errors.len(), 1, "{:?}", found);
        assert!(
            errors[0].contains(&format!("'{keyword}' is a keyword")),
            "{}",
            errors[0]
        );
        // The template goes on after the error, so its closing quote still closes it.
        assert_eq!(found[found.len() - 2], TokenKind::TemplateEnd);
    }
}

#[test]
fn unterminated_templates_rejected() {
    for source in [
        "val s = \"a $b\nval next = 1",
        "val s = \"${a\n",
        "val s = \"${a + \"$x",
        "val s = \"${a + \"$x\n}\"",
        "val s = \"$",
        "val s = \"${",
        "val s = \"$x",
        "val s = \"${a /* open",
        "val s = \"${a}\\",
    ] {
        let found = kinds(source);
        assert!(found.iter().any(is_error), "{:?}: {:?}", source, found);
        assert_eq!(found.last(), Some(&TokenKind::Eof), "{:?}", source);
        assert_eq!(
            found.iter().filter(|kind| **kind == TokenKind::Eof).count(),
            1
        );
    }
    // A raw newline ends the template without consuming the next line.
    let source = "val s = \"a $b\nval next = 1";
    let toks = tokens(source);
    let error = toks.iter().find(|t| is_error(&t.kind)).unwrap();
    assert_eq!((error.span.start, error.span.end), (8, 13));
    assert!(toks.iter().any(|t| t.kind == ident("next")));
}

#[test]
fn comment_collecting_lexer_inside_templates() {
    use prism_lexer::CommentKind;
    let source = r#""x ${a /* why */ + b} // not a comment""#;
    let (with_comments, comments) = Lexer::new(source).tokenize_with_comments();
    assert_eq!(with_comments, tokens(source));
    assert_eq!(
        with_comments.iter().map(|t| &t.kind).collect::<Vec<_>>(),
        vec![
            &TokenKind::TemplateStart,
            &text("x "),
            &TokenKind::TemplateExpressionStart,
            &ident("a"),
            &TokenKind::Plus,
            &ident("b"),
            &TokenKind::TemplateExpressionEnd,
            &text(" // not a comment"),
            &TokenKind::TemplateEnd,
            &TokenKind::Eof
        ]
    );
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].kind, CommentKind::Block);
    assert_eq!(
        &source[comments[0].span.start..comments[0].span.end],
        "/* why */"
    );
}

/// Scenario "Not-in tokens" (`syntax`, "Membership Operators", `operator-conventions`).
#[test]
fn not_in_tokens() {
    let ident = |name: &str| TokenKind::Ident(name.to_string());
    let not_in = vec![ident("x"), TokenKind::NotIn, ident("xs"), TokenKind::Eof];
    assert_eq!(kinds("x !in xs"), not_in);
    assert_eq!(kinds("x!in xs"), not_in);
    assert_eq!(
        kinds("!inside"),
        vec![TokenKind::Bang, ident("inside"), TokenKind::Eof]
    );
    assert_eq!(
        kinds("!in_"),
        vec![TokenKind::Bang, ident("in_"), TokenKind::Eof]
    );
    assert_eq!(
        kinds("!in("),
        vec![TokenKind::NotIn, TokenKind::LParen, TokenKind::Eof]
    );
}

/// Scenario "The negated test is one token" (`syntax`, "Type Tests and Casts Are Infix
/// Operators", `uniform-words`).
#[test]
fn the_negated_test_is_one_token() {
    let ident = |name: &str| TokenKind::Ident(name.to_string());
    let not_is = vec![
        ident("x"),
        TokenKind::NotIs,
        ident("Double"),
        TokenKind::Eof,
    ];
    assert_eq!(kinds("x !is Double"), not_is);
    assert_eq!(kinds("x!is Double"), not_is);
    // `is` starts a longer name: the `!` is the prefix operator.
    assert_eq!(
        kinds("!isReady(x)"),
        vec![
            TokenKind::Bang,
            ident("isReady"),
            TokenKind::LParen,
            ident("x"),
            TokenKind::RParen,
            TokenKind::Eof
        ]
    );
    assert_eq!(kinds("!xs.isEmpty()")[..2], [TokenKind::Bang, ident("xs")]);
    assert_eq!(
        kinds("!is_"),
        vec![TokenKind::Bang, ident("is_"), TokenKind::Eof]
    );
    assert_eq!(
        kinds("!is("),
        vec![TokenKind::NotIs, TokenKind::LParen, TokenKind::Eof]
    );
    // The whole line of the scenario: one `!is`, two prefix `!`.
    let line = kinds("x !is Double && !xs.isEmpty() && !isReady(x)");
    assert_eq!(
        line.iter()
            .filter(|kind| **kind == TokenKind::NotIs)
            .count(),
        1
    );
    assert_eq!(
        line.iter().filter(|kind| **kind == TokenKind::Bang).count(),
        2
    );
    // `is` and `as` themselves are identifiers: the parser reads them as operators where an
    // operand precedes them.
    assert_eq!(
        kinds("x is Double as? Char"),
        vec![
            ident("x"),
            ident("is"),
            ident("Double"),
            ident("as"),
            TokenKind::Question,
            ident("Char"),
            TokenKind::Eof
        ]
    );
    assert_eq!(TokenKind::NotIs.to_string(), "!is");
}

// --- kotlin-spellings: annotations are one token (D4) ---

/// The annotation token `@target:name(arguments)`.
fn annotation(target: Option<&str>, name: &str, arguments: Option<&str>) -> TokenKind {
    TokenKind::Annotation {
        target: target.map(str::to_string),
        name: name.to_string(),
        arguments: arguments.map(str::to_string),
    }
}

/// Scenario "Annotations with arguments": the text between the parentheses, as written.
#[test]
fn an_annotation_keeps_its_arguments_as_written() {
    assert_eq!(
        kinds("@OptIn(ExperimentalMaterial3Api::class) fun"),
        vec![
            annotation(None, "OptIn", Some("ExperimentalMaterial3Api::class")),
            TokenKind::Fun,
            TokenKind::Eof
        ]
    );
    assert_eq!(
        kinds(r#"@Suppress( "UNUSED_PARAMETER",  "unused" )"#)[0],
        annotation(None, "Suppress", Some(r#" "UNUSED_PARAMETER",  "unused" "#))
    );
    assert_eq!(
        kinds("@Preview()")[0],
        annotation(None, "Preview", Some(""))
    );
    assert_eq!(kinds("@Stable")[0], annotation(None, "Stable", None));
}

/// The end of the argument list is found by lexing: a `)` in a string, a template, a
/// character or a comment does not close it, and brackets nest.
#[test]
fn annotation_arguments_end_at_the_matching_parenthesis() {
    for (source, arguments) in [
        (
            r#"@A("Use c)", ReplaceWith("c()")) x"#,
            r#""Use c)", ReplaceWith("c()")"#,
        ),
        (r#"@A("${f(")")})") x"#, r#""${f(")")})""#),
        ("@A(')') x", "')'"),
        ("@A(1 /* ) */ , 2) x", "1 /* ) */ , 2"),
        ("@A(1 // )\n, 2) x", "1 // )\n, 2"),
        (
            "@A([B::class, C::class], names = [\"a\"]) x",
            "[B::class, C::class], names = [\"a\"]",
        ),
        ("@A({ (1) }) x", "{ (1) }"),
        ("@A(@B(1), 2) x", "@B(1), 2"),
    ] {
        assert_eq!(
            kinds(source),
            vec![
                annotation(None, "A", Some(arguments)),
                TokenKind::Ident("x".to_string()),
                TokenKind::Eof
            ],
            "{}",
            source
        );
    }
}

/// Scenario "An argument list directly follows the name": after a space, `(` starts
/// something else, which is what `@Composable () -> Unit` needs.
#[test]
fn an_argument_list_directly_follows_the_name() {
    assert_eq!(
        kinds("@Composable () -> Unit"),
        vec![
            annotation(None, "Composable", None),
            TokenKind::LParen,
            TokenKind::RParen,
            TokenKind::Arrow,
            TokenKind::Ident("Unit".to_string()),
            TokenKind::Eof
        ]
    );
    assert_eq!(
        kinds("@Suppress\n(\"x\")")[..2],
        [annotation(None, "Suppress", None), TokenKind::LParen]
    );
}

/// Scenarios "Use-site targets" and "File annotations": a target is one of Kotlin's, directly
/// followed by `:` and the name.
#[test]
fn use_site_targets_are_part_of_the_annotation() {
    assert_eq!(
        kinds(r#"@file:JvmName("Utils")"#)[0],
        annotation(Some("file"), "JvmName", Some(r#""Utils""#))
    );
    assert_eq!(
        kinds("@get:JvmName")[0],
        annotation(Some("get"), "JvmName", None)
    );
    assert_eq!(
        kinds("@field:JvmField val")[0],
        annotation(Some("field"), "JvmField", None)
    );
    // A name that is no target, a space after the `:` and a `::` leave the annotation alone.
    assert_eq!(
        kinds("@nope:Suppress")[..2],
        [annotation(None, "nope", None), TokenKind::Colon]
    );
    assert_eq!(
        kinds("@get: Int")[..2],
        [annotation(None, "get", None), TokenKind::Colon]
    );
    assert_eq!(
        kinds("@file::class")[..2],
        [annotation(None, "file", None), TokenKind::Colon]
    );
}

/// The annotation's span covers its target and its arguments, and the lines its arguments
/// take are counted.
#[test]
fn an_annotation_token_spans_its_arguments() {
    let source = "@Preview(\n    showBackground = true,\n)\nfun";
    let tokens = tokens(source);
    assert_eq!(
        &source[tokens[0].span.start..tokens[0].span.end],
        &source[..source.len() - 4]
    );
    assert_eq!(tokens[1].kind, TokenKind::Fun);
    assert_eq!((tokens[1].span.line, tokens[1].span.column), (4, 1));
    assert!(tokens[1].is_preceded_by_newline);
}

/// Scenario "Malformed arguments and file annotations rejected": a list left open, also by a
/// closing bracket of another kind, and an error inside the list.
#[test]
fn unclosed_annotation_arguments_are_an_error() {
    for source in [
        "@Suppress(\"x\" fun f() { }",
        "@A(1",
        "@A(]",
        "@A(\"${ @B( } \")",
    ] {
        let kinds = kinds(source);
        assert!(
            matches!(&kinds[0], TokenKind::Error(message) if message.contains("Expected ')' to close the arguments")),
            "{}: {:?}",
            source,
            kinds[0]
        );
    }
    assert!(is_error(&kinds("@A(\"\\q\")")[0]));
    assert!(is_error(&kinds("@ Keeper")[0]));
    assert!(is_error(&kinds("@1")[0]));
}

/// Scenario "Annotations nested in arguments to any depth": an annotation inside an argument
/// list is part of the list's text, and 100,000 of them nested are one token, lexed in a loop
/// (the lexer once read each nested list by calling itself, and overflowed its stack).
#[test]
fn annotations_nest_in_arguments_to_any_depth() {
    let depth = 100_000;
    let arguments = format!(
        "{}\"x\"{}",
        "@Suppress(".repeat(depth - 1),
        ")".repeat(depth - 1)
    );
    let source = format!("@Suppress({}) fun", arguments);
    assert_eq!(
        kinds(&source),
        vec![
            annotation(None, "Suppress", Some(&arguments)),
            TokenKind::Fun,
            TokenKind::Eof
        ]
    );
    // Left open at every level, the list is one error, and the lexer still ends.
    let open = kinds(&"@Suppress(".repeat(depth));
    assert!(
        matches!(&open[0], TokenKind::Error(message) if message.contains("Expected ')' to close the arguments")),
        "{:?}",
        open[0]
    );
    assert_eq!(open[1..], [TokenKind::Eof]);
    // An annotation after the list takes its own arguments again.
    assert_eq!(
        kinds("@A(@B(1)) @C(2)")[..2],
        [
            annotation(None, "A", Some("@B(1)")),
            annotation(None, "C", Some("2"))
        ]
    );
    assert_eq!(
        kinds("@A(@B(1) @C(2)")[..1],
        [TokenKind::Error(
            "Expected ')' to close the arguments of '@A'".to_string()
        )]
    );
    // Also after a list that ends in an error.
    assert_eq!(
        kinds("@A(]) @C(2)")[1..3],
        [TokenKind::RParen, annotation(None, "C", Some("2"))]
    );
}

/// Scenario "An error inside an argument list is reported where it is": the error token of a
/// string or a comment left open inside the list spans that string or comment, not the
/// annotation, and its message is the string's or the comment's own.
#[test]
fn an_error_inside_annotation_arguments_is_located_where_it_is() {
    let source = "@Suppress(\n    \"x\",\n    \"open\n)\nfun f() { }";
    let lexed = tokens(source);
    let TokenKind::Error(message) = &lexed[0].kind else {
        panic!("expected an error token: {:?}", lexed[0]);
    };
    assert!(message.contains("Unterminated string"), "{}", message);
    assert_eq!((lexed[0].span.line, lexed[0].span.column), (3, 5));
    assert!(source[lexed[0].span.start..].starts_with("\"open"));

    let source = "@Suppress(\"x\", /* open )\nfun f() { }";
    let lexed = tokens(source);
    assert_eq!(
        lexed[0].kind,
        TokenKind::Error("Unterminated block comment".to_string())
    );
    assert_eq!((lexed[0].span.line, lexed[0].span.column), (1, 16));

    // A list left open has no place of its own: the error is the annotation's.
    let source = "fun f() { }\n@Suppress(\"x\"\nfun g() { }";
    let lexed = tokens(source);
    let error = lexed
        .iter()
        .find(|token| is_error(&token.kind))
        .expect("an error token");
    assert_eq!((error.span.line, error.span.column), (2, 1));
}

/// Comments inside an annotation's arguments are part of its text, not comments of the file.
#[test]
fn comments_inside_annotation_arguments_stay_in_the_token() {
    let (tokens, comments) =
        Lexer::new("// before\n@A(1 /* inside */) // after\nfun").tokenize_with_comments();
    assert_eq!(
        tokens[0].kind,
        annotation(None, "A", Some("1 /* inside */"))
    );
    assert_eq!(comments.len(), 2);
}

// --- Literal suffixes (`numeric-tower`)

/// syntax: "Long and Float suffixes".
#[test]
fn long_and_float_suffixes() {
    assert_eq!(
        kinds("1L 0xFFL 0b101L 1_000L 1f 1.5F 1e3f"),
        vec![
            TokenKind::Long(1),
            TokenKind::Long(255),
            TokenKind::Long(5),
            TokenKind::Long(1000),
            TokenKind::Float(1.0),
            TokenKind::Float(1.5),
            TokenKind::Float(1000.0),
            TokenKind::Eof,
        ]
    );
}

/// syntax: "A hexadecimal f is a digit".
#[test]
fn a_hexadecimal_f_is_a_digit() {
    assert_eq!(kinds("0x1f"), vec![TokenKind::Int(31), TokenKind::Eof]);
}

/// syntax: "Unsupported suffixes rejected", at the tokens.
#[test]
fn unsupported_suffixes_are_error_tokens() {
    for src in ["1l", "1u", "1UL", "1.5L", "0xFFu"] {
        assert!(
            kinds(src).iter().any(is_error),
            "{} must produce an error token",
            src
        );
    }
}
