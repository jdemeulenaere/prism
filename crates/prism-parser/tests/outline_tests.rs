//! The outline pass (D4 of `packages-and-imports`; the `package-resolution` spec, "The Package
//! Index Is Built From Outlines" and "A File That Cannot Be Outlined Fails Its Package").

use prism_ast::Visibility;
use prism_parser::{
    implied_names, mentions_of, outline, parse_source, parse_source_with_outline, Outline,
    OutlineKind,
};
use std::path::{Path, PathBuf};

/// Every `.prism` file under `directory`, at any depth.
fn prism_files(directory: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            prism_files(&path, files);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "prism")
        {
            files.push(path);
        }
    }
}

/// The sources of the repository: the fixture corpus of `prism-cli`, the formatter's golden
/// files, `examples/` and `library/`.
fn corpus() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for directory in [
        "crates/prism-cli/tests/fixtures",
        "crates/prism-cli/tests/benchmarks",
        "crates/prism-formatter/tests",
        "examples",
        "library",
    ] {
        prism_files(&root.join(directory), &mut files);
    }
    files.sort();
    files
}

/// The `package-resolution` scenario "The outline of every source agrees with its parse": for
/// every source of the repository that parses, the outline read from its tokens lists exactly
/// the declarations, package and imports of its syntax tree. The walk is shared out between
/// the machine's cores.
#[test]
fn the_outline_of_every_source_agrees_with_its_parse() {
    let files = corpus();
    assert!(files.len() > 2000, "the corpus was not found");
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let (parsed, mismatches): (usize, Vec<String>) = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut parsed = 0;
                    let mut mismatches = Vec::new();
                    while let Some(path) =
                        files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                    {
                        let Ok(source) = std::fs::read_to_string(path) else {
                            continue;
                        };
                        let Ok(file) = parse_source(&source) else {
                            continue;
                        };
                        parsed += 1;
                        let from_tree = Outline::of(&file);
                        match outline(&source) {
                            Ok(from_tokens) if from_tokens == from_tree => {}
                            Ok(from_tokens) => mismatches.push(format!(
                                "{}:\n  tokens: {:?}\n  tree:   {:?}",
                                path.display(),
                                from_tokens.declarations,
                                from_tree.declarations
                            )),
                            Err(error) => mismatches.push(format!("{}: {}", path.display(), error)),
                        }
                        // The road a reached file takes gives the same outline.
                        let outlined = parse_source_with_outline(&source).expect("it parses");
                        assert_eq!(outlined.outline, from_tree, "{}", path.display());
                        assert_eq!(outlined.file, file, "{}", path.display());
                    }
                    (parsed, mismatches)
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .fold((0, Vec::new()), |(parsed, mut all), (count, mismatches)| {
                all.extend(mismatches);
                (parsed + count, all)
            })
    });
    assert!(parsed > 2000, "only {} sources parsed", parsed);
    assert!(
        mismatches.is_empty(),
        "{} of {} outlines differ from their parse:\n{}",
        mismatches.len(),
        parsed,
        mismatches
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

fn names(outline: &Outline) -> Vec<(&str, OutlineKind, Option<&str>, Visibility)> {
    outline
        .declarations
        .iter()
        .map(|declaration| {
            (
                declaration.name.as_str(),
                declaration.kind,
                declaration.receiver.as_deref(),
                declaration.visibility,
            )
        })
        .collect()
}

#[test]
fn an_outline_lists_names_kinds_receivers_and_visibilities() {
    let source = "package app.ui\n\nimport /lib/text\n\n\
        public fun shout(s: &String): String = s.clone()\n\
        internal val Limit: Int = 3\n\
        package struct Gap : Copy { val size: Int }\n\
        enum Mode { On, Off }\n\
        context(scope: RowScope) public fun Modifier.weight(w: Double): Modifier = this\n\
        public val <T> List<T>.last: Int get() = size - 1\n\
        private operator mut fun Bag.get(index: Int): &mut Item = items[index]\n";
    let outlined = outline(source).expect("it outlines");
    assert_eq!(
        outlined.package,
        Some(vec!["app".to_string(), "ui".to_string()])
    );
    assert_eq!(outlined.imports.len(), 1);
    assert_eq!(
        names(&outlined),
        vec![
            ("shout", OutlineKind::Function, None, Visibility::Public),
            ("Limit", OutlineKind::Value, None, Visibility::Internal),
            ("Gap", OutlineKind::Type, None, Visibility::Package),
            ("Mode", OutlineKind::Type, None, Visibility::Private),
            (
                "weight",
                OutlineKind::Extension,
                Some("Modifier"),
                Visibility::Public
            ),
            (
                "last",
                OutlineKind::Extension,
                Some("List"),
                Visibility::Public
            ),
            (
                "get",
                OutlineKind::Extension,
                Some("Bag"),
                Visibility::Private
            ),
        ]
    );
    assert_eq!(
        outlined.declarations[4].context.as_deref(),
        Some("RowScope")
    );
    assert_eq!(
        outlined,
        Outline::of(&parse_source(source).expect("it parses"))
    );
}

/// "An error inside a body does not fail the outline": a body the parser rejects, and one the
/// lexer rejects, are outlined when their brackets balance.
#[test]
fn an_error_inside_balanced_brackets_does_not_fail_the_outline() {
    let source = "package app\n\npackage fun draft(): Int { return 1 + }\n\
        fun other(): Int { val c = '' ; return 2 }\nfun last() {}\n";
    assert!(parse_source(source).is_err());
    let outlined = outline(source).expect("it outlines");
    assert_eq!(
        names(&outlined)
            .iter()
            .map(|(name, ..)| *name)
            .collect::<Vec<_>>(),
        vec!["draft", "other", "last"]
    );
}

/// "A sibling that cannot be outlined": brackets that do not balance, and text at top level
/// that begins no declaration, are `E2001`.
#[test]
fn unbalanced_brackets_and_stray_text_fail_the_outline() {
    for source in [
        "fun f() { if (true) { }\nfun g() {}\n",
        "fun f() { } }\nfun g() {}\n",
        "!!! THIS IS COMPLETELY BROKEN SYNTAX &&& !!!\n",
        "fun f() {}\nhello\n",
        "import\nfun f() {}\n",
    ] {
        let error = outline(source).expect_err(source);
        assert_eq!(error.code, "E2001", "{}", source);
    }
}

/// A continuation line of an expression body or an initializer that starts with a word which
/// also begins declarations is part of the expression, as the parser reads it.
#[test]
fn a_continuation_line_is_not_a_declaration() {
    let source = "fun f(internal: Int, operator: Int, get: Int): Int =\n    internal +\n    \
        operator +\n    get\n\nval total: Int = f(1, 2, 3) +\n    const\nval const: Int = 1\n\
        val Int.twice: Int\n    get() = this * 2\nfun g(): Int = 1\n";
    let file = parse_source(source).expect("it parses");
    let outlined = outline(source).expect("it outlines");
    assert_eq!(outlined, Outline::of(&file));
    assert_eq!(
        names(&outlined)
            .iter()
            .map(|(name, ..)| *name)
            .collect::<Vec<_>>(),
        vec!["f", "total", "const", "twice", "g"]
    );
}

/// Declarations written on one line are told apart by their keywords.
#[test]
fn declarations_on_one_line_are_told_apart() {
    let source = "struct A {} struct B(val n: Int) fun f() {} val x: Int = 1 fun g(): Int = x\n";
    let file = parse_source(source).expect("it parses");
    assert_eq!(outline(source).expect("it outlines"), Outline::of(&file));
    assert_eq!(file.declarations.len(), 5);
}

/// The names each kind of token stands for (D6): what an operator, a `for` loop or a template
/// may call without an identifier naming it.
#[test]
fn the_implied_names_of_each_token() {
    use prism_lexer::{Lexer, TokenKind};
    let implied = |source: &str| -> Vec<&'static str> {
        let mut names: Vec<&'static str> = Lexer::new(source)
            .tokenize_all()
            .iter()
            .flat_map(|token| implied_names(&token.kind))
            .copied()
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    };
    assert_eq!(implied("a + b"), ["plus", "unaryPlus"]);
    assert_eq!(implied("a -= b"), ["minus", "unaryMinus"]);
    assert_eq!(implied("a * b / c % d"), ["div", "rem", "times"]);
    assert_eq!(implied("a *= b"), ["times"]);
    assert_eq!(implied("a++"), ["inc", "plus"]);
    assert_eq!(implied("--a"), ["dec", "minus"]);
    assert_eq!(implied("!a"), ["not"]);
    assert_eq!(implied("a == b"), ["equals"]);
    assert_eq!(implied("a != b"), ["equals"]);
    assert_eq!(implied("a < b"), ["compareTo"]);
    assert_eq!(implied("a >= b"), ["compareTo"]);
    assert_eq!(implied("a in b"), ["contains"]);
    assert_eq!(implied("a !in b"), ["contains"]);
    assert_eq!(implied("a[i]"), ["get", "set"]);
    assert_eq!(implied("a()"), ["invoke"]);
    // A call written with a trailing lambda alone has no parenthesis.
    assert_eq!(implied("a { 1 }"), ["invoke"]);
    assert_eq!(
        implied("for (x in xs) {}"),
        ["contains", "hasNext", "invoke", "iterator", "next"]
    );
    assert_eq!(implied("\"n = $n\""), ["toString"]);
    assert!(implied_names(&TokenKind::Dot).is_empty());

    // The mentions of a file: its identifiers, its template names and the implied names, once
    // each and sorted; `print` and `println` stand for `toString`.
    let tokens =
        Lexer::new("fun f(xs: Items) { println(xs.size) ; val t = \"$total\" }").tokenize_all();
    assert_eq!(
        mentions_of(&tokens),
        ["Items", "f", "invoke", "println", "size", "t", "toString", "total", "xs"]
    );
    let outlined = parse_source_with_outline("package app\nimport lib\nfun main() { helper(1) }\n")
        .expect("it parses");
    // The header mentions nothing: `app` and `lib` are no names of a declaration.
    assert_eq!(outlined.mentions, ["helper", "invoke", "main"]);
}

/// "The outline of every source agrees with its parse", for a declaration named `compose`: the
/// lexer gives the modifier's word a token of its own, which the parser also reads as an
/// identifier, so the outline names the declaration and a file that uses it mentions it.
#[test]
fn a_declaration_named_compose_is_outlined_and_mentioned() {
    let source = "package app\n\npackage fun compose(n: Int): Int = n\n\
        package val total: Int = compose(1)\ncompose fun Screen() {}\n";
    let parsed = parse_source_with_outline(source).expect("it parses");
    let outlined = outline(source).expect("it outlines");
    assert_eq!(outlined, parsed.outline);
    assert_eq!(
        names(&outlined)
            .iter()
            .map(|(name, ..)| *name)
            .collect::<Vec<_>>(),
        vec!["compose", "total", "Screen"]
    );
    assert!(parsed.mentions.iter().any(|name| name == "compose"));
}
