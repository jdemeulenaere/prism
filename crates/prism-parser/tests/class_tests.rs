//! Scenario coverage for the class grammar (the `syntax` spec's requirements on classes):
//! AST-shape assertions for the scenarios whose THEN is "parses as ...". The accept and reject
//! forms of the same scenarios are fixtures in `prism-cli/tests/fixtures/syntax`.

use prism_ast::*;
use prism_parser::parse_source;

fn parse(src: &str) -> SourceFile {
    parse_source(src).unwrap_or_else(|e| panic!("source must parse: {}\n{}", e, src))
}

/// The only declaration of `src`, a class.
#[track_caller]
fn class_of(src: &str) -> ClassDecl {
    let file = parse(src);
    match &file.declarations[..] {
        [Declaration::Class(class)] => class.clone(),
        other => panic!("expected one class, got {:?}", other),
    }
}

#[track_caller]
fn binary(e: &Expr) -> (BinaryOp, &Expr, &Expr) {
    match &e.kind {
        ExprKind::Binary { op, left, right } => (*op, left, right),
        other => panic!("expected a binary operator, got {:?}", other),
    }
}

#[track_caller]
fn ident(e: &Expr) -> &str {
    match &e.kind {
        ExprKind::Ident(name) => name,
        other => panic!("expected a name, got {:?}", other),
    }
}

/// syntax: "Class headers parse".
#[test]
fn class_headers_parse() {
    let empty = class_of("class Empty");
    assert_eq!(
        (empty.name.as_str(), empty.visibility, empty.has_body),
        ("Empty", Visibility::Private, false)
    );
    assert!(empty.constructor.is_none() && empty.members.is_empty());

    let counter = class_of("class Counter { var count: Int = 0 }");
    assert!(counter.constructor.is_none() && counter.has_body);
    assert_eq!(counter.members.len(), 1);

    let todo = class_of(
        "public class Todo(val id: Int, var title: String, initialDone: Boolean = false,)",
    );
    assert_eq!(todo.visibility, Visibility::Public);
    let constructor = todo.constructor.expect("a primary constructor");
    assert!(!constructor.has_keyword && constructor.visibility.is_none());
    let shapes: Vec<(&str, Option<bool>, bool)> = constructor
        .params
        .iter()
        .map(|p| {
            (
                p.param.name.as_str(),
                p.property.map(|property| property.is_var),
                p.param.default_value.is_some(),
            )
        })
        .collect();
    assert_eq!(
        shapes,
        vec![
            ("id", Some(false), false),
            ("title", Some(true), false),
            ("initialDone", None, true)
        ]
    );

    let token = class_of("internal class Token private constructor(private val text: String)");
    assert_eq!(token.visibility, Visibility::Internal);
    let constructor = token.constructor.expect("a primary constructor");
    assert!(constructor.has_keyword);
    assert_eq!(constructor.visibility, Some(Visibility::Private));
    assert_eq!(
        constructor.params[0].property,
        Some(PropertyModifier {
            is_var: false,
            visibility: Some(Visibility::Private)
        })
    );

    let model = class_of("@Stable class Model()");
    assert_eq!(model.annotations.len(), 1);
    assert!(model
        .constructor
        .is_some_and(|constructor| constructor.params.is_empty()));
}

/// syntax: "Constructor parameters parse".
#[test]
fn constructor_parameters_parse() {
    let todo = class_of("class Todo(private val id: Int, var title: String = \"\", count: Int,)");
    let params = todo.constructor.expect("a primary constructor").params;
    assert_eq!(params.len(), 3);
    assert_eq!(
        params[0].property,
        Some(PropertyModifier {
            is_var: false,
            visibility: Some(Visibility::Private)
        })
    );
    assert_eq!(
        params[1].property,
        Some(PropertyModifier {
            is_var: true,
            visibility: None
        })
    );
    assert!(params[1].param.default_value.is_some());
    assert!(params[2].property.is_none());
}

/// syntax: "A property modifier on a function parameter is still rejected".
#[test]
fn a_property_modifier_on_a_function_parameter_is_still_rejected() {
    let error = parse_source("fun f(val x: Int) { }").expect_err("a val parameter");
    assert_eq!(error.code, "E2001");
}

/// syntax: "Members parse".
#[test]
fn members_parse() {
    let class = class_of(
        "class Vec(val total: Int) {\n    private val items: List<Int> = listOf()\n    init { total = 1 }\n    fun add(n: Int) { total += n }\n    @Composable fun Show() { }\n    operator fun plus(other: Vec): Vec = this\n    constructor(n: Int) : this(n, n) { }\n    class Inner(val x: Int)\n}",
    );
    let kinds: Vec<&str> = class
        .members
        .iter()
        .map(|member| match member {
            ClassMember::Property(_) => "property",
            ClassMember::Init(_) => "init",
            ClassMember::Function(_) => "function",
            ClassMember::Constructor(_) => "constructor",
            ClassMember::Class(_) => "class",
        })
        .collect();
    assert_eq!(
        kinds,
        vec![
            "property",
            "init",
            "function",
            "function",
            "function",
            "constructor",
            "class"
        ]
    );
    let ClassMember::Property(items) = &class.members[0] else {
        panic!("expected a property");
    };
    assert_eq!(items.visibility, Some(Visibility::Private));
    let ClassMember::Function(show) = &class.members[3] else {
        panic!("expected a function");
    };
    assert!(show.function.is_compose && !show.visibility_written);
    assert_eq!(show.function.visibility, Visibility::Public);
    let ClassMember::Function(plus) = &class.members[4] else {
        panic!("expected a function");
    };
    assert!(plus.function.is_operator);
    let ClassMember::Constructor(constructor) = &class.members[5] else {
        panic!("expected a constructor");
    };
    assert_eq!(constructor.params.len(), 1);
    assert_eq!(
        constructor.delegation.as_ref().map(|(args, _)| args.len()),
        Some(2)
    );
    let ClassMember::Class(inner) = &class.members[6] else {
        panic!("expected a nested class");
    };
    assert_eq!(
        (inner.name.as_str(), inner.qualified_name.as_str()),
        ("Inner", "Vec.Inner")
    );
    assert_eq!(inner.visibility, Visibility::Public);
}

/// syntax: "Members on one line need a separator".
#[test]
fn members_on_one_line_need_a_separator() {
    let error =
        parse_source("class P { val x: Int = 1 val y: Int = 2 }").expect_err("no separator");
    assert_eq!(error.code, "E2001");
    let class = class_of("class P { val x: Int = 1; val y: Int = 2 }");
    assert_eq!(class.members.len(), 2);
}

/// syntax: "Accessors parse".
#[test]
fn accessors_parse() {
    let class = class_of(
        "class Model {\n    var filter: Int = 0\n        private set\n    val left: Int get() = total - done\n    var name: String = \"\"\n        get() = field\n        set(value) { field = value }\n}",
    );
    let properties: Vec<&PropertyDecl> = class.properties().collect();
    assert_eq!(properties.len(), 3);
    let filter = properties[0];
    assert!(filter.getter.is_none());
    let setter = filter.setter.as_ref().expect("a setter clause");
    assert_eq!(setter.visibility, Some(Visibility::Private));
    assert!(setter.setter.is_none());
    assert!(filter.has_default_accessors() && filter.is_stored());
    assert_eq!(filter.setter_visibility(), Some(Visibility::Private));

    let left = properties[1];
    assert!(left.getter.is_some() && left.setter.is_none() && left.initializer.is_none());
    assert!(!left.is_stored());

    let name = properties[2];
    assert!(name.getter.is_some() && name.written_setter().is_some());
    assert!(name.uses_field && name.is_stored() && !name.has_default_accessors());
    assert!(name.getter_first);

    // An accessor after an initializer starts on the next line.
    let error = parse_source("class A { val size: Int = 0 get() = 1 }").expect_err("one line");
    assert_eq!(error.code, "E2001");
}

/// syntax: "The words as names".
#[test]
fn the_words_of_a_class_as_names() {
    for source in [
        "fun init(field: Int): Int = field",
        "fun f() { val constructor = 1; val init = constructor }",
        "struct S { val field: Int, val init: Int }",
        "fun g(class: Int): Int = class + 1",
        "val x: Int = 1\nfun h(): Int { val data = x; val open = data; return open }",
        "fun k(get: Int, set: Int): Int = get + set",
    ] {
        parse(source);
    }
}

/// syntax: "class is not a name where a declaration starts".
#[test]
fn class_is_not_a_name_where_a_declaration_starts() {
    let error = parse_source("class\n= 1").expect_err("a class without a name");
    assert_eq!(error.code, "E2001");
    assert!(
        error.message.contains("A class needs a name"),
        "{}",
        error.message
    );
}

/// syntax: "Identity operators parse".
#[test]
fn identity_operators_parse() {
    let file = parse("fun f(a: Any, b: Any, c: Any, d: Any): Boolean = a === b && c !== d");
    let Declaration::Function(function) = &file.declarations[0] else {
        panic!("expected a function");
    };
    let Some(FunctionBody::Expr(body)) = &function.body else {
        panic!("expected an expression body");
    };
    let (op, left, right) = binary(body);
    assert_eq!(op, BinaryOp::And);
    let (left_op, a, b) = binary(left);
    assert_eq!(
        (left_op, ident(a), ident(b)),
        (BinaryOp::Identical, "a", "b")
    );
    let (right_op, c, d) = binary(right);
    assert_eq!(
        (right_op, ident(c), ident(d)),
        (BinaryOp::NotIdentical, "c", "d")
    );
}

/// syntax: "Forms that are supported now": generic classes and interfaces parse.
#[test]
fn generic_classes_and_interfaces_parse() {
    for source in [
        "class Box<T>(val value: T)",
        "interface Source<out T> { fun next(): T }",
        "open class Cell<in T : Comparable<T>, U,>(var value: U)",
    ] {
        parse_source(source).unwrap_or_else(|error| panic!("{}: {}", source, error));
    }
}

/// syntax: "Forms of later packets".
#[test]
fn class_forms_of_later_packets_are_rejected() {
    for (source, named) in [
        (
            "class F(l: Listener) : Listener by l",
            "Delegation to an object ('by')",
        ),
        (
            "val x by lazy { 1 }",
            "Top-level property delegation ('by')",
        ),
        (
            "val Int.x by lazy { 1 }",
            "Delegated extension properties ('by')",
        ),
        (
            "val Int.x: Int by lazy { 1 }",
            "Delegated extension properties ('by')",
        ),
        (
            "class E { fun Int.twice(): Int = this * 2 }",
            "Members with a receiver",
        ),
        ("fun f() { class Local }", "Classes in a function body"),
        (
            "class K { enum class Color { Red } }",
            "Enum classes declared in a body",
        ),
        (
            "enum class Op { Plus { override fun f(): Int = 1 } }",
            "Entries with bodies",
        ),
        (
            "enum class S : Labelled { A }",
            "Enum classes implementing interfaces",
        ),
        (
            "enum class S { A; override fun toString(): String = \"s\" }",
            "Open, abstract and overriding members of an enum class",
        ),
        (
            "enum class S { A; val n = 1 }",
            "Properties of an enum class without a written type",
        ),
        (
            "class F { fun <T> id(x: T): T = x }",
            "Type parameters on a member function",
        ),
        ("class G { lateinit var x: Int }", "'lateinit'"),
        ("fun g() { object Local }", "Objects in a function body"),
        ("class H { fun f(): H = this@H }", "'this@'"),
    ] {
        let error = parse_source(source).expect_err(source);
        assert_eq!(error.code, "E2001", "{}", source);
        assert!(
            error.message.contains(named) && error.message.contains("not supported yet"),
            "{}: {}",
            source,
            error.message
        );
    }
}

/// syntax: "Delegated Locals and Properties" (`property-delegation` D1).
#[test]
fn delegated_locals_and_properties_parse() {
    let file = parse_source(
        "\
fun f(by: Int): Int {
    var count by mutableStateOf(by)
    val lazyVal: Int by lazy { count }
    return lazyVal
}

class Holder(p: Int) {
    val title by lazy { \"hi\" }
    var count: Int by mutableStateOf(p)
        private set
    override val label: String by provider
}
",
    )
    .expect("delegated locals and class properties parse");

    let Declaration::Function(f) = &file.declarations[0] else {
        panic!("expected function");
    };
    let Some(FunctionBody::Block(block)) = &f.body else {
        panic!("expected block");
    };
    assert!(matches!(
        &block.statements[0].kind,
        StatementKind::Local {
            is_var: true,
            name,
            ty: None,
            delegate: Some(_),
            ..
        } if name == "count"
    ));
    assert!(matches!(
        &block.statements[1].kind,
        StatementKind::Local {
            is_var: false,
            name,
            ty: Some(_),
            delegate: Some(_),
            ..
        } if name == "lazyVal"
    ));

    let Declaration::Class(holder) = &file.declarations[1] else {
        panic!("expected class");
    };
    let props: Vec<&PropertyDecl> = holder.properties().collect();
    assert_eq!(props.len(), 3);
    assert!(
        props[0].delegate.is_some() && !props[0].is_stored() && !props[0].has_default_accessors()
    );
    assert!(
        props[1].delegate.is_some()
            && props[1]
                .setter
                .as_ref()
                .is_some_and(|s| s.visibility == Some(Visibility::Private) && s.setter.is_none())
    );
    assert!(props[2].delegate.is_some() && props[2].modifiers.is_override);
}

/// syntax: "Unsupported delegation forms rejected" (`property-delegation` D1).
#[test]
fn unsupported_delegation_forms_rejected() {
    for (source, snippet) in [
        ("val x by e", "Top-level property delegation"),
        ("val Int.x by e", "Delegated extension properties"),
        ("val Int.x: Int by e", "Delegated extension properties"),
        ("class A(val x by e)", "parameter cannot have a delegate"),
        (
            "class A(val x: Int by e)",
            "parameter cannot have a delegate",
        ),
        ("fun f(x: Int by e) {}", "parameter cannot have a delegate"),
        (
            "struct S { val x by e }",
            "struct field cannot have a delegate",
        ),
        (
            "struct S { val x: Int by e }",
            "struct field cannot have a delegate",
        ),
        (
            "struct S(val x: Int by e)",
            "struct field cannot have a delegate",
        ),
        (
            "interface I { val x by e }",
            "interface property cannot have a delegate",
        ),
        (
            "interface I { val x: Int by e }",
            "interface property cannot have a delegate",
        ),
        (
            "class B { val x = 1 by e }",
            "both an initializer '=' and a delegate",
        ),
        (
            "class B { val x by e = 1 }",
            "both 'by' and an initializer '='",
        ),
        (
            "fun f() { val x = 1 by e }",
            "both an initializer '=' and a delegate",
        ),
        (
            "fun f() { val x by e = 1 }",
            "both 'by' and an initializer '='",
        ),
        (
            "fun f() { val (a, b) by e }",
            "destructuring declaration cannot use a delegate",
        ),
        (
            "fun f() { when (val x by e) { else -> 1 } }",
            "property delegation ('by') is not allowed",
        ),
        (
            "class C { val x by e\n    get() = 1 }",
            "cannot have a custom getter",
        ),
        (
            "class C { var x by e\n    set(v) {} }",
            "cannot have a custom setter",
        ),
        (
            "object O { const val x by e }",
            "'const val' cannot have a delegate",
        ),
        ("class D : I by d", "Delegation to an object ('by')"),
    ] {
        let error = parse_source(source).expect_err(source);
        assert_eq!(error.code, "E2001", "{}", source);
        assert!(
            error.message.contains(snippet),
            "{}: expected '{}' in '{}'",
            source,
            snippet,
            error.message
        );
    }
}

/// syntax: "Parsing the modifiers" (`data-enum-sealed`): the data class half, and the words
/// staying names elsewhere.
#[test]
fn parsing_the_modifiers() {
    let post = class_of("public data class Post(val id: Int, val title: String,)");
    assert!(post.modifiers.is_data);
    assert_eq!(post.name, "Post");
    // Its generated members come first, derived from the header (D6).
    let generated: Vec<(&str, GeneratedMember)> = post
        .members
        .iter()
        .filter_map(|member| match member {
            ClassMember::Function(function) => function
                .generated
                .map(|generated| (function.function.name.as_str(), generated)),
            _ => None,
        })
        .collect();
    assert_eq!(
        generated,
        vec![
            ("copy", GeneratedMember::Copy),
            ("component1", GeneratedMember::Component(1)),
            ("component2", GeneratedMember::Component(2)),
            ("equals", GeneratedMember::Equals),
            ("hashCode", GeneratedMember::HashCode),
            ("toString", GeneratedMember::ToString),
        ]
    );
    // A nested data class, and a body declaring `toString`, which is not generated.
    let outer = class_of(
        "class Outer { data class Inner(val v: Double) { override fun toString(): String = \"i\" } }",
    );
    let ClassMember::Class(inner) = &outer.members[0] else {
        panic!("expected a nested class");
    };
    assert!(inner.modifiers.is_data);
    assert_eq!(
        inner
            .functions()
            .filter(|function| function.function.name == "toString")
            .count(),
        1
    );
    // `data` is a name where no declaration starts.
    let file = parse("fun f(data: Int, sealed: Int): Int = data + sealed");
    assert!(matches!(&file.declarations[..], [Declaration::Function(_)]));
    // A plain class has no generated member.
    let plain = class_of("class P(val x: Int)");
    assert!(plain.members.is_empty());
}

/// syntax: "Parsing the modifiers" (the enum class half) and "Entries with arguments and a
/// trailing comma" of "Enum Class Bodies" (D9 of
/// `data-enum-sealed`): an enum class is its type, a Prism enum of its entries that keeps the
/// class as written, followed by the declarations it stands for; `enum` alone is a Prism enum.
#[test]
fn parsing_enum_classes() {
    let file = parse(
        "enum class Color(val rgb: Int) { Red(0xFF0000), Green(0x00FF00); fun hex(): String = \"\" }\nenum class E { A, B, }\nenum Old { A, B }",
    );
    let Declaration::Enum(color) = &file.declarations[0] else {
        panic!("expected the enum class's type first");
    };
    let class = color.class_form.as_ref().expect("an enum class");
    let entries: Vec<&str> = class
        .entries
        .iter()
        .flatten()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(entries, ["Red", "Green"]);
    assert_eq!(class.members.len(), 1);
    assert!(class.entries.as_ref().unwrap()[0].arguments.is_some());
    // Then the hidden entry class and table, the property, the member and `entries`, all
    // generated.
    let generated: Vec<&str> = file.declarations[1..]
        .iter()
        .take_while(|declaration| declaration.is_generated())
        .map(Declaration::name)
        .collect();
    assert_eq!(
        generated,
        ["Color$Entry", "Color$table", "rgb", "hex", "Color$entries"]
    );
    let enums: Vec<(&str, bool)> = file
        .declarations
        .iter()
        .filter_map(|declaration| match declaration {
            Declaration::Enum(e) => Some((e.name.as_str(), e.is_class())),
            _ => None,
        })
        .collect();
    assert_eq!(enums, [("Color", true), ("E", true), ("Old", false)]);
    // Members without the `;` (syntax: "Members without the semicolon").
    let error = parse_source("enum class E { A, B fun f(): Int = 1 }").expect_err("no ';'");
    assert_eq!(error.code, "E2001");
    assert!(error.message.contains("';'"), "{}", error.message);
}

/// syntax: "Parsing a destructuring lambda" (`data-enum-sealed` D7): a destructuring parameter
/// beside a plain one, its entries kept for the formatter and taken apart first in the body.
#[test]
fn parsing_a_destructuring_lambda() {
    let file = parse(
        "fun f() {\n    xs.forEach { (author, count) -> println(author) }\n    ys.forEachIndexed { i, (k, _) -> println(k) }\n}",
    );
    let Declaration::Function(function) = &file.declarations[0] else {
        panic!("expected a function");
    };
    let Some(FunctionBody::Block(body)) = &function.body else {
        panic!("expected a block body");
    };
    let expressions: Vec<&Expr> = body
        .statements
        .iter()
        .filter_map(|statement| match &statement.kind {
            prism_ast::statement::StatementKind::Expression(expression) => Some(expression),
            _ => None,
        })
        .chain(body.tail.as_deref())
        .collect();
    let closures: Vec<(&Vec<ClosureParameter>, &Block)> = expressions
        .into_iter()
        .filter_map(|expression| match &expression.kind {
            ExprKind::Call { args, .. } => match &args.last()?.value.kind {
                ExprKind::Closure { params, body, .. } => Some((params, body)),
                _ => None,
            },
            _ => None,
        })
        .collect();
    let (first, first_body) = closures[0];
    assert_eq!(first.len(), 1);
    let entries = first[0]
        .destructured
        .as_ref()
        .expect("a destructuring parameter");
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["author", "count"]);
    assert!(matches!(
        &first_body.statements[0].kind,
        prism_ast::statement::StatementKind::Destructure { .. }
    ));
    let (second, _) = closures[1];
    assert_eq!(second.len(), 2);
    assert_eq!(second[0].name, "i");
    let entries = second[1]
        .destructured
        .as_ref()
        .expect("a destructuring parameter");
    assert!(entries[1].is_skipped());
    // The source prints back from the entries.
    assert_eq!(second[1].to_string(), "(k, _)");
}
