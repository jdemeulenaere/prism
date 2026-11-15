//! Tests of overload resolution that need the checker itself rather than its diagnostics
//! (the `overloads` change).

use prism_typechecker::TypeChecker;
use prism_typed_tree::{Item, TypedFile};

/// Checks `src`, which must have no error, returning the file's tree and the checker.
fn check(src: &str) -> (TypedFile, TypeChecker) {
    let file = prism_parser::parse_source(src).expect("source must parse");
    let mut checker = TypeChecker::new(None, "main").with_library_imports();
    let tree = checker.check_module(&file);
    assert!(checker.errors.is_empty(), "{:?}", checker.errors);
    (tree, checker)
}

/// The number of expression nodes of the body of the function `name` of `tree`.
fn nodes_of(tree: &TypedFile, name: &str) -> usize {
    let body = tree
        .items
        .iter()
        .find_map(|item| match item {
            Item::Function(function) if function.path.name == name => Some(function.body),
            _ => None,
        })
        .expect("the function is declared");
    tree.bodies[body].expressions.len()
}

/// The scenario "Arguments are checked the same number of times" of the `type-system` spec:
/// one call with four arguments builds the same expression nodes against one function and
/// against that function among sixteen overloads, each argument having been checked once.
#[test]
fn arguments_are_checked_the_same_number_of_times() {
    let types = ["Int", "Double", "String", "Char"];
    // Sixteen overloads: every pair of types for the first two parameters, the third
    // parameter agreed and the fourth with a default.
    let mut overloads = String::new();
    for first in types {
        for second in types {
            overloads.push_str(&format!(
                "fun log(a: {}, b: {}, tag: String, level: Int = 0): Int = level\n",
                first, second
            ));
        }
    }
    let call = "fun f(n: Int, name: String): Int = log(n + 1, 2.5 * 2.0, name.length.toString(), level = n)\n";
    let single = format!(
        "fun log(a: Int, b: Double, tag: String, level: Int = 0): Int = level\n{}",
        call
    );
    let (single_tree, single_checker) = check(&single);
    let (overloaded_tree, overloaded_checker) = check(&format!("{}{}", overloads, call));
    assert_eq!(
        nodes_of(&single_tree, "f"),
        nodes_of(&overloaded_tree, "f"),
        "the call builds the same nodes whatever the number of candidates"
    );
    // A name declared once never reaches overload resolution.
    #[cfg(debug_assertions)]
    {
        assert_eq!(single_checker.overload_argument_checks(), (0, 0));
        assert_eq!(overloaded_checker.overload_argument_checks(), (4, 4));
    }
    let _ = (single_checker, overloaded_checker);
}

/// Overloaded calls nested in the arguments and in the lambdas of overloaded calls check each
/// argument once, on every road: agreed, alone, and a lambda after the choice or deciding it.
#[test]
fn nested_overloaded_calls_check_each_argument_once() {
    let source = "\
fun twice(f: () -> Int): Int = f() * 2
fun twice(f: () -> Double): Double = f() * 2.0
fun pick(a: Int, tag: String): Int = a
fun pick(a: Double, tag: String): Double = a
fun pick(a: String, tag: String): Int = a.length
fun each(n: Int, body: (Int) -> Int): Int = body(n)
fun each(s: &String, body: (&String) -> Int): Int = body(s)
fun f(name: String): Int = pick(twice { pick(twice { 1 }, name.clone()) + each(3) { i -> pick(i, \"a\") } }, \"b\") + pick(twice { 1.5 }.toInt(), \"c\")
";
    let (_, checker) = check(source);
    #[cfg(debug_assertions)]
    {
        let (watched, checks) = checker.overload_argument_checks();
        assert_eq!(watched, checks, "each argument is checked exactly once");
        assert_eq!(watched, 13, "the arguments of the eight overloaded calls");
    }
    let _ = checker;
}

/// The codes `src` is rejected with, in order, or nothing when it checks.
fn codes(src: &str) -> Vec<&'static str> {
    let file = prism_parser::parse_source(src).expect("source must parse");
    let mut checker = TypeChecker::new(None, "main").with_library_imports();
    checker.check_module(&file);
    let mut codes: Vec<&'static str> = checker.errors.iter().map(|error| error.code()).collect();
    codes.dedup();
    codes
}

/// A call binds to a function among overloads exactly when it binds to that function
/// declared alone: positional and named arguments, defaults, a `vararg`'s elements and
/// spread, and a trailing lambda (D3 of `overloads`). The second overload takes seven
/// parameters, which no call here gives, so it never competes.
#[test]
fn a_call_binds_among_overloads_as_it_binds_alone() {
    let signatures = [
        "fun f(a: Int, b: Int = 0, c: String = \"\"): Int = a",
        "fun f(a: Int, vararg xs: Int): Int = a",
        "fun f(vararg xs: Int, last: String = \"\"): Int = 1",
        "fun f(a: Int = 0, body: (Int) -> Int): Int = body(a)",
        "fun f(a: Int, b: Int): Int = a",
        "fun f(): Int = 0",
    ];
    let calls = [
        "f()",
        "f(1)",
        "f(1, 2)",
        "f(1, 2, 3)",
        "f(1, 2, \"s\")",
        "f(a = 1)",
        "f(b = 2, a = 1)",
        "f(1, a = 2)",
        "f(1, c = \"s\")",
        "f(1, d = 4)",
        "f(a = 1, a = 2)",
        "f(1, 2, 3, 4)",
        "f(1, *listOf(2, 3))",
        "f(*listOf(1), 2)",
        "f(1, xs = *listOf(2))",
        "f(1, xs = 2)",
        "f(last = \"z\")",
        "f(1, 2, last = \"z\")",
        "f { x -> x }",
        "f(1) { x -> x }",
        "f(1, { x -> x })",
        "f(body = { x -> x })",
        "f(1, 2) { x -> x }",
        "f(a = 1) { x -> x }",
    ];
    let never = "fun f(a: Int, b: Int, c: Int, d: Int, e: Int, g: Int, h: Int): Int = a\n";
    for signature in signatures {
        for call in calls {
            let body = format!("fun use(): Int = {}\n", call);
            let alone = codes(&format!("{}\n{}", signature, body));
            let among = codes(&format!("{}\n{}{}", signature, never, body));
            assert_eq!(
                alone.is_empty(),
                among.is_empty(),
                "'{}' of '{}': alone {:?}, among overloads {:?}",
                call,
                signature,
                alone,
                among
            );
        }
    }
}
