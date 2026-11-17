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

/// A deterministic generator (xorshift), so that a failure names the seed that reproduces it.
struct Generator(u64);

impl Generator {
    fn new(seed: u64) -> Self {
        Generator(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

/// The types of generated parameters, each with a literal of it and the struct a twin
/// overload takes in its place.
const GENERATED_TYPES: [(&str, &str, &str); 5] = [
    ("Int", "1", "Z0"),
    ("Double", "2.5", "Z1"),
    ("String", "\"s\"", "Z2"),
    ("Char", "'c'", "Z3"),
    ("Boolean", "true", "Z4"),
];

#[derive(Clone, Copy, PartialEq)]
enum GeneratedKind {
    Plain,
    Vararg,
    Function,
}

#[derive(Clone, Copy)]
struct GeneratedParameter {
    name: &'static str,
    ty: usize,
    kind: GeneratedKind,
    default: bool,
}

/// A generated function `f`: up to four parameters of distinct types, some with defaults, at
/// most one `vararg`, the last one sometimes of function type.
fn generated_signature(generator: &mut Generator) -> Vec<GeneratedParameter> {
    let count = generator.below(5);
    let start = generator.below(GENERATED_TYPES.len());
    let vararg = generator.chance(40).then(|| generator.below(count.max(1)));
    (0..count)
        .map(|index| {
            let kind = if index + 1 == count && generator.chance(35) {
                GeneratedKind::Function
            } else if vararg == Some(index) {
                GeneratedKind::Vararg
            } else {
                GeneratedKind::Plain
            };
            GeneratedParameter {
                name: ["a", "b", "c", "d"][index],
                ty: (start + index) % GENERATED_TYPES.len(),
                kind,
                default: kind != GeneratedKind::Vararg && generator.chance(45),
            }
        })
        .collect()
}

/// The declaration of the generated function, the parameters `twins` taking their twin
/// struct in place of their type.
fn render_signature(parameters: &[GeneratedParameter], twins: &[bool]) -> String {
    let written: Vec<String> = parameters
        .iter()
        .zip(twins)
        .map(|(parameter, twin)| {
            let (ty, literal, twin_ty) = GENERATED_TYPES[parameter.ty];
            let (ty, literal) = if *twin {
                (twin_ty.to_string(), format!("{}()", twin_ty))
            } else {
                (ty.to_string(), literal.to_string())
            };
            match parameter.kind {
                GeneratedKind::Vararg => format!("vararg {}: {}", parameter.name, ty),
                GeneratedKind::Function if parameter.default => {
                    format!("{}: (Int) -> Int = {{ x -> x }}", parameter.name)
                }
                GeneratedKind::Function => format!("{}: (Int) -> Int", parameter.name),
                GeneratedKind::Plain if parameter.default => {
                    format!("{}: {} = {}", parameter.name, ty, literal)
                }
                GeneratedKind::Plain => format!("{}: {}", parameter.name, ty),
            }
        })
        .collect();
    format!("fun f({}): Int = 0\n", written.join(", "))
}

/// A call of the generated function: one that binds, by position, by name, with the
/// `vararg`'s elements or a spread and a trailing lambda, its named arguments in any order
/// and among the positional ones; then, some of the time, changed into one that may not.
fn generated_call(generator: &mut Generator, parameters: &[GeneratedParameter]) -> String {
    let literal = |parameter: &GeneratedParameter| GENERATED_TYPES[parameter.ty].1;
    let lambda = "{ x -> x }";
    let mut positional: Vec<String> = Vec::new();
    let mut named: Vec<String> = Vec::new();
    let mut trailing = None;
    let by_position = generator.below(parameters.len() + 1);
    let mut next = 0;
    while next < by_position {
        let parameter = &parameters[next];
        next += 1;
        match parameter.kind {
            GeneratedKind::Plain => positional.push(literal(parameter).to_string()),
            GeneratedKind::Function => positional.push(lambda.to_string()),
            GeneratedKind::Vararg => {
                if generator.chance(30) {
                    positional.push(format!("*listOf({})", literal(parameter)));
                } else {
                    for _ in 0..generator.below(4) {
                        positional.push(literal(parameter).to_string());
                    }
                }
                break;
            }
        }
    }
    for (index, parameter) in parameters.iter().enumerate().skip(next) {
        let last = index + 1 == parameters.len();
        match parameter.kind {
            GeneratedKind::Function if last && generator.chance(60) => {
                trailing = Some(lambda.to_string())
            }
            GeneratedKind::Vararg if generator.chance(50) => {}
            _ if parameter.default && generator.chance(50) => {}
            GeneratedKind::Vararg => named.push(format!(
                "{} = *listOf({})",
                parameter.name,
                literal(parameter)
            )),
            GeneratedKind::Function => named.push(format!("{} = {}", parameter.name, lambda)),
            GeneratedKind::Plain => {
                named.push(format!("{} = {}", parameter.name, literal(parameter)))
            }
        }
    }
    // Named arguments in any order, and sometimes among the positional ones.
    for index in (1..named.len()).rev() {
        named.swap(index, generator.below(index + 1));
    }
    let mut written = positional;
    for argument in named {
        let at = if generator.chance(25) {
            generator.below(written.len() + 1)
        } else {
            written.len()
        };
        written.insert(at, argument);
    }
    if generator.chance(40) {
        let any = |generator: &mut Generator| {
            GENERATED_TYPES[generator.below(GENERATED_TYPES.len())]
                .1
                .to_string()
        };
        match generator.below(7) {
            0 if !written.is_empty() => {
                written.remove(generator.below(written.len()));
            }
            1 if !written.is_empty() => {
                let copy = written[generator.below(written.len())].clone();
                written.push(copy);
            }
            2 => written.push(any(generator)),
            3 => written.push(format!("zz = {}", any(generator))),
            4 if !written.is_empty() => {
                let at = generator.below(written.len());
                written[at] = any(generator);
            }
            5 => trailing = Some(lambda.to_string()),
            6 if written.len() > 1 => {
                let (first, second) = (
                    generator.below(written.len()),
                    generator.below(written.len()),
                );
                written.swap(first, second);
            }
            _ => {}
        }
    }
    match trailing {
        Some(lambda) if written.is_empty() => format!("f {}", lambda),
        Some(lambda) => format!("f({}) {}", written.join(", "), lambda),
        None => format!("f({})", written.join(", ")),
    }
}

/// The dump of the body of `use`, the function a generated source declares first, with the
/// parameter types that the path of an overloaded `f` carries left out.
fn generated_use(tree: &TypedFile) -> String {
    let dump = tree.dump();
    let body: Vec<&str> = dump
        .lines()
        .skip_while(|line| !line.starts_with("fun main::use("))
        .skip(1)
        .take_while(|line| line.starts_with(' '))
        .collect();
    let mut text = body.join("\n");
    while let Some(start) = text.find("main::f(") {
        let open = start + "main::f".len();
        let mut depth = 0;
        let mut end = open;
        for (offset, character) in text[open..].char_indices() {
            match character {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                end = open + offset + 1;
                break;
            }
        }
        text.replace_range(open..end, "");
    }
    text
}

/// The second binder against the first, over generated signatures and calls (D3 of
/// `overloads`): a call of a function among overloads binds, and is built, exactly as the
/// call of that function declared alone. The twin overload has the function's parameter
/// names, defaults and `vararg`, so it accepts every shape the function accepts, and takes a
/// struct where the function takes a built-in type: for every parameter, so that the first
/// argument typed alone drops it, or for one, so that the arguments before it are checked
/// against the type both give them. An argument bound to another parameter than the one the
/// first binder gives it would be refused, or checked against that parameter's type, since
/// the parameters' types all differ. `PRISM_OVERLOAD_SEEDS` runs more seeds than the 300 of
/// every run.
#[test]
fn generated_calls_bind_among_overloads_as_they_bind_alone() {
    let seeds: u64 = std::env::var("PRISM_OVERLOAD_SEEDS")
        .ok()
        .and_then(|seeds| seeds.parse().ok())
        .unwrap_or(300);
    let structs: String = GENERATED_TYPES
        .iter()
        // Classes, whose values are words, so that a twin's `vararg` of one is no `E4048`
        // (D12 of `kotlin-collections`).
        .map(|(_, _, twin)| format!("class {}\n", twin))
        .collect();
    let (mut accepted, mut rejected, mut ambiguous) = (0, 0, 0);
    for seed in 0..seeds {
        let mut generator = Generator::new(seed);
        let parameters = generated_signature(&mut generator);
        let signature = render_signature(&parameters, &vec![false; parameters.len()]);
        let plain: Vec<usize> = (0..parameters.len())
            .filter(|index| parameters[*index].kind != GeneratedKind::Function)
            .collect();
        for _ in 0..3 {
            let call = generated_call(&mut generator, &parameters);
            let head = format!("fun use(): Int = {}\n{}", call, signature);
            let file = prism_parser::parse_source(&format!("{}{}", head, structs))
                .unwrap_or_else(|error| panic!("seed {}: '{}': {:?}", seed, call, error));
            let mut alone = TypeChecker::new(None, "main").with_library_imports();
            let alone_tree = alone.check_module(&file);
            // Every parameter's type differs in the twin, then one parameter's only. A
            // function with no such parameter has no twin: it would be its duplicate.
            let mut twins = Vec::new();
            if !plain.is_empty() {
                twins.push(plain.clone());
                twins.push(vec![plain[generator.below(plain.len())]]);
            }
            for differing in twins {
                let flags: Vec<bool> = (0..parameters.len())
                    .map(|index| differing.contains(&index))
                    .collect();
                let twin = render_signature(&parameters, &flags);
                let source = format!("{}{}{}", head, twin, structs);
                let file = prism_parser::parse_source(&source).expect("the twin parses");
                let mut among = TypeChecker::new(None, "main").with_library_imports();
                let among_tree = among.check_module(&file);
                let context = || {
                    format!(
                        "seed {}: '{}' of '{}' beside '{}': alone {:?}, among overloads {:?}",
                        seed,
                        call,
                        signature.trim_end(),
                        twin.trim_end(),
                        alone.errors,
                        among.errors
                    )
                };
                #[cfg(debug_assertions)]
                {
                    let (watched, checks) = among.overload_argument_checks();
                    assert!(checks <= watched, "{}", context());
                }
                if !alone.errors.is_empty() {
                    assert!(!among.errors.is_empty(), "{}", context());
                    rejected += 1;
                    continue;
                }
                // A call that gives no argument to a parameter the two functions differ in
                // fits both equally.
                let distinguished = differing
                    .iter()
                    .any(|index| call.contains(GENERATED_TYPES[parameters[*index].ty].1));
                let codes: Vec<&str> = among.errors.iter().map(|error| error.code()).collect();
                if !distinguished && codes == ["E4041"] {
                    ambiguous += 1;
                    continue;
                }
                assert!(among.errors.is_empty(), "{}", context());
                assert_eq!(
                    generated_use(&alone_tree),
                    generated_use(&among_tree),
                    "{}",
                    context()
                );
                #[cfg(debug_assertions)]
                {
                    let (watched, checks) = among.overload_argument_checks();
                    assert_eq!(watched, checks, "{}", context());
                }
                accepted += 1;
            }
        }
    }
    // The generator reaches the three outcomes, whatever the number of seeds.
    println!(
        "{} seeds: {} calls accepted alike, {} rejected alike, {} ambiguous",
        seeds, accepted, rejected, ambiguous
    );
    assert!(
        accepted > seeds && rejected > seeds / 2 && ambiguous > 0,
        "{} accepted, {} rejected, {} ambiguous",
        accepted,
        rejected,
        ambiguous
    );
}
