//! Scenario coverage for the grammar of `interfaces-and-inheritance` (the `syntax` spec's
//! requirements on interfaces, supertype lists, inheritance modifiers, `super` and object
//! expressions): AST-shape assertions for the scenarios whose THEN is "parses as ...". The
//! accept and reject forms of the same scenarios are fixtures in
//! `prism-cli/tests/fixtures/syntax`.

use prism_ast::*;
use prism_parser::parse_source;

fn parse(src: &str) -> SourceFile {
    parse_source(src).unwrap_or_else(|e| panic!("source must parse: {}\n{}", e, src))
}

#[track_caller]
fn interface_of(src: &str) -> ClassDecl {
    match &parse(src).declarations[..] {
        [Declaration::Class(interface)] if interface.kind.is_interface() => interface.clone(),
        other => panic!("expected one interface, got {:?}", other),
    }
}

#[track_caller]
fn classes_of(src: &str) -> Vec<ClassDecl> {
    parse(src)
        .declarations
        .into_iter()
        .map(|declaration| match declaration {
            Declaration::Class(class) => class,
            other => panic!("expected a class, got {:?}", other),
        })
        .collect()
}

fn type_name(ty: &Type) -> String {
    ty.to_string()
}

fn supertype_shapes(supertypes: &[Supertype]) -> Vec<(String, Option<usize>)> {
    supertypes
        .iter()
        .map(|supertype| {
            (
                type_name(&supertype.ty),
                supertype.arguments.as_ref().map(Vec::len),
            )
        })
        .collect()
}

fn function_named<'a>(members: &'a [ClassMember], name: &str) -> &'a MemberFunction {
    members
        .iter()
        .find_map(|member| match member {
            ClassMember::Function(function) if function.function.name == name => Some(function),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no function {}", name))
}

fn property_named<'a>(members: &'a [ClassMember], name: &str) -> &'a PropertyDecl {
    members
        .iter()
        .find_map(|member| match member {
            ClassMember::Property(property) if property.name == name => Some(property),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no property {}", name))
}

/// syntax: "Parsing an interface".
#[test]
fn parsing_an_interface() {
    let mapper = interface_of(
        "public fun interface Mapper<T> : Named, Source<T> { fun apply(value: T): T; val name: Int; val twice: Int get() = name * 2; private fun helper(): Int = 1 }",
    );
    assert_eq!(mapper.kind, ClassKind::FunInterface);
    assert_eq!(mapper.visibility, Visibility::Public);
    assert_eq!(mapper.name, "Mapper");
    let parameters: Vec<&str> = mapper
        .type_parameters
        .iter()
        .map(|parameter| parameter.name.as_str())
        .collect();
    assert_eq!(parameters, vec!["T"]);
    assert_eq!(
        supertype_shapes(&mapper.supertypes),
        vec![("Named".to_string(), None), ("Source<T>".to_string(), None)]
    );
    let apply = function_named(&mapper.members, "apply");
    assert!(apply.function.body.is_none() && apply.function.library.is_none());
    let name = property_named(&mapper.members, "name");
    assert!(name.getter.is_none() && name.initializer.is_none());
    let twice = property_named(&mapper.members, "twice");
    assert!(twice.getter.is_some());
    let helper = function_named(&mapper.members, "helper");
    assert_eq!(helper.function.visibility, Visibility::Private);
    assert!(helper.function.body.is_some());
}

/// syntax: "The word interface as a name".
#[test]
fn the_word_interface_as_a_name() {
    let file = parse("fun f(interface: Int): Int { val open = interface + 1; return open }");
    assert!(matches!(&file.declarations[..], [Declaration::Function(_)]));
}

/// syntax: "Parsing supertypes".
#[test]
fn parsing_supertypes() {
    let classes = classes_of(
        "class ChatViewModel(private val repository: ChatRepository) : ViewModel(), Listener, Source<Int>\nclass ParseException(message: String, val position: Int) : Exception(message)",
    );
    assert_eq!(
        supertype_shapes(&classes[0].supertypes),
        vec![
            ("ViewModel".to_string(), Some(0)),
            ("Listener".to_string(), None),
            ("Source<Int>".to_string(), None)
        ]
    );
    assert_eq!(
        supertype_shapes(&classes[1].supertypes),
        vec![("Exception".to_string(), Some(1))]
    );
    let argument = &classes[1].supertypes[0].arguments.as_ref().unwrap()[0];
    assert!(matches!(&argument.value.kind, ExprKind::Ident(name) if name == "message"));
}

/// A supertype list continues on the next line after a comma.
#[test]
fn a_supertype_list_over_lines() {
    let classes = classes_of("class A : B(),\n    C,\n    D {\n}");
    assert_eq!(classes[0].supertypes.len(), 3);
    assert!(classes[0].has_body);
}

/// syntax: "Parsing modifiers".
#[test]
fn parsing_modifiers() {
    let classes = classes_of(
        "abstract class Screen(open val id: Int) { protected abstract fun title(): Int; final override fun toString(): String = \"s\"; open var depth: Int = 0 }\nclass Home(override val id: Int) : Screen(id) { override fun title(): Int = 1 }",
    );
    let screen = &classes[0];
    assert!(screen.modifiers.is_abstract && !screen.modifiers.is_open);
    let id = &screen.constructor.as_ref().unwrap().params[0];
    assert!(id.modifiers.is_open && id.property.is_some());
    let title = function_named(&screen.members, "title");
    assert_eq!(title.function.visibility, Visibility::Protected);
    assert!(title.modifiers.is_abstract && title.function.body.is_none());
    let to_string = function_named(&screen.members, "toString");
    assert!(to_string.modifiers.is_final && to_string.modifiers.is_override);
    assert_eq!(
        to_string.modifiers.written().collect::<Vec<_>>(),
        vec!["final", "override"]
    );
    let depth = property_named(&screen.members, "depth");
    assert!(depth.modifiers.is_open && depth.is_var);
    let home = &classes[1];
    let id = &home.constructor.as_ref().unwrap().params[0];
    assert!(id.modifiers.is_override);
    assert!(function_named(&home.members, "title").modifiers.is_override);
}

/// syntax: "A repeated modifier".
#[test]
fn a_repeated_modifier() {
    let error = parse_source("open open class A").expect_err("rejected");
    assert_eq!(error.code, "E2001");
    assert!(
        error.message.contains("'open' is written twice"),
        "{}",
        error.message
    );
}

/// syntax: "Parsing super".
#[test]
fn parsing_super() {
    let classes = classes_of(
        "class A : B(), I { override fun f(): Int = super.f() + super<I>.g(); override var n: Int get() = super.n; set(value) { super.n = value } }",
    );
    let f = function_named(&classes[0].members, "f");
    let Some(FunctionBody::Expr(body)) = &f.function.body else {
        panic!("an expression body");
    };
    let ExprKind::Binary { left, right, .. } = &body.kind else {
        panic!("a sum");
    };
    let callee_target = |call: &Expr| -> ExprKind {
        let ExprKind::Call { callee, .. } = &call.kind else {
            panic!("a call");
        };
        let ExprKind::MemberAccess { target, .. } = &callee.kind else {
            panic!("a member access");
        };
        target.kind.clone()
    };
    assert!(matches!(
        callee_target(left),
        ExprKind::Super { qualifier: None }
    ));
    assert!(matches!(
        callee_target(right),
        ExprKind::Super { qualifier: Some((name, _)) } if name == "I"
    ));
    let n = property_named(&classes[0].members, "n");
    let Some(getter) = &n.getter else {
        panic!("a getter");
    };
    let FunctionBody::Expr(read) = &getter.body else {
        panic!("an expression getter");
    };
    assert!(matches!(
        &read.kind,
        ExprKind::MemberAccess { target, member, .. }
            if member == "n" && matches!(target.kind, ExprKind::Super { .. })
    ));
}

/// `super` is a name outside a class body.
#[test]
fn super_outside_a_class_is_a_name() {
    let file = parse("fun f(super: Int): Int = super + 1");
    assert!(matches!(&file.declarations[..], [Declaration::Function(_)]));
}

/// syntax: "Parsing an object expression".
#[test]
fn parsing_an_object_expression() {
    let file = parse(
        "fun main() { val l = object : Listener, Base(1) { val seen: Int = 0; override fun onEvent(id: Int): Int = id }; val o = object { val x: Int = 1 } }",
    );
    let [Declaration::Function(main)] = &file.declarations[..] else {
        panic!("one function");
    };
    let Some(FunctionBody::Block(block)) = &main.body else {
        panic!("a block body");
    };
    let objects: Vec<&ObjectExpr> = block
        .statements
        .iter()
        .filter_map(|statement| match &statement.kind {
            StatementKind::Local { initializer, .. } => match &initializer.kind {
                ExprKind::Object(object) => Some(object.as_ref()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(objects.len(), 2);
    assert_eq!(
        supertype_shapes(&objects[0].supertypes),
        vec![
            ("Listener".to_string(), None),
            ("Base".to_string(), Some(1))
        ]
    );
    assert_eq!(objects[0].members.len(), 2);
    assert!(objects[1].supertypes.is_empty());
    assert_eq!(objects[1].members.len(), 1);
}

/// syntax: "The word object as a name".
#[test]
fn the_word_object_as_a_name() {
    parse("fun f(object: Int): Int = object + 1");
    let file = parse("object Registry { }");
    let Declaration::Class(object) = &file.declarations[0] else {
        panic!("an object declaration");
    };
    assert_eq!(object.object, Some(prism_ast::ObjectKind::Object));
    assert_eq!(object.name, "Registry");
}

/// syntax: "Parsing objects".
#[test]
fn parsing_objects() {
    let file = parse("object Registry { val items: Int = 0 }");
    let Declaration::Class(registry) = &file.declarations[0] else {
        panic!("an object");
    };
    assert!(registry.is_object() && registry.members.len() == 1);
    // Its hidden instance follows it.
    assert!(file.declarations[1].is_generated());
    let file = parse("data object Loading : FeedUiState");
    let Declaration::Class(loading) = &file.declarations[0] else {
        panic!("a data object");
    };
    assert!(loading.is_object() && loading.modifiers.is_data);
    assert_eq!(loading.supertypes.len(), 1);
    let file =
        parse("class Todo { companion object Factory : Maker { fun create(): Todo = Todo() } }");
    let Declaration::Class(todo) = &file.declarations[0] else {
        panic!("a class");
    };
    let Some(ClassMember::Class(factory)) = todo.members.first() else {
        panic!("a companion");
    };
    assert!(factory.is_companion());
    assert_eq!(factory.qualified_name, "Todo.Factory");
    parse("fun f(companion: Int): Int = companion");
    let file = parse("class C { companion object { } }");
    let Declaration::Class(class) = &file.declarations[0] else {
        panic!("a class");
    };
    let Some(ClassMember::Class(companion)) = class.members.first() else {
        panic!("a companion");
    };
    assert_eq!(companion.name, "Companion");
}

/// syntax: "Parsing conditions".
#[test]
fn parsing_conditions() {
    let file = parse(
        "fun f(x: Any): Int = when (x) { is Circle, is Square -> 1; !is Shape -> 2; in odd -> 3; !in 0..9 -> 4; is Success if x.ok -> 5; else -> 6 }",
    );
    let [Declaration::Function(f)] = &file.declarations[..] else {
        panic!("one function");
    };
    let Some(FunctionBody::Expr(body)) = &f.body else {
        panic!("an expression body");
    };
    let ExprKind::When { branches, .. } = &body.kind else {
        panic!("a when");
    };
    let kinds: Vec<Vec<&PatternKind>> = branches
        .iter()
        .map(|branch| {
            branch
                .patterns
                .iter()
                .filter_map(|pattern| match pattern {
                    WhenPattern::Pattern(pattern) => Some(&pattern.kind),
                    WhenPattern::Else => None,
                })
                .collect()
        })
        .collect();
    assert!(matches!(
        kinds[0][..],
        [
            PatternKind::IsType { negated: false, .. },
            PatternKind::IsType { negated: false, .. }
        ]
    ));
    assert!(matches!(
        kinds[1][..],
        [PatternKind::IsType { negated: true, .. }]
    ));
    assert!(matches!(
        kinds[2][..],
        [PatternKind::In { negated: false, .. }]
    ));
    assert!(matches!(
        kinds[3][..],
        [PatternKind::In { negated: true, .. }]
    ));
    assert!(matches!(
        kinds[4][..],
        [PatternKind::IsType { negated: false, .. }]
    ));
    assert!(branches[4].guard.is_some());
    // Without a subject, a condition tests nothing.
    let error = parse_source("fun f(x: Any): Int = when { is Circle -> 1; else -> 0 }")
        .expect_err("a type test needs a subject");
    assert_eq!(error.code, "E2001");
}

/// syntax: "Parsing a SAM constructor".
#[test]
fn parsing_a_sam_constructor() {
    let file = parse("fun main() { val t = Transform { it + 1 }; val u = Transform(f) }");
    let [Declaration::Function(main)] = &file.declarations[..] else {
        panic!("one function");
    };
    let Some(FunctionBody::Block(block)) = &main.body else {
        panic!("a block body");
    };
    let calls: Vec<(bool, usize)> = block
        .statements
        .iter()
        .filter_map(|statement| match &statement.kind {
            StatementKind::Local { initializer, .. } => match &initializer.kind {
                ExprKind::Call { args, .. } => Some((
                    args.first().is_some_and(|arg| arg.is_trailing_lambda),
                    args.len(),
                )),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(calls, vec![(true, 1), (false, 1)]);
}

/// syntax: "Forms that are supported now".
#[test]
fn forms_that_are_supported_now() {
    for source in [
        "class Vm : ViewModel()",
        "open class A",
        "class B : A() { override fun toString(): String = \"b\" }",
        "abstract class S { protected abstract fun f(): Int }",
        "sealed interface Expr",
        "sealed class Shape { class Dot : Shape() }",
        "class C { companion object { } }",
        "object Registry",
        "interface Counter { class Inner }",
    ] {
        parse(source);
    }
}

/// An interface rejects the members a class has and an interface does not.
#[test]
fn an_interface_has_no_state_members() {
    for (source, message) in [
        ("interface Counter { init { } }", "no 'init' block"),
        ("interface Counter { constructor() }", "no constructor"),
        ("open interface Counter", "always open"),
    ] {
        let error = parse_source(source).expect_err(source);
        assert_eq!(error.code, "E2001", "{}", source);
        assert!(
            error.message.contains(message),
            "{}: {}",
            source,
            error.message
        );
    }
}
