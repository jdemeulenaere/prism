//! Scenario coverage for `openspec/specs/syntax`: AST-shape assertions for the scenarios whose
//! THEN is "parses into ...". The accept/reject forms of the same scenarios are fixtures in
//! `prism-cli/tests/fixtures/syntax`.

use prism_ast::*;
use prism_parser::parse_source;

fn parse(src: &str) -> SourceFile {
    parse_source(src).unwrap_or_else(|e| panic!("source must parse: {}\n{}", e, src))
}

/// The body expression of the only function in `src`.
fn expr_body(src: &str) -> Expr {
    let file = parse(src);
    match &file.declarations[0] {
        Declaration::Function(f) => match f.body.as_ref().expect("function has a body") {
            FunctionBody::Expr(e) => e.clone(),
            FunctionBody::Block(_) => panic!("expected an expression body"),
        },
        other => panic!("expected a function, got {:?}", other),
    }
}

/// The block body of the only function in `src`.
fn block_body(src: &str) -> Block {
    let file = parse(src);
    match &file.declarations[0] {
        Declaration::Function(f) => match f.body.as_ref().expect("function has a body") {
            FunctionBody::Block(b) => b.clone(),
            FunctionBody::Expr(_) => panic!("expected a block body"),
        },
        other => panic!("expected a function, got {:?}", other),
    }
}

/// A block's items in source order as statements, the tail last.
fn items(b: &Block) -> Vec<Statement> {
    let mut items = b.statements.clone();
    if let Some(tail) = &b.tail {
        items.push(Statement::new(
            StatementKind::Expression((**tail).clone()),
            tail.span,
        ));
    }
    items
}

/// The items of the only function's block body in `src`, the tail last.
fn block_stmts(src: &str) -> Vec<Statement> {
    items(&block_body(src))
}

/// The expression of an expression statement.
#[track_caller]
fn expr_of(item: &Statement) -> &Expr {
    match &item.kind {
        StatementKind::Expression(e) => e,
        other => panic!("expected an expression statement, got {:?}", other),
    }
}

fn int(e: &Expr) -> i64 {
    match &e.kind {
        ExprKind::Literal(Literal::Int(n)) => *n,
        other => panic!("expected an Int literal, got {:?}", other),
    }
}

fn ident(e: &Expr) -> &str {
    match &e.kind {
        ExprKind::Ident(name) => name,
        other => panic!("expected an identifier, got {:?}", other),
    }
}

// --- Default Private Visibility and Export Modifiers

#[test]
fn declarations_without_a_modifier_are_private_for_every_kind() {
    let file = parse("fun f(): Int = 1\nstruct S { val a: Int }\nenum E { A }\nval v: Int = 1\n");
    let visibilities: Vec<_> = file.declarations.iter().map(|d| d.visibility()).collect();
    assert_eq!(visibilities, vec![Visibility::Private; 4]);
}

#[test]
fn package_and_public_modifiers_apply_to_every_kind() {
    let file = parse(
        "package fun f(): Int = 1\npackage struct S { val a: Int }\npackage enum E { A }\n\
         public fun g(): Int = 1\npublic struct T { val a: Int }\npublic enum F { A }\n",
    );
    let visibilities: Vec<_> = file.declarations.iter().map(|d| d.visibility()).collect();
    assert_eq!(
        visibilities,
        vec![
            Visibility::Package,
            Visibility::Package,
            Visibility::Package,
            Visibility::Public,
            Visibility::Public,
            Visibility::Public,
        ]
    );
}

// --- Value Structs and Algebraic Enums

#[test]
fn value_struct_has_by_value_fields_in_both_layouts() {
    for src in [
        "struct Point { val x: Double, val y: Double }\n",
        "struct Point {\n    val x: Double\n    val y: Double\n}\n",
    ] {
        let file = parse(src);
        let Declaration::Struct(s) = &file.declarations[0] else {
            panic!("expected a struct");
        };
        assert_eq!(s.name, "Point");
        let fields: Vec<_> = s
            .fields
            .iter()
            .map(|f| (f.name.as_str(), f.is_var, f.ty.to_string()))
            .collect();
        assert_eq!(
            fields,
            vec![
                ("x", false, "Double".to_string()),
                ("y", false, "Double".to_string())
            ],
            "{}",
            src
        );
    }
}

#[test]
fn recursive_enum_variants_carry_heap_payloads_in_both_layouts() {
    for src in [
        "enum Expr { Literal(Int), Add(Heap<Expr>, Heap<Expr>) }\n",
        "enum Expr {\n    Literal(Int)\n    Add(Heap<Expr>, Heap<Expr>)\n}\n",
    ] {
        let file = parse(src);
        let Declaration::Enum(e) = &file.declarations[0] else {
            panic!("expected an enum");
        };
        assert_eq!(e.name, "Expr");
        assert_eq!(e.variants.len(), 2);
        assert_eq!(e.variants[0].fields[0].to_string(), "Int");
        let add: Vec<_> = e.variants[1].fields.iter().map(|t| t.to_string()).collect();
        assert_eq!(add, vec!["Heap<Expr>", "Heap<Expr>"], "{}", src);
    }
}

// --- Expression-Oriented Control Flow

#[test]
fn if_else_assigned_to_a_variable_parses_condition_and_both_branches() {
    let stmts = block_stmts("fun f(condition: Bool): Int {\n    val result = if (condition) 10 else 20\n    return result\n}\n");
    let StatementKind::Local {
        name, initializer, ..
    } = &stmts[0].kind
    else {
        panic!("expected a local variable");
    };
    assert_eq!(name, "result");
    let ExprKind::If {
        cond,
        then_branch,
        else_branch,
    } = &initializer.kind
    else {
        panic!("expected an if expression, got {:?}", initializer.kind);
    };
    assert_eq!(ident(cond), "condition");
    assert_eq!(int(then_branch), 10);
    assert_eq!(int(else_branch.as_ref().expect("else branch")), 20);
}

#[test]
fn when_branches_parse_into_value_list_range_and_else_patterns_in_source_order() {
    let body = expr_body(
        "fun f(x: Int): String = when (x) { 0 -> \"zero\", 1, 2, 3 -> \"few\", in 4..10 -> \"small\", else -> \"large\" }\n",
    );
    let ExprKind::When {
        target, branches, ..
    } = &body.kind
    else {
        panic!("expected a when expression");
    };
    assert_eq!(ident(target.as_ref().expect("subject")), "x");
    assert_eq!(branches.len(), 4);

    let [zero, few, small, large] = &branches[..] else {
        panic!("expected four branches");
    };
    assert!(
        matches!(&zero.patterns[..], [WhenPattern::Pattern(Pattern { kind: PatternKind::Value(e), .. })] if int(e) == 0)
    );
    let few_values: Vec<_> = few
        .patterns
        .iter()
        .map(|p| match p {
            WhenPattern::Pattern(Pattern {
                kind: PatternKind::Value(e),
                ..
            }) => int(e),
            other => panic!("expected a value pattern, got {:?}", other),
        })
        .collect();
    assert_eq!(few_values, vec![1, 2, 3]);
    match &small.patterns[..] {
        [WhenPattern::Pattern(Pattern {
            kind:
                PatternKind::InRange {
                    start,
                    end,
                    end_inclusive: true,
                },
            ..
        })] => assert_eq!((int(start), int(end)), (4, 10)),
        other => panic!("expected a range pattern, got {:?}", other),
    }
    assert!(matches!(&large.patterns[..], [WhenPattern::Else]));

    let bodies: Vec<_> = branches
        .iter()
        .map(|b| match &b.body.kind {
            ExprKind::Literal(Literal::String(s)) => s.clone(),
            other => panic!("expected a string body, got {:?}", other),
        })
        .collect();
    assert_eq!(bodies, vec!["zero", "few", "small", "large"]);
}

// --- Null Safety

#[test]
fn safe_navigation_and_elvis_parse_to_their_own_nodes() {
    let body = expr_body("fun f(name: Name?): Int = name?.length ?: 0\n");
    let ExprKind::Binary { op, left, right } = &body.kind else {
        panic!("expected a binary expression, got {:?}", body.kind);
    };
    assert_eq!(*op, BinaryOp::Elvis);
    match &left.kind {
        ExprKind::MemberAccess {
            target,
            member,
            is_safe_nav,
        } => {
            assert!(*is_safe_nav, "`?.` is safe navigation");
            assert_eq!((ident(target), member.as_str()), ("name", "length"));
        }
        other => panic!("expected a member access, got {:?}", other),
    }
    assert_eq!(int(right), 0);
}

#[test]
fn plain_member_access_is_not_safe_navigation() {
    let body = expr_body("fun f(name: Name): Int = name.length\n");
    assert!(matches!(
        &body.kind,
        ExprKind::MemberAccess {
            is_safe_nav: false,
            ..
        }
    ));
}

// --- Variable Bindings

#[test]
fn val_and_var_declarations_and_reassignment_parse() {
    let stmts = block_stmts("fun f() {\n    val a = 10\n    var b = 10\n    b = 20\n}\n");
    assert!(
        matches!(&stmts[0].kind, StatementKind::Local { is_var: false, name, .. } if name == "a")
    );
    assert!(
        matches!(&stmts[1].kind, StatementKind::Local { is_var: true, name, .. } if name == "b")
    );
    match &stmts[2].kind {
        StatementKind::Assign { target, value } => {
            assert_eq!(ident(target), "b");
            assert_eq!(int(value), 20);
        }
        other => panic!("expected an assignment, got {:?}", other),
    }
}

// --- Mandatory Parentheses on Control Flow Conditions

#[test]
fn parenthesised_if_parses_condition_and_then_block() {
    let stmts = block_stmts("fun f(isValid: Bool) {\n    if (isValid) { doWork() }\n}\n");
    let ExprKind::If {
        cond,
        then_branch,
        else_branch,
    } = &expr_of(&stmts[0]).kind
    else {
        panic!("expected an if, got {:?}", stmts[0].kind);
    };
    assert_eq!(ident(cond), "isValid");
    assert!(else_branch.is_none());
    match &then_branch.kind {
        ExprKind::Block(b) => {
            assert_eq!(items(b).len(), 1);
            assert!(
                matches!(&expr_of(&items(b)[0]).kind, ExprKind::Call { callee, .. } if ident(callee) == "doWork")
            );
        }
        other => panic!("expected a block then-branch, got {:?}", other),
    }
}

#[test]
fn parenthesised_when_subject_and_branches_parse() {
    let body =
        expr_body("fun f(status: Int): String = when (status) { 0 -> \"ok\", else -> \"fail\" }\n");
    let ExprKind::When {
        target, branches, ..
    } = &body.kind
    else {
        panic!("expected a when");
    };
    assert_eq!(ident(target.as_ref().expect("subject")), "status");
    assert_eq!(branches.len(), 2);
    assert!(
        matches!(&branches[0].patterns[..], [WhenPattern::Pattern(Pattern { kind: PatternKind::Value(e), .. })] if int(e) == 0)
    );
    assert!(matches!(&branches[1].patterns[..], [WhenPattern::Else]));
}

#[test]
fn subjectless_when_has_no_target_and_condition_patterns() {
    let body = expr_body("fun f(n: Int): Int = when { n < 0 -> 0 - 1, n == 0 -> 0, else -> 1 }\n");
    let ExprKind::When {
        target, branches, ..
    } = &body.kind
    else {
        panic!("expected a when");
    };
    assert!(target.is_none());
    assert_eq!(branches.len(), 3);
    assert!(matches!(
        &branches[0].patterns[..],
        [WhenPattern::Pattern(Pattern { kind: PatternKind::Value(e), .. })] if matches!(e.kind, ExprKind::Binary { op: BinaryOp::Lt, .. })
    ));
}

// --- Precedence

#[test]
fn comparison_is_the_outermost_operator_over_arithmetic() {
    let body = expr_body("fun f(a: Int, b: Int, c: Int, d: Int): Bool = a + b * c > d\n");
    // ((a + (b * c)) > d)
    let ExprKind::Binary { op, left, right } = &body.kind else {
        panic!("expected a comparison");
    };
    assert_eq!(*op, BinaryOp::Gt);
    assert_eq!(ident(right), "d");
    let ExprKind::Binary {
        op,
        left: a,
        right: product,
    } = &left.kind
    else {
        panic!("expected a sum");
    };
    assert_eq!(*op, BinaryOp::Add);
    assert_eq!(ident(a), "a");
    let ExprKind::Binary {
        op,
        left: b,
        right: c,
    } = &product.kind
    else {
        panic!("expected a product");
    };
    assert_eq!(*op, BinaryOp::Mul);
    assert_eq!((ident(b), ident(c)), ("b", "c"));
}

#[test]
fn elvis_groups_around_its_operands_exactly_as_specified() {
    // (age ?: 0) >= 18
    let cmp = expr_body("fun f(age: Int?): Bool = age ?: 0 >= 18\n");
    let ExprKind::Binary { op, left, right } = &cmp.kind else {
        panic!("expected a comparison");
    };
    assert_eq!(*op, BinaryOp::GtEq);
    assert_eq!(int(right), 18);
    let ExprKind::Binary {
        op,
        left: age,
        right: zero,
    } = &left.kind
    else {
        panic!("expected an elvis");
    };
    assert_eq!(*op, BinaryOp::Elvis);
    assert_eq!((ident(age), int(zero)), ("age", 0));

    // base ?: (offset + 10)
    let sum = expr_body("fun f(base: Int?, offset: Int): Int = base ?: offset + 10\n");
    let ExprKind::Binary { op, left, right } = &sum.kind else {
        panic!("expected an elvis");
    };
    assert_eq!(*op, BinaryOp::Elvis);
    assert_eq!(ident(left), "base");
    let ExprKind::Binary {
        op,
        left: offset,
        right: ten,
    } = &right.kind
    else {
        panic!("expected a sum");
    };
    assert_eq!(*op, BinaryOp::Add);
    assert_eq!((ident(offset), int(ten)), ("offset", 10));
}

// --- Blocks Hold Statements and an Optional Tail

#[test]
fn block_ending_in_an_expression_has_that_tail() {
    let body = block_body("fun f(): Int { val a = 1; a + 1 }");
    assert_eq!(body.statements.len(), 1);
    assert!(matches!(&body.statements[0].kind, StatementKind::Local { name, .. } if name == "a"));
    assert_eq!(body.tail.expect("tail").to_string(), "(a + 1)");
}

#[test]
fn block_ending_in_an_assignment_has_no_tail() {
    let body = block_body("fun f() { var x = 0; x = 1 }");
    assert_eq!(body.statements.len(), 2);
    assert!(matches!(
        &body.statements[1].kind,
        StatementKind::Assign { .. }
    ));
    assert!(body.tail.is_none());
}

#[test]
fn trailing_semicolon_keeps_the_tail() {
    let body = block_body("fun f(): Int { 1; }");
    assert!(body.statements.is_empty());
    assert_eq!(int(&body.tail.expect("tail")), 1);
}

// --- Assignment Is a Statement

#[test]
fn assignments_as_unbraced_branch_bodies_are_blocks_without_tail() {
    let stmts = block_stmts(
        "fun f(c: Bool, n: Int) {\n    if (c) x = 1 else x = 2\n    when (n) { 0 -> x = 3, else -> x = 4 }\n}\n",
    );
    let assignment_block = |e: &Expr| match &e.kind {
        ExprKind::Block(b) => {
            b.tail.is_none()
                && b.statements.len() == 1
                && matches!(b.statements[0].kind, StatementKind::Assign { .. })
        }
        _ => false,
    };
    let ExprKind::If {
        then_branch,
        else_branch,
        ..
    } = &expr_of(&stmts[0]).kind
    else {
        panic!("expected an if, got {:?}", stmts[0].kind);
    };
    assert!(assignment_block(then_branch));
    assert!(assignment_block(else_branch.as_ref().expect("else branch")));
    let ExprKind::When { branches, .. } = &expr_of(&stmts[1]).kind else {
        panic!("expected a when, got {:?}", stmts[1].kind);
    };
    assert!(branches.iter().all(|b| assignment_block(&b.body)));
}

#[test]
fn parenthesized_assignment_as_a_value_rejected() {
    for src in [
        "fun f() { var x = 0; val y = (x = 1) }",
        "fun f() { var x = 0; g((x = 1)) }",
        "fun f() = x = 1",
    ] {
        let err = parse_source(src).expect_err(src);
        assert_eq!(err.code, "E2001", "{}", src);
        assert!(err.message.contains("assignment is a statement"), "{}", err);
    }
    let file = parse("fun f() { g(x = 1) }");
    assert_eq!(file.declarations.len(), 1);
}

// --- Half-Open Range Operator

#[test]
fn half_open_range_precedence() {
    assert_eq!(
        expr_body("fun f(n: Int) = 0..<n - 1").to_string(),
        "(0 ..< (n - 1))"
    );
}

#[test]
fn half_open_range_in_a_when_pattern() {
    let ExprKind::When { branches, .. } =
        expr_body("fun f(x: Int) = when (x) { in 0..<10 -> \"small\", else -> \"large\" }").kind
    else {
        panic!("expected a when");
    };
    match branches[0].patterns.as_slice() {
        [WhenPattern::Pattern(Pattern {
            kind:
                PatternKind::InRange {
                    start,
                    end,
                    end_inclusive: false,
                },
            ..
        })] => assert_eq!((int(start), int(end)), (0, 10)),
        other => panic!("expected a half-open range pattern, got {:?}", other),
    }
}

#[test]
fn newline_before_half_open_range_ends_the_expression() {
    let err = parse_source("fun f() {\n    val r = 0\n    ..<10\n}")
        .expect_err("..< starts no statement");
    assert_eq!(err.code, "E2001");
}

// --- Loops (`loops` spec): AST shapes

#[test]
fn while_do_and_for_loops_are_statements() {
    let body = block_body(
        "fun f(n: Int) {\n    while (n > 0) { g() }\n    do { val x = 1 } while (x > 0)\n    for (i in 0..<n) g(i)\n}\n",
    );
    assert!(body.tail.is_none(), "a block ending in a loop has no tail");
    assert_eq!(body.statements.len(), 3);
    match &body.statements[0].kind {
        StatementKind::While { condition, body } => {
            assert_eq!(condition.to_string(), "(n > 0)");
            assert!(body.tail.is_some());
        }
        other => panic!("expected a while loop, got {:?}", other),
    }
    match &body.statements[1].kind {
        StatementKind::DoWhile { body, condition } => {
            assert!(matches!(
                body.statements[0].kind,
                StatementKind::Local { .. }
            ));
            assert_eq!(condition.to_string(), "(x > 0)");
        }
        other => panic!("expected a do-while loop, got {:?}", other),
    }
    match &body.statements[2].kind {
        StatementKind::For {
            variable,
            iterable,
            body,
            ..
        } => {
            assert_eq!(variable, "i");
            assert_eq!(iterable.to_string(), "(0 ..< n)");
            // An unbraced expression body is the block's tail.
            assert!(body.statements.is_empty());
            assert_eq!(body.tail.as_ref().expect("tail").to_string(), "g(i)");
        }
        other => panic!("expected a for loop, got {:?}", other),
    }
}

#[test]
fn unbraced_assignment_loop_body_is_a_statement() {
    let body = block_body("fun f(n: Int) { var i = 0; while (i < n) i = i + 1 }");
    let StatementKind::While { body, .. } = &body.statements[1].kind else {
        panic!("expected a while loop");
    };
    assert!(body.tail.is_none());
    assert!(matches!(
        body.statements[0].kind,
        StatementKind::Assign { .. }
    ));
}

#[test]
fn do_loop_body_must_be_braced() {
    let err = parse_source("fun f(c: Bool) { do c = false while (c) }").expect_err("unbraced do");
    assert_eq!(err.code, "E2001");
    assert!(err.message.contains("must be braced"), "{}", err);
}

#[test]
fn break_and_continue_are_expressions() {
    let body = block_body(
        "fun f(xs: Int?) {\n    while (true) {\n        val x = xs ?: break\n        if (x > 0) continue\n    }\n}\n",
    );
    let StatementKind::While { body, .. } = &body.statements[0].kind else {
        panic!("expected a while loop");
    };
    let StatementKind::Local { initializer, .. } = &body.statements[0].kind else {
        panic!("expected a declaration");
    };
    assert_eq!(initializer.to_string(), "(xs ?: break)");
    let ExprKind::If { then_branch, .. } = &body.tail.as_ref().expect("tail").kind else {
        panic!("expected an if");
    };
    assert!(matches!(then_branch.kind, ExprKind::Continue));
}

fn markers(src: &str) -> Vec<Option<TypeMarker>> {
    parse(src)
        .declarations
        .iter()
        .map(|d| match d {
            Declaration::Struct(s) => s.marker,
            Declaration::Enum(e) => e.marker,
            _ => panic!("expected a struct or enum"),
        })
        .collect()
}

#[test]
fn markers_on_a_block_struct_and_an_enum() {
    assert_eq!(
        markers(
            "struct Point : Copy { val x: Int, val y: Int }\nstruct User : Clone { val name: String }\nenum Color : Copy { Red, Green }\n"
        ),
        vec![
            Some(TypeMarker::Copy),
            Some(TypeMarker::Clone),
            Some(TypeMarker::Copy)
        ]
    );
}

#[test]
fn marker_after_type_parameters_and_a_shorthand_parameter_list() {
    let file =
        parse("struct Tagged<T> : Copy { val id: Int }\nstruct Name(val v: String) : Clone\n");
    let Declaration::Struct(tagged) = &file.declarations[0] else {
        panic!("expected a struct");
    };
    let names: Vec<&str> = tagged
        .type_parameters
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, vec!["T"]);
    assert_eq!(tagged.marker, Some(TypeMarker::Copy));
    let Declaration::Struct(name) = &file.declarations[1] else {
        panic!("expected a struct");
    };
    assert_eq!(name.fields.len(), 1);
    assert_eq!(name.marker, Some(TypeMarker::Clone));
}

#[test]
fn declaration_without_a_marker() {
    assert_eq!(markers("struct Point { val x: Int }"), vec![None]);
}

#[test]
fn other_names_after_the_colon_rejected() {
    for src in [
        "struct P : Eq { val x: Int }",
        "struct P : Copy, Clone { val x: Int }",
        "struct P : Copy, Copy { val x: Int }",
        "struct P : { val x: Int }",
    ] {
        let err = parse_source(src).expect_err(src);
        assert_eq!(err.code, "E2001", "{}", src);
        assert!(
            err.message.contains("Exactly one of 'Copy' or 'Clone'"),
            "{}",
            err
        );
    }
}

#[test]
fn marker_in_the_wrong_place_rejected() {
    for src in [
        "struct P : Copy <T> { val x: T }",
        "struct Id : Copy (val v: Int)",
    ] {
        assert_eq!(parse_source(src).expect_err(src).code, "E2001", "{}", src);
    }
}

#[test]
fn marker_names_remain_identifiers() {
    let file =
        parse("fun f(Copy: Int, Clone: Int): Int = Copy + Clone\nstruct Clone { val x: Int }\n");
    assert_eq!(file.declarations.len(), 2);
}

// --- Writing Through a Reference

/// The number of `*` around an assignment target, and the operand under them.
fn deref_target(target: &Expr) -> (usize, &Expr) {
    let mut depth = 0;
    let mut expr = target;
    while let ExprKind::Unary {
        op: UnaryOp::Deref,
        expr: inner,
    } = &expr.kind
    {
        depth += 1;
        expr = inner;
    }
    (depth, expr)
}

#[track_caller]
fn assign_parts(item: &Statement) -> (&Expr, &Expr) {
    match &item.kind {
        StatementKind::Assign { target, value } => (target, value),
        other => panic!("expected an assignment, got {:?}", other),
    }
}

#[test]
fn write_through_statement() {
    let stmts =
        block_stmts("fun f() {\n    *r = 5\n    **rr = 0\n    *pick(&mut a, &mut b) = 1\n}\n");
    let (target, value) = assign_parts(&stmts[0]);
    let (depth, operand) = deref_target(target);
    assert_eq!((depth, ident(operand), int(value)), (1, "r", 5));
    let (depth, operand) = deref_target(assign_parts(&stmts[1]).0);
    assert_eq!((depth, ident(operand)), (2, "rr"));
    let (depth, operand) = deref_target(assign_parts(&stmts[2]).0);
    assert_eq!(depth, 1);
    assert!(
        matches!(operand.kind, ExprKind::Call { .. }),
        "{:?}",
        operand
    );
}

#[test]
fn postfix_binds_tighter_than_prefix_star() {
    let stmts = block_stmts("fun f() {\n    *r.x = 1\n}\n");
    let (depth, operand) = deref_target(assign_parts(&stmts[0]).0);
    assert_eq!(depth, 1);
    let ExprKind::MemberAccess { target, member, .. } = &operand.kind else {
        panic!("expected '*' around 'r.x', got {:?}", operand);
    };
    assert_eq!((ident(target), member.as_str()), ("r", "x"));
}

#[test]
fn prefix_star_is_not_a_binary_operator_after_a_newline() {
    let stmts = block_stmts("fun f() {\n    val a = b\n    *r = 5\n}\n");
    assert_eq!(stmts.len(), 2);
    let StatementKind::Local { initializer, .. } = &stmts[0].kind else {
        panic!("expected a local, got {:?}", stmts[0].kind);
    };
    assert_eq!(ident(initializer), "b");
    assert_eq!(deref_target(assign_parts(&stmts[1]).0).0, 1);
}

#[test]
fn write_through_in_an_unbraced_branch_or_loop_body() {
    let stmts = block_stmts(
        "fun f(c: Bool, n: Int) {\n    if (c) *r = 1 else *r = 2\n    when (n) { 0 -> *r = 1, else -> {} }\n    while (c) *r = 0\n}\n",
    );
    let write = |e: &Expr| match &e.kind {
        ExprKind::Block(b) => {
            b.statements.len() == 1 && deref_target(assign_parts(&b.statements[0]).0).0 == 1
        }
        _ => false,
    };
    let ExprKind::If {
        then_branch,
        else_branch,
        ..
    } = &expr_of(&stmts[0]).kind
    else {
        panic!("expected an if, got {:?}", stmts[0].kind);
    };
    assert!(write(then_branch));
    assert!(write(else_branch.as_ref().expect("else branch")));
    let ExprKind::When { branches, .. } = &expr_of(&stmts[1]).kind else {
        panic!("expected a when, got {:?}", stmts[1].kind);
    };
    assert!(write(&branches[0].body));
    let StatementKind::While { body, .. } = &stmts[2].kind else {
        panic!("expected a while, got {:?}", stmts[2].kind);
    };
    assert_eq!(deref_target(assign_parts(&body.statements[0]).0).0, 1);
}

#[test]
fn prefix_star_outside_an_assignment_target_rejected() {
    for (src, column) in [
        ("fun f() { val x = *r }", 19),
        ("fun f() { g((*r)) }", 14),
        ("fun f() { return *r }", 18),
        ("fun f() { (*r).x = 1 }", 12),
        ("fun f() { *r }", 11),
        ("fun f() { *r == 1 }", 11),
    ] {
        let err = parse_source(src).expect_err(src);
        assert_eq!(err.code, "E2001", "{}", src);
        assert!(
            err.message.contains("only allowed on the left of '='")
                && err
                    .message
                    .contains("reads through references are implicit"),
            "{}: {}",
            src,
            err
        );
        assert_eq!(err.span.column, column, "{}", src);
    }
}

#[test]
fn multiplication_unchanged() {
    for src in [
        "fun f(a: Int, b: Int) = a * b",
        "fun f(a: Int, b: Int) = a *b",
    ] {
        let ExprKind::Binary { op, .. } = expr_body(src).kind else {
            panic!("expected a multiplication: {}", src);
        };
        assert_eq!(op, BinaryOp::Mul, "{}", src);
    }
}

#[test]
fn deeply_nested_write_through_rejected() {
    let src = format!("fun f() {{ {}r = 1 }}", "*".repeat(100_000));
    assert_eq!(parse_source(&src).expect_err("too deep").code, "E2002");
}

// --- Extension Function Declarations, Receiver Mode Modifiers and the this Expression

/// The functions declared in `src`, in order.
fn functions(src: &str) -> Vec<FunctionDecl> {
    parse(src)
        .declarations
        .into_iter()
        .filter_map(|d| match d {
            Declaration::Function(f) => Some(f),
            _ => None,
        })
        .collect()
}

/// The receiver type name and mode of extension `f`.
#[track_caller]
fn receiver_of(f: &FunctionDecl) -> (String, ReceiverMode) {
    let receiver = f.receiver.as_ref().expect("an extension has a receiver");
    (receiver.ty.to_string(), receiver.mode)
}

#[test]
fn extension_declarations() {
    let fns = functions(
        "fun User.greet(): String = \"Hi \" + name\npublic fun Int.squared(): Int = this * this\npublic compose fun User.Avatar(): Unit { }\n",
    );
    let shapes: Vec<(&str, (String, ReceiverMode))> = fns
        .iter()
        .map(|f| (f.name.as_str(), receiver_of(f)))
        .collect();
    assert_eq!(
        shapes,
        vec![
            ("greet", ("User".to_string(), ReceiverMode::Shared)),
            ("squared", ("Int".to_string(), ReceiverMode::Shared)),
            ("Avatar", ("User".to_string(), ReceiverMode::Shared)),
        ]
    );
    assert!(fns[2].is_compose && fns[2].visibility == Visibility::Public);
    assert!(functions("fun greet(): String = \"x\"")[0]
        .receiver
        .is_none());
}

#[test]
fn unsupported_receivers_rejected() {
    for (src, expected) in [
        (
            "fun Heap<User>.size(): Int = 0",
            "calls look through 'Heap'",
        ),
        ("fun <T> T.also(): T = this", "bare type parameter"),
        ("fun User?.greet(): String = \"x\"", "call it with '?.'"),
        ("fun &User.greet(): String = \"x\"", "receiver mode"),
        ("fun &mut User.rename() { }", "receiver mode"),
        ("fun (User).greet() { }", "single type name"),
        ("fun models.User.greet(): String = \"x\"", "not qualified"),
    ] {
        let err = parse_source(src).expect_err(src);
        assert_eq!(err.code, "E2001", "{}", src);
        assert!(err.message.contains(expected), "{}: {}", src, err);
    }
}

#[test]
fn mutating_and_consuming_extensions() {
    let fns = functions(
        "mut fun User.rename(n: String) { name = n }\npublic consuming fun User.toAccount(): Account = Account(this)\npackage compose mut fun Counter.Increment(): Unit { }\n",
    );
    let modes: Vec<ReceiverMode> = fns.iter().map(|f| receiver_of(f).1).collect();
    assert_eq!(
        modes,
        vec![
            ReceiverMode::Mutable,
            ReceiverMode::Consuming,
            ReceiverMode::Mutable
        ]
    );
    assert_eq!(fns[1].visibility, Visibility::Public);
    assert!(fns[2].is_compose && fns[2].visibility == Visibility::Package);
    // `package consuming fun` at the top of a file is a visibility, not a package declaration.
    let file = parse("package consuming fun User.take(): User = this\n");
    assert!(file.package.is_none());
    assert_eq!(
        receiver_of(&functions("package consuming fun User.take(): User = this")[0]).1,
        ReceiverMode::Consuming
    );
}

#[test]
fn receiver_modifier_without_a_receiver_rejected() {
    for src in ["mut fun f() { }", "consuming fun g(): Int = 1"] {
        let err = parse_source(src).expect_err(src);
        assert_eq!(err.code, "E2001", "{}", src);
        assert!(
            err.message
                .contains("modifies the receiver of an extension function"),
            "{}: {}",
            src,
            err
        );
    }
}

#[test]
fn modifiers_in_the_wrong_order_rejected() {
    for src in [
        "mut public fun User.a() { }",
        "consuming compose fun User.b() { }",
        "mut consuming fun User.c() { }",
        "mut mut fun User.d() { }",
        "mut struct S { val x: Int }",
    ] {
        assert_eq!(parse_source(src).expect_err(src).code, "E2001", "{}", src);
    }
}

#[test]
fn this_in_expressions() {
    assert!(matches!(
        expr_body("fun Int.squared(): Int = this * this").kind,
        ExprKind::Binary { ref left, ref right, .. }
            if left.kind == ExprKind::This && right.kind == ExprKind::This
    ));
    assert!(matches!(
        expr_body("fun User.n(): String = this.name").kind,
        ExprKind::MemberAccess { ref target, .. } if target.kind == ExprKind::This
    ));
    let ExprKind::Call { callee, .. } = expr_body("fun User.g(): String = this.greet()").kind
    else {
        panic!("expected a call");
    };
    assert!(matches!(
        callee.kind,
        ExprKind::MemberAccess { ref target, .. } if target.kind == ExprKind::This
    ));
    let ExprKind::Call { args, .. } = expr_body("fun User.u() = use(&this)").kind else {
        panic!("expected a call");
    };
    assert!(matches!(
        args[0].value.kind,
        ExprKind::Unary { op: UnaryOp::Borrow, ref expr } if expr.kind == ExprKind::This
    ));
}

#[test]
fn this_as_a_name_rejected() {
    for src in [
        "fun f() { val this = 1 }",
        "fun g(this: Int) { }",
        "fun this() { }",
        "fun f() { g(this = 1) }",
        "struct S { val this: Int }",
    ] {
        assert_eq!(parse_source(src).expect_err(src).code, "E2001", "{}", src);
    }
}

#[test]
fn consuming_as_an_identifier() {
    let fns = functions(
        "fun consuming(consuming: Int): Int = consuming\nfun f() { val consuming = 1; g(consuming = consuming) }\nfun h(x: Int) = x.consuming()\n",
    );
    assert_eq!(fns[0].name, "consuming");
    assert!(fns[0].receiver.is_none());
    assert_eq!(fns[0].params[0].name, "consuming");
    let FunctionBody::Expr(call) = fns[2].body.as_ref().expect("body") else {
        panic!("expected an expression body");
    };
    assert!(matches!(
        &call.kind,
        ExprKind::Call { callee, .. }
            if matches!(&callee.kind, ExprKind::MemberAccess { member, .. } if member == "consuming")
    ));
}

// --- Type Parameter Lists

/// The names and bounds of `parameters`, in order.
fn type_parameter_shapes(parameters: &[TypeParameter]) -> Vec<(&str, Option<TypeMarker>)> {
    parameters
        .iter()
        .map(|p| (p.name.as_str(), p.bound))
        .collect()
}

#[test]
fn type_parameter_lists() {
    let file = parse(
        "fun <T> id(x: T): T = x\npublic compose fun <T : Copy, U : Clone,> show(a: T, b: U) {}\nmut fun <T> Box<T>.put(v: T) {}\nstruct Pair<A, B>(val a: A, val b: B)\nenum Option<T> : Copy { Some(T), None }\n",
    );
    let shapes: Vec<Vec<(&str, Option<TypeMarker>)>> = file
        .declarations
        .iter()
        .map(|d| match d {
            Declaration::Function(f) => type_parameter_shapes(&f.type_parameters),
            Declaration::Struct(s) => type_parameter_shapes(&s.type_parameters),
            Declaration::Enum(e) => type_parameter_shapes(&e.type_parameters),
            Declaration::Var(_) | Declaration::ExtensionProperty(_) | Declaration::Class(_) => {
                panic!("no top-level val in the source")
            }
        })
        .collect();
    assert_eq!(
        shapes,
        vec![
            vec![("T", None)],
            vec![
                ("T", Some(TypeMarker::Copy)),
                ("U", Some(TypeMarker::Clone))
            ],
            vec![("T", None)],
            vec![("A", None), ("B", None)],
            vec![("T", None)],
        ]
    );
    let Declaration::Function(put) = &file.declarations[2] else {
        panic!("expected a function");
    };
    assert_eq!(put.name, "put");
    assert_eq!(
        receiver_of(put),
        ("Box<T>".to_string(), ReceiverMode::Mutable)
    );
}

#[test]
fn type_parameters_after_the_function_name_rejected() {
    for src in ["fun id<T>(x: T): T = x", "fun User.f<T>(x: T) {}"] {
        let err = parse_source(src).expect_err(src);
        assert_eq!(err.code, "E2001", "{}", src);
        assert!(err.message.contains("fun <T> id(...)"), "{}: {}", src, err);
    }
}

#[test]
fn malformed_type_parameter_lists_rejected() {
    for (src, expected) in [
        ("fun <> f() {}", "at least one type parameter"),
        ("fun <T : A : B> f(x: T) {}", "exactly one bound"),
        ("fun <T : Copy, Clone> f(x: T) {}", "exactly one bound"),
        (
            "fun <out T> f(x: T) {}",
            "declared on a class's or an interface's",
        ),
        ("struct Box<T : Copy>(val v: T)", "cannot be bounded yet"),
    ] {
        let err = parse_source(src).expect_err(src);
        assert_eq!(err.code, "E2001", "{}", src);
        assert!(err.message.contains(expected), "{}: {}", src, err);
    }
}

#[test]
fn variance_and_bounds_on_classes_interfaces_and_functions() {
    let file = parse(
        "class Box<out T : Any>(val value: T)\nfun interface Comparator<in T> { fun compare(a: T, b: T): Int }\nabstract class ViewModel<S>\nfun <T : Comparable<T>> larger(a: T, b: T): T = a\n",
    );
    let shapes: Vec<Vec<(String, Variance, Option<String>)>> = file
        .declarations
        .iter()
        .map(|d| {
            let parameters = match d {
                Declaration::Class(c) => &c.type_parameters,
                Declaration::Function(f) => &f.type_parameters,
                _ => panic!("only classes, interfaces and functions in the source"),
            };
            parameters
                .iter()
                .map(|p| {
                    (
                        p.name.clone(),
                        p.variance,
                        p.upper_bound.as_ref().map(ToString::to_string),
                    )
                })
                .collect()
        })
        .collect();
    assert_eq!(
        shapes,
        vec![
            vec![("T".to_string(), Variance::Out, Some("Any".to_string()))],
            vec![("T".to_string(), Variance::In, None)],
            vec![("S".to_string(), Variance::Invariant, None)],
            vec![(
                "T".to_string(),
                Variance::Invariant,
                Some("Comparable<T>".to_string())
            )],
        ]
    );
}

#[test]
fn stars_and_use_site_projections() {
    let file =
        parse("fun f(b: Box<*>, p: Pair<Int, *>?): Boolean = b is Box<*>\nclass Holder<out>(val out: out)\n");
    let Declaration::Function(f) = &file.declarations[0] else {
        panic!("expected a function");
    };
    assert_eq!(f.params[0].ty.to_string(), "Box<*>");
    assert_eq!(f.params[1].ty.to_string(), "Pair<Int, *>?");
    let FunctionBody::Expr(test) = f.body.as_ref().expect("body") else {
        panic!("expected an expression body");
    };
    let ExprKind::TypeTest { ty: target, .. } = &test.kind else {
        panic!("expected a type test, found {:?}", test.kind);
    };
    assert_eq!(target.to_string(), "Box<*>");
    for src in [
        "fun g(xs: MutableList<out Number>) {}",
        "fun h(c: Comparator<in Int>) {}",
    ] {
        let err = parse_source(src).expect_err(src);
        assert_eq!(err.code, "E2001", "{}", src);
        assert!(
            err.message
                .contains("variance is declared on the type parameter"),
            "{}: {}",
            src,
            err
        );
    }
}

#[test]
fn receivers_with_type_arguments() {
    let fns = functions("fun <T> Box<T>.get(): &T = &v\nfun Box<Int>.sum(): Int = v\n");
    let receivers: Vec<String> = fns.iter().map(|f| receiver_of(f).0).collect();
    assert_eq!(receivers, vec!["Box<T>", "Box<Int>"]);
    assert_eq!(fns[0].name, "get");
    assert_eq!(fns[1].name, "sum");
}

// --- Explicit Type Arguments at Call Sites

/// The callee and written type arguments of call `e`.
#[track_caller]
fn call_shape(e: &Expr) -> (String, Vec<String>) {
    match &e.kind {
        ExprKind::Call {
            callee,
            type_arguments,
            ..
        } => (
            callee.to_string(),
            type_arguments.iter().map(|t| t.to_string()).collect(),
        ),
        other => panic!("expected a call, got {:?}", other),
    }
}

#[test]
fn type_arguments_on_calls() {
    let stmts = block_stmts(
        "fun f() {\n    id<Int>(1)\n    Box<String?>(null)\n    remember<Int> { 0 }\n    s.map<Box<Int>> { n -> Box(n) }\n    u?.pick<Int>(1)\n}\n",
    );
    let shapes: Vec<(String, Vec<String>)> = stmts.iter().map(|s| call_shape(expr_of(s))).collect();
    assert_eq!(
        shapes,
        vec![
            ("id".to_string(), vec!["Int".to_string()]),
            ("Box".to_string(), vec!["String?".to_string()]),
            ("remember".to_string(), vec!["Int".to_string()]),
            ("s.map".to_string(), vec!["Box<Int>".to_string()]),
            ("u?.pick".to_string(), vec!["Int".to_string()]),
        ]
    );
}

#[test]
fn type_arguments_inside_an_operand() {
    // The list binds like the call, tighter than the operators around it.
    let e = expr_body("fun f(): Int = a + id<Int>(1) * 2");
    assert_eq!(e.to_string(), "(a + (id<Int>(1) * 2))");
}

#[test]
fn comparisons_stay_comparisons() {
    assert_eq!(expr_body("fun f(): Bool = a < b").to_string(), "(a < b)");
    let stmts = block_stmts("fun f() {\n    if (i<n) f()\n    val m = a < b + 1\n}\n");
    let ExprKind::If { cond, .. } = &expr_of(&stmts[0]).kind else {
        panic!("expected an if");
    };
    assert_eq!(cond.to_string(), "(i < n)");
    let StatementKind::Local { initializer, .. } = &stmts[1].kind else {
        panic!("expected a local");
    };
    assert_eq!(initializer.to_string(), "(a < (b + 1))");
    let src = "fun f() { val k = a < b >= c }";
    let err = parse_source(src).expect_err(src);
    assert_eq!(err.code, "E2001");
    assert!(err.message.contains("cannot be chained"), "{}", err);
}

#[test]
fn comma_separated_comparisons_read_as_type_arguments() {
    let ExprKind::Call { args, .. } = expr_body("fun f(): Int = g(a < b, c > (d))").kind else {
        panic!("expected a call");
    };
    assert_eq!(args.len(), 1);
    assert_eq!(
        call_shape(&args[0].value),
        ("a".to_string(), vec!["b".to_string(), "c".to_string()])
    );
    let ExprKind::Call { args, .. } = expr_body("fun f(): Int = g((a < b), c > (d))").kind else {
        panic!("expected a call");
    };
    let written: Vec<String> = args.iter().map(|a| a.value.to_string()).collect();
    assert_eq!(written, vec!["(a < b)", "(c > d)"]);
}

#[test]
fn a_failed_speculation_leaves_the_token_stream_unchanged() {
    // `a < b >= c` tries `<b>` as a type-argument list closed by the `>` of `>=`; the rewind
    // keeps `>=` as one token, so the chained comparison is reported at `>=`.
    let src = "fun f() { val k = a < b >= c }";
    let err = parse_source(src).expect_err(src);
    assert_eq!(err.span.start, src.find(">=").unwrap());
    assert_eq!(err.span.end, src.find(">=").unwrap() + 2);
    // A split `&&` is restored too: `x < &&y` is a comparison with a double borrow.
    assert_eq!(
        expr_body("fun f(): Bool = x < &&y").to_string(),
        "(x < (&(&y)))"
    );
}

#[test]
fn type_arguments_then_a_line_break_are_not_a_call() {
    // `(x)` on its own line is not the call's argument list, so `f<Int>` is not a call.
    let src = "fun f() {\n    f<Int>\n    (x)\n}\n";
    let err = parse_source(src).expect_err(src);
    assert_eq!(err.code, "E2001");
}

#[test]
fn non_associative_comparison() {
    for src in ["fun f(): Bool = a < b < c", "fun f(): Bool = a < b > c"] {
        let err = parse_source(src).expect_err(src);
        assert_eq!(err.code, "E2001", "{}", src);
        assert!(err.message.contains("'&&'"), "{}: {}", src, err);
        let second = src.rfind(['<', '>']).unwrap();
        assert_eq!(err.span.start, second, "{}", src);
    }
    assert_eq!(
        expr_body("fun f(): Bool = (a < b) == c").to_string(),
        "((a < b) == c)"
    );
    assert_eq!(
        expr_body("fun f(): Bool = a < b == c > d").to_string(),
        "((a < b) == (c > d))"
    );
}

// --- Compound Assignment (`compound-assignment`)

/// The operator, target and value of a compound assignment statement.
#[track_caller]
fn compound_parts(item: &Statement) -> (BinaryOp, &Expr, &Expr) {
    match &item.kind {
        StatementKind::CompoundAssign {
            operator,
            target,
            value,
        } => (*operator, target, value),
        other => panic!("expected a compound assignment, got {:?}", other),
    }
}

#[test]
fn compound_assignment_statements() {
    let stmts = block_stmts(
        "fun f() {\n    x += 1\n    x -= 1\n    x *= 2\n    x /= 2\n    x %= 2\n    u.count += 1\n    xs[i] += 1\n    *r += 1\n    count += 1\n}\n",
    );
    let operators: Vec<BinaryOp> = stmts.iter().map(|s| compound_parts(s).0).collect();
    assert_eq!(
        operators,
        vec![
            BinaryOp::Add,
            BinaryOp::Sub,
            BinaryOp::Mul,
            BinaryOp::Div,
            BinaryOp::Mod,
            BinaryOp::Add,
            BinaryOp::Add,
            BinaryOp::Add,
            BinaryOp::Add,
        ]
    );
    let (_, target, value) = compound_parts(&stmts[0]);
    assert_eq!((ident(target), int(value)), ("x", 1));
    assert!(matches!(
        compound_parts(&stmts[5]).1.kind,
        ExprKind::MemberAccess { .. }
    ));
    assert!(matches!(
        compound_parts(&stmts[6]).1.kind,
        ExprKind::Index { .. }
    ));
    let (depth, operand) = deref_target(compound_parts(&stmts[7]).1);
    assert_eq!((depth, ident(operand)), (1, "r"));
    assert_eq!(ident(compound_parts(&stmts[8]).1), "count");
}

#[test]
fn compound_value_binds_looser_than_every_operator() {
    let stmts = block_stmts("fun f() {\n    x += a ?: b * c\n    *r.n += 1\n}\n");
    let (_, _, value) = compound_parts(&stmts[0]);
    assert_eq!(value.to_string(), "(a ?: (b * c))");
    let (depth, operand) = deref_target(compound_parts(&stmts[1]).1);
    assert_eq!(depth, 1);
    let ExprKind::MemberAccess { target, member, .. } = &operand.kind else {
        panic!("expected '*' around 'r.n', got {:?}", operand);
    };
    assert_eq!((ident(target), member.as_str()), ("r", "n"));
}

#[test]
fn compound_assignment_in_an_unbraced_body() {
    let stmts = block_stmts(
        "fun f(c: Bool, n: Int) {\n    if (c) x += 1 else x -= 1\n    when (n) { 0 -> x += 1, else -> {} }\n    while (c) x *= 2\n}\n",
    );
    let compound = |e: &Expr, operator: BinaryOp| match &e.kind {
        ExprKind::Block(b) => {
            b.tail.is_none()
                && b.statements.len() == 1
                && compound_parts(&b.statements[0]).0 == operator
        }
        _ => false,
    };
    let ExprKind::If {
        then_branch,
        else_branch,
        ..
    } = &expr_of(&stmts[0]).kind
    else {
        panic!("expected an if, got {:?}", stmts[0].kind);
    };
    assert!(compound(then_branch, BinaryOp::Add));
    assert!(compound(
        else_branch.as_ref().expect("else branch"),
        BinaryOp::Sub
    ));
    let ExprKind::When { branches, .. } = &expr_of(&stmts[1]).kind else {
        panic!("expected a when, got {:?}", stmts[1].kind);
    };
    assert!(compound(&branches[0].body, BinaryOp::Add));
    let StatementKind::While { body, .. } = &stmts[2].kind else {
        panic!("expected a while, got {:?}", stmts[2].kind);
    };
    assert!(body.tail.is_none());
    assert_eq!(compound_parts(&body.statements[0]).0, BinaryOp::Mul);
}

#[test]
fn invalid_compound_assignment_target_rejected() {
    for (src, column) in [
        ("fun f() { a + b += 1 }", 11),
        ("fun f() { 1 += 2 }", 11),
        ("fun f() { g() += 1 }", 11),
        ("fun f() { a?.b += 1 }", 11),
    ] {
        let err = parse_source(src).expect_err(src);
        assert_eq!(err.code, "E2001", "{}", src);
        assert!(err.message.contains("Invalid assignment target"), "{}", err);
        assert_eq!(err.span.column, column, "{}", src);
    }
}

#[test]
fn compound_assignment_as_a_value_rejected() {
    for (src, message) in [
        (
            "fun f() { var x = 0; val y = (x += 1) }",
            "assignment is a statement",
        ),
        (
            "fun f() { var x = 0; g(x += 1) }",
            "assignment is a statement",
        ),
        (
            "fun f() { var x = 0; val y = x += 1 }",
            "assignment is a statement",
        ),
        (
            "fun f() { var a = 0; var b = 0; a += b += 1 }",
            "Chained assignments",
        ),
    ] {
        let err = parse_source(src).expect_err(src);
        assert_eq!(err.code, "E2001", "{}", src);
        assert!(err.message.contains(message), "{}: {}", src, err);
        let at = &src[err.span.start..err.span.end];
        assert_eq!(at, "+=", "{}", src);
    }
}

#[test]
fn a_newline_before_a_compound_operator_ends_the_expression() {
    let src = "fun f() {\nvar x = 0\nx\n+= 1\n}\n";
    let err = parse_source(src).expect_err(src);
    assert_eq!(err.code, "E2001");
    assert_eq!((err.span.line, err.span.column), (4, 1));
}

// --- Increment and Decrement Operators (`kotlin-spellings`, D10)

/// The increment `expr` is: its target as text, whether it is a decrement, whether prefix.
#[track_caller]
fn increment_of(expr: &Expr) -> (String, bool, bool) {
    match &expr.kind {
        ExprKind::Increment {
            target,
            decrement,
            prefix,
        } => (target.to_string(), *decrement, *prefix),
        other => panic!("expected an increment, got {:?}", other),
    }
}

/// Scenario "Increment and decrement parse".
#[test]
fn increment_and_decrement_parse() {
    let statements = block_stmts(
        "fun f() {\n    x++\n    x--\n    ++x\n    --x\n    u.count++\n    xs[i]--\n    ++this.n\n    g(id++)\n}\n",
    );
    let increments: Vec<(String, bool, bool)> = statements[..7]
        .iter()
        .map(|statement| increment_of(expr_of(statement)))
        .collect();
    assert_eq!(
        increments,
        [
            ("x".to_string(), false, false),
            ("x".to_string(), true, false),
            ("x".to_string(), false, true),
            ("x".to_string(), true, true),
            ("u.count".to_string(), false, false),
            ("xs[i]".to_string(), true, false),
            ("this.n".to_string(), false, true),
        ]
    );
    let ExprKind::Call { args, .. } = &expr_of(&statements[7]).kind else {
        panic!("expected a call");
    };
    assert_eq!(
        increment_of(&args[0].value),
        ("id".to_string(), false, false)
    );
    // Unbraced bodies, and the increment's span, which covers its operator.
    let loops = block_stmts("fun f() {\n    while (c) pos++\n    if (c) n++ else n--\n}\n");
    let StatementKind::While { body, .. } = &loops[0].kind else {
        panic!("expected a loop");
    };
    let increment = body.tail.as_ref().expect("the body's expression");
    assert_eq!(increment_of(increment), ("pos".to_string(), false, false));
    assert_eq!(increment.span.end - increment.span.start, "pos++".len());
    let ExprKind::If {
        then_branch,
        else_branch,
        ..
    } = &expr_of(&loops[1]).kind
    else {
        panic!("expected an if");
    };
    assert_eq!(increment_of(then_branch), ("n".to_string(), false, false));
    assert_eq!(
        increment_of(else_branch.as_ref().expect("an else")),
        ("n".to_string(), true, false)
    );
    // The printed form puts the operator where it was written.
    assert_eq!(expr_body("fun f() = x++").to_string(), "x++");
    assert_eq!(expr_body("fun f() = --x.y").to_string(), "--x.y");
}

/// Scenario "Postfix binds tighter than prefix and binary operators".
#[test]
fn postfix_binds_tighter_than_prefix_and_binary_operators() {
    assert_eq!(expr_body("fun f() = -x++").to_string(), "(-x++)");
    assert_eq!(expr_body("fun f() = a + b++").to_string(), "(a + b++)");
    assert_eq!(
        expr_body("fun f() = !done && n-- > 0").to_string(),
        "((!done) && (n-- > 0))"
    );
    assert_eq!(
        expr_body("fun f() = ++a.b[i] * 2").to_string(),
        "(++a.b[i] * 2)"
    );
    assert_eq!(expr_body("fun f() = a++ + ++b").to_string(), "(a++ + ++b)");
}

/// Scenario "A newline before an increment starts a prefix expression".
#[test]
fn a_newline_before_an_increment_starts_a_prefix_expression() {
    let statements = block_stmts("fun f() {\nvar x = 0\nvar y = 0\nx\n++y\n}");
    assert_eq!(statements.len(), 4);
    assert!(matches!(&expr_of(&statements[2]).kind, ExprKind::Ident(name) if name == "x"));
    assert_eq!(
        increment_of(expr_of(&statements[3])),
        ("y".to_string(), false, true)
    );
}

/// Scenario "Invalid increment operand rejected".
#[test]
fn invalid_increment_operand_rejected() {
    for (statement, operand) in [
        ("1++", "1"),
        ("g()++", "g()"),
        ("(a + b)--", "(a + b)"),
        ("++1", "1"),
        ("a?.b++", "a?.b"),
        ("x++ ++", "x++"),
        ("--this", "this"),
        ("++x++", "x++"),
    ] {
        let src = format!("fun f() {{\n    {}\n}}\n", statement);
        let err = parse_source(&src).expect_err(&src);
        assert_eq!(err.code, "E2001", "{}", src);
        assert_eq!(&src[err.span.start..err.span.end], operand, "{}", src);
        assert!(
            err.message.contains("Invalid target of"),
            "{}: {}",
            src,
            err
        );
    }
    // An increment is no assignment target, and takes no assignment.
    for statement in ["x++ = 1", "x++ += 1"] {
        let src = format!("fun f() {{\n    {}\n}}\n", statement);
        assert_eq!(parse_source(&src).expect_err(&src).code, "E2001", "{}", src);
    }
}

/// Scenario "Double minus needs a space".
#[test]
fn double_minus_needs_a_space() {
    let src = "fun f(a: Int, b: Int): Int = a--b";
    let err = parse_source(src).expect_err(src);
    assert_eq!(err.code, "E2001");
    // `a--` is a decrement, which `b` cannot follow.
    assert_eq!(&src[err.span.start..err.span.end], "b");
    assert_eq!(
        expr_body("fun g(a: Int, b: Int): Int = a - -b").to_string(),
        "(a - (-b))"
    );
    assert_eq!(
        expr_body("fun h(x: Int): Int = -(-x)").to_string(),
        "(-(-x))"
    );
}

// --- String Templates (`string-templates`)

/// The initializers of the top-level `val`s of `src`, in order.
fn initializers(src: &str) -> Vec<Expr> {
    parse(src)
        .declarations
        .into_iter()
        .map(|declaration| match declaration {
            Declaration::Var(var) => var.initializer,
            other => panic!("expected a top-level val, got {:?}", other),
        })
        .collect()
}

/// The parts of a template expression.
#[track_caller]
fn template_parts(e: &Expr) -> &[TemplatePart] {
    match &e.kind {
        ExprKind::Template(parts) => parts,
        other => panic!("expected a template, got {:?}", other),
    }
}

#[track_caller]
fn text_part(part: &TemplatePart) -> &str {
    match part {
        TemplatePart::Text(text) => text,
        other => panic!("expected a text part, got {:?}", other),
    }
}

#[track_caller]
fn expression_part(part: &TemplatePart) -> &Expr {
    match part {
        TemplatePart::Expression(e) => e,
        other => panic!("expected an expression part, got {:?}", other),
    }
}

#[test]
fn template_expression_tree() {
    let src = r#"val s = "Hi $name, ${a + b}!".length"#;
    let initializer = &initializers(src)[0];
    let ExprKind::MemberAccess { target, member, .. } = &initializer.kind else {
        panic!("expected a member access, got {:?}", initializer.kind);
    };
    assert_eq!(member, "length");
    let parts = template_parts(target);
    assert_eq!(parts.len(), 5);
    assert_eq!(text_part(&parts[0]), "Hi ");
    let name = expression_part(&parts[1]);
    assert_eq!(ident(name), "name");
    // A name part spans the name without its `$`.
    assert_eq!(&src[name.span.start..name.span.end], "name");
    assert_eq!(text_part(&parts[2]), ", ");
    let ExprKind::Binary { op, left, right } = &expression_part(&parts[3]).kind else {
        panic!("expected a binary expression");
    };
    assert_eq!((*op, ident(left), ident(right)), (BinaryOp::Add, "a", "b"));
    assert_eq!(text_part(&parts[4]), "!");
    // The template spans from its opening to its closing quote.
    assert_eq!(
        &src[target.span.start..target.span.end],
        r#""Hi $name, ${a + b}!""#
    );
}

#[test]
fn name_and_braced_parts_are_the_same_expression() {
    let found = initializers("val a = \"$x\"\nval b = \"${x}\"\nval c = \"$this\"");
    for initializer in &found[..2] {
        let parts = template_parts(initializer);
        assert_eq!(parts.len(), 1);
        assert_eq!(ident(expression_part(&parts[0])), "x");
    }
    assert_eq!(
        expression_part(&template_parts(&found[2])[0]).kind,
        ExprKind::This
    );
    // A literal without parts stays a string literal.
    assert_eq!(
        initializers("val s = \"$5\"")[0].kind,
        ExprKind::Literal(Literal::String("$5".to_string()))
    );
}

#[test]
fn newlines_inside_an_expression_part() {
    let found = initializers("val s = \"${a +\n    b}\"");
    let parts = template_parts(&found[0]);
    assert_eq!(parts.len(), 1);
    let ExprKind::Binary { op, left, right } = &expression_part(&parts[0]).kind else {
        panic!("expected a binary expression");
    };
    assert_eq!((*op, ident(left), ident(right)), (BinaryOp::Add, "a", "b"));
}

#[test]
fn nested_templates_and_braces_parse() {
    let src = r#"val s = "${when (n) { 1 -> "}"; else -> "$n {" }} done""#;
    let found = initializers(src);
    let parts = template_parts(&found[0]);
    assert_eq!(parts.len(), 2);
    assert!(matches!(
        expression_part(&parts[0]).kind,
        ExprKind::When { .. }
    ));
    assert_eq!(text_part(&parts[1]), " done");
}

#[test]
fn an_empty_or_statement_part_rejected() {
    for src in [
        "val s = \"${}\"",
        "val t = \"${val x = 1}\"",
        "val u = \"${a b}\"",
    ] {
        let error = parse_source(src).expect_err(src);
        assert_eq!(error.code, "E2001", "{}", src);
    }
    let error = parse_source("val s = \"${}\"").unwrap_err();
    assert!(error.message.contains("Expected an expression in '${}'"));
    let error = parse_source("val s = \"${a b}\"").unwrap_err();
    assert!(error.message.contains("to close '${'"), "{}", error.message);
}

// --- Library declarations (`standard-library`, D6 and D12)

/// syntax: "Library declarations parse".
#[test]
fn library_declarations_parse() {
    let file = parse(
        "private external fun prism_rt_exit(status: Int): Nothing\n\
         public intrinsic fun <T> print(value: &T)\n\
         public intrinsic mut fun <T> List<T>.add(element: T)\n\
         public intrinsic compose fun <T : Copy> remember(calculation: () -> T): T\n",
    );
    let shapes: Vec<_> = file
        .declarations
        .iter()
        .map(|d| match d {
            Declaration::Function(f) => (
                f.library.map(|m| m.kind),
                f.visibility,
                f.receiver.as_ref().map(|r| r.mode),
                f.is_compose,
                f.body.is_none(),
            ),
            _ => panic!("expected functions"),
        })
        .collect();
    assert_eq!(
        shapes,
        vec![
            (
                Some(LibraryKind::External),
                Visibility::Private,
                None,
                false,
                true
            ),
            (
                Some(LibraryKind::Intrinsic),
                Visibility::Public,
                None,
                false,
                true
            ),
            (
                Some(LibraryKind::Intrinsic),
                Visibility::Public,
                Some(ReceiverMode::Mutable),
                false,
                true
            ),
            (
                Some(LibraryKind::Intrinsic),
                Visibility::Public,
                None,
                true,
                true
            ),
        ]
    );
}

/// syntax: "Intrinsic properties parse".
#[test]
fn intrinsic_properties_parse() {
    let file = parse(
        "public intrinsic val String.length: Int\npublic intrinsic val <T> List<T>.size: Int\n",
    );
    let shapes: Vec<(String, String, String, usize)> = file
        .declarations
        .iter()
        .map(|d| match d {
            Declaration::ExtensionProperty(p) => (
                p.receiver.to_string(),
                p.name.clone(),
                p.ty.to_string(),
                p.type_parameters.len(),
            ),
            _ => panic!("expected properties"),
        })
        .collect();
    assert_eq!(
        shapes,
        vec![
            ("String".into(), "length".into(), "Int".into(), 0),
            ("List<T>".into(), "size".into(), "Int".into(), 1),
        ]
    );
}

/// syntax: "Writable extension properties need intrinsic".
#[test]
fn writable_extension_properties_need_intrinsic() {
    for source in ["var Int.twice: Int\n", "intrinsic var Int.twice: Int = 2\n"] {
        let error = prism_parser::parse_source(source).expect_err(source);
        assert_eq!(error.code, "E2001", "{}", source);
    }
}

/// syntax: "external and intrinsic as identifiers".
#[test]
fn external_and_intrinsic_as_identifiers() {
    let file = parse(
        "fun external(intrinsic: Int): Int = intrinsic\nfun f() { val external = 1; g(intrinsic = external) }\nfun h(x: X) = x.intrinsic()\n",
    );
    assert_eq!(file.declarations.len(), 3);
    for declaration in &file.declarations {
        let Declaration::Function(f) = declaration else {
            panic!("expected functions");
        };
        assert!(f.library.is_none() && f.body.is_some());
    }
}

/// syntax: "A function without a body rejected", "A library declaration with a body rejected"
/// and "Library modifiers in the wrong order rejected".
#[test]
fn misplaced_library_forms_are_rejected() {
    for source in [
        "fun a(): Int\nfun b() {}\n",
        "external fun f(): Int = 1\n",
        "intrinsic fun g() { }\n",
        "compose intrinsic fun A() { }\n",
        "intrinsic public fun b(): Int\n",
        "external intrinsic fun c(): Int\n",
        "mut external fun Int.d()\n",
        "val String.twice: Int = 2\n",
        "intrinsic val String.a: Int = 1\n",
    ] {
        let error = prism_parser::parse_source(source).expect_err(source);
        assert_eq!(error.code, "E2001", "{}", source);
    }
    let error = prism_parser::parse_source("fun a(): Int\nfun b() {}\n").unwrap_err();
    assert_eq!(
        (error.span.line, error.span.column),
        (1, 10),
        "at the end of the signature"
    );
}

// --- operator-conventions ---

/// The only function declared by `src`.
fn function(src: &str) -> FunctionDecl {
    match parse(src).declarations.into_iter().next() {
        Some(Declaration::Function(f)) => f,
        other => panic!("expected a function, got {:?}", other),
    }
}

/// Scenario "Operator declarations parse".
#[test]
fn operator_declarations_parse() {
    let plus = function("operator fun Vector2.plus(other: Vector2): Vector2 = other");
    assert!(plus.is_operator);
    assert_eq!(plus.visibility, Visibility::Private);
    assert_eq!(plus.receiver.as_ref().unwrap().mode, ReceiverMode::Shared);
    let get =
        function("public operator mut fun Bag.get(index: Int): &mut Item = &mut items[index]");
    assert!(get.is_operator);
    assert_eq!(get.visibility, Visibility::Public);
    assert_eq!(get.receiver.as_ref().unwrap().mode, ReceiverMode::Mutable);
    let text = function("operator consuming fun Text.plus(other: &Text): Text = this");
    assert!(text.is_operator);
    assert_eq!(
        text.receiver.as_ref().unwrap().mode,
        ReceiverMode::Consuming
    );
    let contains =
        function("public intrinsic operator fun <T> List<T>.contains(element: &T): Bool");
    assert!(contains.is_operator && contains.is_intrinsic());
    assert_eq!(contains.visibility, Visibility::Public);
    assert!(!function("fun Vector2.plus(other: Vector2): Vector2 = other").is_operator);
}

/// Scenario "Operator modifiers in the wrong order rejected".
#[test]
fn operator_modifiers_in_the_wrong_order_rejected() {
    for src in [
        "operator public fun P.plus(o: P): P = o",
        "mut operator fun P.minus(o: P): P = o",
        "operator operator fun P.times(o: P): P = o",
        "operator intrinsic fun P.div(o: P): P",
    ] {
        let error = parse_source(src).expect_err(src);
        assert_eq!(error.code, "E2001", "{}", src);
    }
}

/// Scenario "operator as an identifier".
#[test]
fn operator_as_an_identifier() {
    let f = function("fun operator(operator: Int): Int = operator");
    assert_eq!(f.name, "operator");
    assert!(!f.is_operator);
    assert_eq!(f.params[0].name, "operator");
    let items = block_stmts("fun f() { val operator = 1; g(operator = operator) }");
    let ExprKind::Call { args, .. } = &expr_of(&items[1]).kind else {
        panic!("expected a call");
    };
    assert_eq!(args[0].name.as_deref(), Some("operator"));
    assert_eq!(ident(&args[0].value), "operator");
    let call = expr_body("fun f(): Int = x.operator()");
    let ExprKind::Call { callee, .. } = &call.kind else {
        panic!("expected a call");
    };
    assert!(matches!(&callee.kind, ExprKind::MemberAccess { member, .. } if member == "operator"));
}

/// Scenario "Membership precedence".
#[test]
fn membership_precedence() {
    let shape = |body: &str| expr_body(&format!("fun f(): Bool = {}", body)).to_string();
    assert_eq!(shape("x in xs == true"), "((x in xs) == true)");
    assert_eq!(shape("a ?: b in xs"), "((a ?: b) in xs)");
    assert_eq!(shape("n in 0..<k + 1"), "(n in (0 ..< (k + 1)))");
    assert_eq!(shape("x !in xs || y"), "((x !in xs) || y)");
    let negated = expr_body("fun f(): Bool = !(x in xs)");
    let ExprKind::Unary {
        op: UnaryOp::Not,
        expr,
    } = &negated.kind
    else {
        panic!("expected a negation, got {}", negated);
    };
    assert!(matches!(
        expr.kind,
        ExprKind::Binary {
            op: BinaryOp::In,
            ..
        }
    ));
}

/// Scenario "Chained membership rejected".
#[test]
fn chained_membership_rejected() {
    for (src, second) in [
        (
            "fun f(): Bool = a in b in c",
            "fun f(): Bool = a in b ".len(),
        ),
        (
            "fun f(): Bool = a !in b in c",
            "fun f(): Bool = a !in b ".len(),
        ),
    ] {
        let error = parse_source(src).expect_err(src);
        assert_eq!(error.code, "E2001");
        assert_eq!(error.span.start, second, "{}", src);
    }
    assert_eq!(
        expr_body("fun f(): Bool = (a in b) in c").to_string(),
        "((a in b) in c)"
    );
}

/// Scenario "Loops and patterns keep their in".
#[test]
fn loops_and_patterns_keep_their_in() {
    let items = block_stmts("fun f() { for (x in xs) {} }");
    let StatementKind::For {
        variable, iterable, ..
    } = &items[0].kind
    else {
        panic!("expected a loop");
    };
    assert_eq!(variable, "x");
    assert_eq!(ident(iterable), "xs");
    let when = expr_body("fun f(n: Int): Int = when (n) { in 0..<10 -> 1; else -> 2 }");
    let ExprKind::When { branches, .. } = &when.kind else {
        panic!("expected a when");
    };
    assert!(matches!(
        &branches[0].patterns[0],
        WhenPattern::Pattern(Pattern {
            kind: PatternKind::InRange { .. },
            ..
        })
    ));
}

/// Scenario "Several indices".
#[test]
fn several_indices() {
    let indices = |e: &Expr| match &e.kind {
        ExprKind::Index { target, indices } => (target.to_string(), indices.len()),
        _ => panic!("expected an index, got {}", e),
    };
    assert_eq!(
        indices(&expr_body("fun f(): Int = m[1, 2]")),
        ("m".into(), 2)
    );
    assert_eq!(
        indices(&expr_body("fun f(): Int = m[1, 2,]")),
        ("m".into(), 2)
    );
    let items = block_stmts("fun f() { m[r, c] = 0.0; m[i, i + 1] += 1.0 }");
    match &items[0].kind {
        StatementKind::Assign { target, .. } => assert_eq!(indices(target), ("m".into(), 2)),
        other => panic!("expected an assignment, got {:?}", other),
    }
    match &items[1].kind {
        StatementKind::CompoundAssign { target, .. } => {
            assert_eq!(indices(target), ("m".into(), 2))
        }
        other => panic!("expected a compound assignment, got {:?}", other),
    }
    let nested = expr_body("fun f(): Int = grid[0][1]");
    let ExprKind::Index { target, indices } = &nested.kind else {
        panic!("expected an index");
    };
    assert_eq!(indices.len(), 1);
    assert!(matches!(target.kind, ExprKind::Index { .. }));
}

/// Scenario "An empty index list rejected".
#[test]
fn an_empty_index_list_rejected() {
    let src = "fun f(m: M): Int = m[]";
    let error = parse_source(src).expect_err(src);
    assert_eq!(error.code, "E2001");
    assert_eq!(error.span.start, src.len() - 1);
}

/// syntax: "Extension property getters parse".
#[test]
fn extension_property_getters_parse() {
    let file = parse(concat!(
        "public val Int.dp: Dp get() = Dp(this)\n",
        "val <T> List<T>.second: &T\n",
        "    get() = &this[1]\n",
        "private val Box.area: Int get() { return w * h }\n",
    ));
    let shapes: Vec<(Visibility, usize, String, String, String, bool, bool)> = file
        .declarations
        .iter()
        .map(|d| match d {
            Declaration::ExtensionProperty(p) => (
                p.visibility,
                p.type_parameters.len(),
                p.receiver.to_string(),
                p.name.clone(),
                p.ty.to_string(),
                p.is_intrinsic(),
                matches!(
                    p.getter.as_ref().expect("a getter").body,
                    FunctionBody::Expr(_)
                ),
            ),
            _ => panic!("expected properties"),
        })
        .collect();
    assert_eq!(
        shapes,
        vec![
            (
                Visibility::Public,
                0,
                "Int".into(),
                "dp".into(),
                "Dp".into(),
                false,
                true
            ),
            (
                Visibility::Private,
                1,
                "List<T>".into(),
                "second".into(),
                "&T".into(),
                false,
                true
            ),
            (
                Visibility::Private,
                0,
                "Box".into(),
                "area".into(),
                "Int".into(),
                false,
                false
            ),
        ]
    );
}

/// syntax: "Extension property getters parse": the getter on the line after the type, after
/// several line breaks, and a declaration following the getter on its own line.
#[test]
fn extension_property_getters_on_later_lines() {
    let file = parse("val Int.twice: Int\n\n\n    get() = this * 2\nfun f(): Int = 1.twice\n");
    assert_eq!(file.declarations.len(), 2);
    let Declaration::ExtensionProperty(property) = &file.declarations[0] else {
        panic!("expected a property");
    };
    let Some(Getter {
        body: FunctionBody::Expr(body),
        ..
    }) = &property.getter
    else {
        panic!("expected an expression getter");
    };
    assert_eq!(body.to_string(), "(this * 2)");
    let file = parse("val Int.twice: Int get() {\n    return this * 2\n}\nval x = 1\n");
    assert_eq!(file.declarations.len(), 2);
}

/// syntax: "get as an identifier".
#[test]
fn get_as_an_identifier() {
    let file = parse(concat!(
        "fun get(get: Int): Int = get\n",
        "val get = 1\n",
        "fun f(b: Bag) { b.get(0); val x = get }\n",
        "struct S { val get: Int }\n",
    ));
    assert_eq!(file.declarations.len(), 4);
}

/// syntax: "Extension properties without a getter rejected".
#[test]
fn extension_properties_without_a_getter_rejected() {
    for (source, needle) in [
        ("val String.twice: Int\nfun f() {}\n", "needs a getter"),
        ("val Int.half: Int = 2\n", "get() = 2"),
        ("var Int.twice: Int get() = 2\n", "set(value) { ... }"),
        ("compose val Int.x: Int get() = 1\n", "compose"),
        (
            "val <T, R> List<T>.other: Int get() = 0\n",
            "'R' does not occur in the receiver type",
        ),
    ] {
        let error = prism_parser::parse_source(source).expect_err(source);
        assert_eq!(error.code, "E2001", "{}", source);
        assert!(
            error.message.contains(needle),
            "{}: {}",
            source,
            error.message
        );
    }
}

/// syntax: "Writable properties parse" (D1 of `writable-extension-properties`).
#[test]
fn writable_properties_parse() {
    let file = parse(concat!(
        "var Counter.count: Int get() = n set(value) { n = value }\n",
        "public var <T> Box<T>.value: &T\n",
        "\n",
        "    get() = &stored\n",
        "\n",
        "    set(value: T) { stored = value }\n",
        "fun f() {}\n",
    ));
    assert_eq!(file.declarations.len(), 3);
    let setters: Vec<(bool, String, Option<String>, String)> = file.declarations[..2]
        .iter()
        .map(|d| match d {
            Declaration::ExtensionProperty(p) => {
                let setter = p.setter.as_ref().expect("a setter");
                (
                    p.writable,
                    setter.parameter.clone(),
                    setter.parameter_type.as_ref().map(ToString::to_string),
                    p.setter_parameter_type().to_string(),
                )
            }
            _ => panic!("expected properties"),
        })
        .collect();
    assert_eq!(
        setters,
        vec![
            (true, "value".into(), None, "Int".into()),
            (true, "value".into(), Some("T".into()), "T".into()),
        ]
    );
    let Declaration::ExtensionProperty(property) = &file.declarations[0] else {
        panic!("expected a property");
    };
    let setter = property.setter_function().expect("a setter function");
    assert_eq!(setter.name, "count#set");
    assert_eq!(setter.params.len(), 1);
}

/// syntax: "set as an identifier".
#[test]
fn set_as_an_identifier() {
    let file = parse(concat!(
        "fun set(set: Int): Int = set\n",
        "struct S { val set: Int }\n",
        "val Int.twice: Int get() = this * 2\n",
        "fun g(s: S): Int = set(s.set)\n",
    ));
    assert_eq!(file.declarations.len(), 4);
}

/// syntax: "Misplaced setters rejected".
#[test]
fn misplaced_setters_rejected() {
    for (source, needle) in [
        (
            "val Int.twice: Int get() = 2 set(v) { }\n",
            "declared 'val'",
        ),
        (
            "var Int.twice: Int set(v) { } get() = 2\n",
            "needs a getter",
        ),
        (
            "var Int.twice: Int get() = 2 set(v) { } set(w) { }\n",
            "already has a setter",
        ),
        (
            "var Box.r: &mut Int get() = &mut n set(v) { }\n",
            "cannot have the type '&mut Int'",
        ),
    ] {
        let error = prism_parser::parse_source(source).expect_err(source);
        assert_eq!(error.code, "E2001", "{}", source);
        assert!(
            error.message.contains(needle),
            "{}: {}",
            source,
            error.message
        );
    }
}

/// syntax: "Field modifiers in both struct forms" (D1 of `field-visibility`).
#[test]
fn field_modifiers_in_both_struct_forms() {
    let file = parse(concat!(
        "struct Account { private var balance: Int, package val bank: String, public val owner: String, val note: String }\n",
        "struct Session(private val id: Int, val name: String)\n",
    ));
    let fields = |index: usize| {
        let Declaration::Struct(s) = &file.declarations[index] else {
            panic!("expected a struct");
        };
        s.fields
            .iter()
            .map(|f| (f.name.clone(), f.visibility, f.is_var))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        fields(0),
        vec![
            ("balance".to_string(), Some(Visibility::Private), true),
            ("bank".to_string(), Some(Visibility::Package), false),
            ("owner".to_string(), Some(Visibility::Public), false),
            ("note".to_string(), None, false),
        ]
    );
    assert_eq!(
        fields(1),
        vec![
            ("id".to_string(), Some(Visibility::Private), false),
            ("name".to_string(), None, false),
        ]
    );
}

/// syntax: "Misplaced field modifiers rejected" (D1 of `field-visibility`).
#[test]
fn misplaced_field_modifiers_rejected() {
    for source in [
        "struct A { private private val x: Int }\n",
        "struct B { private public val x: Int }\n",
        "struct C(private x: Int)\n",
        "enum E { X(private Int) }\n",
    ] {
        let error = prism_parser::parse_source(source).expect_err(source);
        assert_eq!(error.code, "E2001", "{}", source);
        assert!(
            error
                .message
                .contains("takes one visibility modifier, followed by 'val' or 'var'")
                && error.message.contains("enum payloads take none"),
            "{}: {}",
            source,
            error.message
        );
    }
}

// --- compose-library-in-prism ---

/// The names of the annotations of the only declaration of `src`.
fn annotation_names(declaration: &Declaration) -> Vec<&str> {
    declaration
        .annotations()
        .iter()
        .map(|annotation| annotation.name.as_str())
        .collect()
}

/// Scenario "Annotations before declarations".
#[test]
fn annotations_before_declarations() {
    let file = parse(
        "@Keeper\npublic struct C { private val handle: Int }\n\
         @DrivesComposition public fun f(): Unit {}\n\
         @ExplicitGroupsComposable\npublic compose fun S(): Unit {}\n\
         @A @B context(s: Int) fun g() {}",
    );
    let [keeper, drives, groups, both] = &file.declarations[..] else {
        panic!("expected four declarations, got {:?}", file.declarations);
    };
    assert_eq!(annotation_names(keeper), ["Keeper"]);
    assert!(matches!(keeper, Declaration::Struct(s) if s.visibility == Visibility::Public));
    assert_eq!(annotation_names(drives), ["DrivesComposition"]);
    assert!(
        matches!(drives, Declaration::Function(f) if f.visibility == Visibility::Public && !f.is_compose)
    );
    assert_eq!(annotation_names(groups), ["ExplicitGroupsComposable"]);
    assert!(matches!(groups, Declaration::Function(f) if f.is_compose));
    assert_eq!(annotation_names(both), ["A", "B"]);
    assert!(matches!(both, Declaration::Function(f) if f.context.is_some()));
    // The declaration's span starts at its first annotation.
    assert_eq!(keeper.span().start, 0);
}

/// Scenario "Malformed annotations rejected".
#[test]
fn malformed_annotations_rejected() {
    for src in [
        "@ Keeper struct A(val n: Int)",
        "@1 fun f() {}",
        "@Keeper(1) struct B(val n: Int)",
        "fun g() { @Keeper val x = 1 }",
        "public @Keeper struct D(val n: Int)",
    ] {
        let err = parse_source(src).unwrap_err();
        assert_eq!(err.code, "E2001", "{}", src);
        assert!(
            err.message.contains("annotation") || err.message.contains("Annotation"),
            "{}: {}",
            src,
            err.message
        );
    }
}

// --- struct-field-defaults ---

/// syntax: "Field defaults parse" (D1 of `struct-field-defaults`).
#[test]
fn field_defaults_parse() {
    let file = parse(concat!(
        "struct Model { val count: Int = 0, var title: String = \"untitled\" }\n",
        "struct Todo {\n",
        "    private val id: Int = nextId()\n",
        "    val done: MutableState<Bool> = mutableStateOf(false)\n",
        "    val title: String\n",
        "}\n",
        "struct Point(val x: Int = 0, val y: Int = x)\n",
    ));
    let fields = |index: usize| {
        let Declaration::Struct(s) = &file.declarations[index] else {
            panic!("expected a struct");
        };
        s.fields
            .iter()
            .map(|f| {
                (
                    f.visibility,
                    f.is_var,
                    f.name.clone(),
                    f.ty.to_string(),
                    f.default.as_ref().map(|d| d.to_string()),
                )
            })
            .collect::<Vec<_>>()
    };
    let field = |visibility, is_var, name: &str, ty: &str, default: Option<&str>| {
        (
            visibility,
            is_var,
            name.to_string(),
            ty.to_string(),
            default.map(str::to_string),
        )
    };
    assert_eq!(
        fields(0),
        vec![
            field(None, false, "count", "Int", Some("0")),
            field(None, true, "title", "String", Some("\"untitled\"")),
        ]
    );
    assert_eq!(
        fields(1),
        vec![
            field(
                Some(Visibility::Private),
                false,
                "id",
                "Int",
                Some("nextId()")
            ),
            field(
                None,
                false,
                "done",
                "MutableState<Boolean>",
                Some("mutableStateOf(false)")
            ),
            field(None, false, "title", "String", None),
        ]
    );
    assert_eq!(
        fields(2),
        vec![
            field(None, false, "x", "Int", Some("0")),
            field(None, false, "y", "Int", Some("x")),
        ]
    );
}

/// syntax: "Defaults on payloads and untyped fields rejected" (D1 of `struct-field-defaults`).
#[test]
fn defaults_on_payloads_and_untyped_fields_rejected() {
    for (source, message) in [
        ("enum E { A(n: Int = 1) }\n", "An enum payload is a type"),
        (
            "enum E { A(Int = 1) }\n",
            "An enum payload has no default value",
        ),
        (
            "struct S { val n = 1 }\n",
            "A struct field declares its type",
        ),
        ("struct S(val n = 1)\n", "A struct field declares its type"),
    ] {
        let error = prism_parser::parse_source(source).expect_err(source);
        assert_eq!(error.code, "E2001", "{}", source);
        assert!(
            error.message.contains(message),
            "{}: {}",
            source,
            error.message
        );
    }
}

// --- kotlin-spellings: annotations (D4, D5) ---

/// `annotations` as written.
fn written(annotations: &[Annotation]) -> Vec<String> {
    annotations.iter().map(Annotation::to_string).collect()
}

/// The only function of `src`.
fn only_function(src: &str) -> FunctionDecl {
    match parse(src).declarations.remove(0) {
        Declaration::Function(function) => function,
        other => panic!("expected a function, got {:?}", other),
    }
}

/// Scenario "Annotations with arguments".
#[test]
fn annotations_with_arguments() {
    let file = parse(concat!(
        "@OptIn(ExperimentalMaterial3Api::class)\nfun a() { }\n",
        "@Suppress(\"UNUSED_PARAMETER\", \"unused\") fun b(x: Int) { }\n",
        "@Deprecated(\"Use c\", ReplaceWith(\"c()\")) fun old() { }\n",
        "@Preview(showBackground = true, widthDp = 320)\nfun p() { }\n",
    ));
    let arguments: Vec<Option<&str>> = file
        .declarations
        .iter()
        .map(|declaration| declaration.annotations()[0].arguments.as_deref())
        .collect();
    assert_eq!(
        arguments,
        [
            Some("ExperimentalMaterial3Api::class"),
            Some("\"UNUSED_PARAMETER\", \"unused\""),
            Some("\"Use c\", ReplaceWith(\"c()\")"),
            Some("showBackground = true, widthDp = 320"),
        ]
    );
    assert_eq!(annotation_names(&file.declarations[3]), ["Preview"]);
    // The declaration starts at its annotation.
    assert_eq!(file.declarations[0].span().start, 0);
}

/// Scenario "An argument list directly follows the name".
#[test]
fn an_argument_list_directly_follows_the_name() {
    let function = only_function("fun f(content: @Composable () -> Unit) { }");
    let ty = &function.params[0].ty;
    assert_eq!(written(&ty.annotations), ["@Composable"]);
    assert!(matches!(&ty.kind, TypeKind::Function { params, .. } if params.is_empty()));
    let error = parse_source("@Suppress (\"x\") fun g() { }").unwrap_err();
    assert_eq!(error.code, "E2001");
    assert_eq!((error.span.line, error.span.column), (1, 11));
}

/// Scenario "Annotations on parameters, types, expressions and locals".
#[test]
fn annotations_on_parameters_types_expressions_and_locals() {
    let function = only_function(
        "fun f(@Suppress(\"UNUSED_PARAMETER\") x: Int, y: @Suppress(\"x\") Int) { @Suppress(\"UNUSED_VARIABLE\") val z = @Suppress(\"x\") y + 1; g(@Suppress(\"x\") z) }",
    );
    assert_eq!(
        written(&function.params[0].annotations),
        ["@Suppress(\"UNUSED_PARAMETER\")"]
    );
    assert!(function.params[0].ty.annotations.is_empty());
    assert!(function.params[1].annotations.is_empty());
    assert_eq!(
        written(&function.params[1].ty.annotations),
        ["@Suppress(\"x\")"]
    );
    // The parameter and the type start at their annotation.
    assert_eq!(function.params[0].span.column, 7);
    assert_eq!(function.params[1].ty.span.column, 48);
    let Some(FunctionBody::Block(body)) = &function.body else {
        panic!("expected a block body");
    };
    let local = &body.statements[0];
    assert_eq!(
        written(&local.annotations),
        ["@Suppress(\"UNUSED_VARIABLE\")"]
    );
    let StatementKind::Local { initializer, .. } = &local.kind else {
        panic!("expected a local, got {:?}", local.kind);
    };
    // The annotation binds as a prefix operator: it annotates `y`, not the sum.
    assert!(initializer.annotations().is_empty());
    let ExprKind::Binary { left, .. } = &initializer.kind else {
        panic!("expected a sum, got {:?}", initializer.kind);
    };
    assert_eq!(written(left.annotations()), ["@Suppress(\"x\")"]);
    assert!(matches!(&left.kind, ExprKind::Ident(name) if name == "y"));
    let ExprKind::Call { args, .. } = &body.tail.as_ref().expect("a tail").kind else {
        panic!("expected a call");
    };
    assert_eq!(written(args[0].value.annotations()), ["@Suppress(\"x\")"]);
    // The annotated expression's own span starts after its annotations.
    assert_eq!(&"g(@Suppress(\"x\") z)"[17..18], "z");
    assert_eq!(args[0].value.span.end - args[0].value.span.start, 1);
}

/// Annotations before an expression: postfix operators bind tighter, parentheses add up, and
/// several stand in a row.
#[test]
fn expression_annotations_bind_as_prefix_operators() {
    let call = expr_body("fun f() = @A @B(1) a.b(c) + d");
    let ExprKind::Binary { left, right, .. } = &call.kind else {
        panic!("expected a sum, got {:?}", call.kind);
    };
    assert_eq!(written(left.annotations()), ["@A", "@B(1)"]);
    assert!(matches!(left.kind, ExprKind::Call { .. }));
    assert!(right.annotations().is_empty());
    let nested = expr_body("fun f() = @A (@B x)");
    assert_eq!(written(nested.annotations()), ["@A", "@B"]);
    let lambda = expr_body("fun f() = @Suppress(\"x\") { 1 }");
    assert_eq!(written(lambda.annotations()), ["@Suppress(\"x\")"]);
    assert!(matches!(lambda.kind, ExprKind::Closure { .. }));
}

/// Scenario "Annotations on accessors".
#[test]
fn annotations_on_accessors() {
    let file = parse(concat!(
        "val Int.twice: Int @Suppress(\"x\") get() = this * 2\n",
        "var Counter.count: Int\n    @Deprecated(\"old\") get() = n\n    @Suppress(\"x\") set(value) { n = value }\n",
        "val Int.plain: Int get() = 1\n",
        "@Stable fun next() { }\n",
    ));
    let [Declaration::ExtensionProperty(twice), Declaration::ExtensionProperty(count), Declaration::ExtensionProperty(plain), Declaration::Function(next)] =
        &file.declarations[..]
    else {
        panic!(
            "expected three properties and a function, got {:?}",
            file.declarations
        );
    };
    assert_eq!(
        written(&twice.getter.as_ref().expect("a getter").annotations),
        ["@Suppress(\"x\")"]
    );
    assert_eq!(
        written(&count.getter.as_ref().expect("a getter").annotations),
        ["@Deprecated(\"old\")"]
    );
    assert_eq!(
        written(&count.setter.as_ref().expect("a setter").annotations),
        ["@Suppress(\"x\")"]
    );
    // An annotation after a getter that no accessor follows is the next declaration's.
    assert!(plain
        .getter
        .as_ref()
        .expect("a getter")
        .annotations
        .is_empty());
    assert!(plain.annotations.is_empty());
    assert_eq!(written(&next.annotations), ["@Stable"]);
}

/// Scenario "Use-site targets".
#[test]
fn use_site_targets() {
    let file = parse(concat!(
        "@get:JvmName(\"twice\") val Int.twice: Int get() = this * 2\n",
        "struct S(@field:JvmField val n: Int)\n",
    ));
    let annotation = &file.declarations[0].annotations()[0];
    assert_eq!(
        (annotation.target.as_deref(), annotation.name.as_str()),
        (Some("get"), "JvmName")
    );
    let Declaration::Struct(structure) = &file.declarations[1] else {
        panic!("expected a struct");
    };
    let annotation = &structure.fields[0].annotations[0];
    assert_eq!(
        (annotation.target.as_deref(), annotation.name.as_str()),
        (Some("field"), "JvmField")
    );
}

/// Scenario "File annotations".
#[test]
fn file_annotations() {
    let file =
        parse("@file:Suppress(\"unused\")\n@file:JvmName(\"Utils\")\npackage demo\nfun f() { }\n");
    assert_eq!(
        written(&file.annotations),
        ["@file:Suppress(\"unused\")", "@file:JvmName(\"Utils\")"]
    );
    assert_eq!(file.package.as_ref().expect("a package").path, ["demo"]);
    assert!(file.declarations[0].annotations().is_empty());
    // Without a package line, the file's annotations still come before its declarations'.
    let file = parse("@file:Suppress(\"unused\")\n@Stable fun f() { }\n");
    assert_eq!(written(&file.annotations), ["@file:Suppress(\"unused\")"]);
    assert_eq!(annotation_names(&file.declarations[0]), ["Stable"]);
}

/// Every annotation of a file is listed once, in source order, wherever it stands; one read
/// by a rewound attempt at a type-argument list is not listed twice.
#[test]
fn a_file_lists_its_annotation_uses() {
    let file = parse(concat!(
        "@file:Suppress(\"a\")\n",
        "@Stable struct S(@field:JvmField val n: Int)\n",
        "@Preview fun f(@Suppress(\"b\") x: @Stable Int) { @OptIn(A::class) val y = @Suppress(\"c\") x; val z = x < @Immutable y }\n",
        "val Int.twice: Int @Deprecated(\"d\") get() = this * 2\n",
    ));
    let names: Vec<&str> = file
        .annotation_uses
        .iter()
        .map(|annotation| annotation.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "Suppress",
            "Stable",
            "JvmField",
            "Preview",
            "Suppress",
            "Stable",
            "OptIn",
            "Suppress",
            "Immutable",
            "Deprecated"
        ]
    );
}

/// Scenario "Malformed arguments and file annotations rejected", and the library's
/// annotations keeping their place and their form.
#[test]
fn malformed_arguments_and_file_annotations_rejected() {
    for (source, message) in [
        (
            "@Suppress(\"x\" fun f() { }",
            "Expected ')' to close the arguments of '@Suppress'",
        ),
        (
            "package demo\n@file:Suppress(\"x\")\nfun g() { }",
            "A '@file:' annotation comes first",
        ),
        (
            "@Stable @file:Suppress(\"x\")\nfun g() { }",
            "A '@file:' annotation comes first",
        ),
        ("fun h() { val x = 1 @Suppress(\"x\") }", ""),
        ("fun h() { @Suppress(\"x\") }", ""),
        ("fun h(x: @Suppress(\"x\")) { }", ""),
        (
            "@Keeper() struct A(val n: Int)",
            "'@Keeper' takes no arguments and no use-site target",
        ),
        (
            "@get:Keeper struct A(val n: Int)",
            "'@Keeper' takes no arguments and no use-site target",
        ),
        (
            "fun f(@Keeper x: Int) { }",
            "'@Keeper' is written only before a top-level declaration",
        ),
        (
            "fun f(x: @TrackCaller Int) { }",
            "'@TrackCaller' is written only before",
        ),
        (
            "fun f() { g(@Embedded 1) }",
            "'@Embedded' is written only before",
        ),
        (
            "val Int.a: Int @ObservableRead get() = 1",
            "'@ObservableRead' is written only before",
        ),
    ] {
        let error = parse_source(source).unwrap_err();
        assert_eq!(error.code, "E2001", "{}", source);
        assert!(
            error.message.contains(message),
            "{}: {}",
            source,
            error.message
        );
    }
}

// --- kotlin-spellings: `@Composable` (D1, D6, D7) ---

/// Scenario "Composable function declared by its annotation".
#[test]
fn composable_function_declared_by_its_annotation() {
    let file = parse(concat!(
        "@Composable\nfun CounterScreen() { }\n",
        "@Composable private fun Row(count: Int) { }\n",
        "@OptIn(ExperimentalMaterial3Api::class)\n@Composable\nfun FeedScreen() { }\n",
        "compose fun Old() { }\n",
    ));
    let functions: Vec<&FunctionDecl> = file
        .declarations
        .iter()
        .map(|declaration| match declaration {
            Declaration::Function(function) => function,
            other => panic!("expected a function, got {:?}", other),
        })
        .collect();
    assert!(functions.iter().all(|function| function.is_compose));
    assert_eq!(written(&functions[0].annotations), ["@Composable"]);
    assert_eq!(functions[1].visibility, Visibility::Private);
    assert_eq!(
        written(&functions[2].annotations),
        ["@OptIn(ExperimentalMaterial3Api::class)", "@Composable"]
    );
    // The modifier leaves no annotation: the tree keeps the spelling written.
    assert!(functions[3].annotations.is_empty());
    // Apart from the annotation, the two spellings are the same declaration.
    let mut annotated = only_function("@Composable fun A(n: Int) { }");
    let mut modified = only_function("compose fun A(n: Int) { }");
    annotated.annotations.clear();
    for function in [&mut annotated, &mut modified] {
        function.span = Span::dummy();
        function.params[0].span = Span::dummy();
        function.params[0].ty.span = Span::dummy();
        if let Some(FunctionBody::Block(block)) = &mut function.body {
            block.span = Span::dummy();
            block.close_brace = Span::dummy();
        }
    }
    assert_eq!(annotated, modified);
}

/// Scenario "Both composable spellings on one declaration rejected".
#[test]
fn both_composable_spellings_on_one_declaration_rejected() {
    for (source, message) in [
        (
            "@Composable compose fun A() { }",
            "'@Composable' and 'compose' mean the same",
        ),
        (
            "@Composable @Composable fun B() { }",
            "'@Composable' is written once",
        ),
        (
            "fun f(c: @Composable @Composable () -> Unit) { }",
            "'@Composable' is written once",
        ),
    ] {
        let error = parse_source(source).unwrap_err();
        assert_eq!(error.code, "E2001", "{}", source);
        assert!(
            error.message.contains(message),
            "{}: {}",
            source,
            error.message
        );
    }
}

/// The function type of the parameter `index` of the only function of `src`, through a
/// nullable: whether it is composable, whether it has a receiver, and whether it is nullable.
fn function_parameter(function: &FunctionDecl, index: usize) -> (bool, bool, bool) {
    let ty = &function.params[index].ty;
    let (kind, nullable) = match &ty.kind {
        TypeKind::Nullable(inner) => (&inner.kind, true),
        kind => (kind, false),
    };
    match kind {
        TypeKind::Function {
            is_compose,
            receiver,
            ..
        } => (*is_compose, receiver.is_some(), nullable),
        other => panic!("expected a function type, got {:?}", other),
    }
}

/// Scenario "Composable function types by annotation".
#[test]
fn composable_function_types_by_annotation() {
    let column = only_function("fun Column(content: @Composable ColumnScope.() -> Unit) { }");
    assert_eq!(function_parameter(&column, 0), (true, true, false));
    assert_eq!(written(&column.params[0].ty.annotations), ["@Composable"]);
    let button = only_function(
        "fun Button(onClick: () -> Unit, content: @Composable RowScope.() -> Unit) { }",
    );
    assert_eq!(function_parameter(&button, 0), (false, false, false));
    assert_eq!(function_parameter(&button, 1), (true, true, false));
    // `@Composable (() -> Unit)?` marks the function type under the nullable, and keeps the
    // annotation where it is written, on the nullable type.
    let field = only_function("fun Field(label: @Composable (() -> Unit)? = null) { }");
    assert_eq!(function_parameter(&field, 0), (true, false, true));
    assert_eq!(written(&field.params[0].ty.annotations), ["@Composable"]);
    let later = only_function("fun later(f: escaping @Composable () -> Unit) { }");
    assert_eq!(function_parameter(&later, 0), (true, false, false));
    assert_eq!(later.params[0].kind, ParameterKind::Escaping);
    let slot = only_function("fun slot(s: (@Composable () -> Unit)?) { }");
    assert_eq!(function_parameter(&slot, 0), (true, false, true));
    assert!(slot.params[0].ty.annotations.is_empty());
    // The type's text is one, whichever spelling wrote it.
    let modified = only_function("fun Column(content: compose ColumnScope.() -> Unit) { }");
    assert_eq!(
        column.params[0].ty.to_string(),
        modified.params[0].ty.to_string()
    );
}

/// Scenario "Composable lambdas and getters by annotation".
#[test]
fn composable_lambdas_and_getters_by_annotation() {
    let body = block_body("fun f() { val content = @Composable { Item() } }");
    let StatementKind::Local { initializer, .. } = &body.statements[0].kind else {
        panic!("expected a local");
    };
    assert!(initializer.is_composable_lambda());
    let plain = expr_body("fun f() = @Suppress(\"x\") { 1 }");
    assert!(!plain.is_composable_lambda());
    let file = parse(
        "val Theme.accent: Int\n    @Composable get() = base\nval Theme.plain: Int get() = base\n",
    );
    let [Declaration::ExtensionProperty(accent), Declaration::ExtensionProperty(plain)] =
        &file.declarations[..]
    else {
        panic!("expected two properties");
    };
    assert!(accent.getter.as_ref().expect("a getter").is_compose);
    assert!(accent.getter_function().expect("a getter").is_compose);
    assert!(!plain.getter.as_ref().expect("a getter").is_compose);
    assert!(!plain.getter_function().expect("a getter").is_compose);
}

/// Scenario "Misplaced composable annotation rejected".
#[test]
fn misplaced_composable_annotation_rejected() {
    for source in [
        "@Composable struct A(val n: Int)",
        "@Composable enum E { A }",
        "@Composable val x = 1",
        "@Composable val Int.a: Int get() = 1",
        "fun f(@Composable x: Int) { }",
        "fun g(x: @Composable Int) { }",
        "fun g(x: @Composable Int?) { }",
        "fun g(x: @Composable (Int)?) { }",
        "fun h(x: @Composable compose () -> Unit) { }",
        "fun h(x: @Composable (compose () -> Unit)?) { }",
        "@Composable(\"x\") fun i() { }",
        "@get:Composable fun i() { }",
        "fun j() { val n = @Composable 1 }",
        "fun j() { @Composable val n = { } }",
        "struct S(@Composable val f: () -> Unit)",
        "@file:Composable\nfun k() { }",
        "var Counter.count: Int @Composable get() = n set(value) { n = value }",
        "var Counter.count: Int get() = n @Composable set(value) { n = value }",
    ] {
        let error = parse_source(source).unwrap_err();
        assert_eq!(error.code, "E2001", "{}", source);
        assert!(
            error.message.contains("@Composable"),
            "{}: {}",
            source,
            error.message
        );
    }
}

// --- kotlin-spellings: `const val` (D9) ---

/// The top-level values of `src`: name, visibility, whether constant, and whether typed.
fn values(src: &str) -> Vec<(String, Visibility, bool, bool)> {
    parse(src)
        .declarations
        .iter()
        .map(|declaration| match declaration {
            Declaration::Var(value) => (
                value.name.clone(),
                value.visibility,
                value.is_const,
                value.ty.is_some(),
            ),
            other => panic!("expected a value, got {:?}", other),
        })
        .collect()
}

/// Scenario "Const values parse".
#[test]
fn const_values_parse() {
    assert_eq!(
        values(concat!(
            "private const val Me = \"You\"\n",
            "const val MaxNameLength = 30\n",
            "public const val Ratio: Double = 1.5\n",
            "@Suppress(\"unused\") package const val Shared: Int = 1\n",
            "val plain = 1\n",
        )),
        [
            ("Me".to_string(), Visibility::Private, true, false),
            (
                "MaxNameLength".to_string(),
                Visibility::Private,
                true,
                false
            ),
            ("Ratio".to_string(), Visibility::Public, true, true),
            ("Shared".to_string(), Visibility::Package, true, true),
            ("plain".to_string(), Visibility::Private, false, false),
        ]
    );
    // The declaration starts at its first modifier.
    let file = parse("const val A = 1\nprivate const val B = 2\n");
    assert_eq!(file.declarations[0].span().column, 1);
    assert_eq!(file.declarations[1].span().column, 1);
}

/// Scenario "const as an identifier".
#[test]
fn const_as_an_identifier() {
    parse("fun const(const: Int): Int = const");
    parse("fun f() { val const = 1; g(const = const) }");
    parse("fun f() { x.const() }");
    parse("val const = 1\nval other = const\n");
    parse("struct const(val const: Int)");
}

/// Scenario "const on another declaration rejected".
#[test]
fn const_on_another_declaration_rejected() {
    for source in [
        "const fun f() { }",
        "const struct S(val n: Int)",
        "const enum E { A }",
        "const val Int.twice: Int get() = this * 2",
        "const private val A = 1",
        "const const val A = 1",
        "const var x = 1",
        "const compose fun F() { }",
        "context(s: Int) const val A = 1",
    ] {
        let error = parse_source(source).unwrap_err();
        assert_eq!(error.code, "E2001", "{}", source);
        assert!(
            error.message.contains("'const' marks a top-level 'val'"),
            "{}: {}",
            source,
            error.message
        );
    }
    // In a body `const` is a name, and no modifier of a local.
    assert_eq!(
        parse_source("fun g() { const val x = 1 }")
            .unwrap_err()
            .code,
        "E2001"
    );
}

/// syntax: "The import forms": a root-anchored import and a sibling import, each naming a file.
#[test]
fn the_import_forms() {
    let file = parse("import /a/b\nimport b\nfun main() {}");
    let forms: Vec<(bool, Vec<String>)> = file
        .imports
        .iter()
        .map(|import| (import.is_root, import.path.clone()))
        .collect();
    assert_eq!(
        forms,
        vec![
            (true, vec!["a".to_string(), "b".to_string()]),
            (false, vec!["b".to_string()]),
        ]
    );
    let printed: Vec<String> = file.imports.iter().map(ImportDecl::path_string).collect();
    assert_eq!(printed, ["/a/b", "b"]);
}

/// syntax: "Malformed imports rejected": an import names one file, so a star import and an
/// alias are syntax errors, each with a message that says so.
#[test]
fn malformed_imports_rejected() {
    for source in ["import a.b.*", "import *", "import /a/b.*"] {
        let error = parse_source(source).expect_err(source);
        assert_eq!(error.code, "E2001", "{}", source);
        assert!(
            error.message.contains("an import names one file"),
            "{}: {}",
            source,
            error.message
        );
    }
    for source in ["import a.b.C as D", "import /a/b as c", "import b as c"] {
        let error = parse_source(source).expect_err(source);
        assert_eq!(error.code, "E2001", "{}", source);
        assert!(
            error.message.contains("an import takes no alias"),
            "{}: {}",
            source,
            error.message
        );
    }
    // A path that is neither form names the imports to write: the file before a name that
    // starts with a capital, a declaration by Kotlin's convention.
    for (source, root, sibling) in [
        ("import a.b.C", "'import /a/b'", "'import b'"),
        ("import a.b.c", "'import /a/b/c'", "'import c'"),
        ("import /a.b", "'import /a/b'", "'import b'"),
        ("import a/b", "'import /a/b'", "'import b'"),
    ] {
        let error = parse_source(source).expect_err(source);
        assert_eq!(error.code, "E2001", "{}", source);
        assert!(
            error.message.contains("an import names a file")
                && error.message.contains(root)
                && error.message.contains(sibling),
            "{}: {}",
            source,
            error.message
        );
    }
}

/// syntax: "The word as stays an identifier": only an `as` on an import's own line is the
/// alias an import does not take.
#[test]
fn the_word_as_stays_an_identifier() {
    let file = parse("fun f(as: Int): Int = as + 1");
    let Declaration::Function(function) = &file.declarations[0] else {
        panic!("a function");
    };
    assert_eq!(function.params[0].name, "as");
    let file = parse("import /a/b\nval as: Int = 1");
    assert_eq!(file.imports.len(), 1);
    assert_eq!(file.declarations.len(), 1);
}

/// The text a span covers in `source`.
fn spanned(source: &str, span: Span) -> &str {
    &source[span.start..span.end]
}

/// syntax: "The grouped forms": a group after a root-anchored directory, after the root, and
/// alone is one import per name, in written order, each located at its name and recording its
/// whole line (D1 and D2 of `grouped-imports`).
#[test]
fn the_grouped_forms() {
    let source = "import /a/b/{c, d}\nimport /{e, f}\nimport {g, h}\nfun main() {}";
    let file = parse(source);
    let printed: Vec<String> = file.imports.iter().map(ImportDecl::path_string).collect();
    assert_eq!(printed, ["/a/b/c", "/a/b/d", "/e", "/f", "g", "h"]);
    let names: Vec<&str> = file
        .imports
        .iter()
        .map(|import| spanned(source, import.span))
        .collect();
    assert_eq!(names, ["c", "d", "e", "f", "g", "h"]);
    let lines: Vec<&str> = file
        .imports
        .iter()
        .map(|import| spanned(source, import.group.expect("a grouped import")))
        .collect();
    assert_eq!(
        lines,
        [
            "import /a/b/{c, d}",
            "import /a/b/{c, d}",
            "import /{e, f}",
            "import /{e, f}",
            "import {g, h}",
            "import {g, h}",
        ]
    );
    // A plain line records no group, and is located at the whole line.
    let file = parse("import /a/b\nfun main() {}");
    assert_eq!(file.imports[0].group, None);
    assert_eq!(spanned("import /a/b", file.imports[0].span), "import /a/b");
}

/// syntax: "A group over several lines": the braces may hold line breaks and a trailing comma.
#[test]
fn a_group_over_several_lines() {
    let file = parse("import /prism/compose/material3/{\n    button,\n    text,\n}\nfun main() {}");
    let printed: Vec<String> = file.imports.iter().map(ImportDecl::path_string).collect();
    assert_eq!(
        printed,
        [
            "/prism/compose/material3/button",
            "/prism/compose/material3/text"
        ]
    );
    assert_eq!(file.declarations.len(), 1);
}

/// syntax: "A group of one and a repeated name": each name is one import, as written.
#[test]
fn a_group_of_one_and_a_repeated_name() {
    let printed = |source: &str| -> Vec<String> {
        parse(source)
            .imports
            .iter()
            .map(ImportDecl::path_string)
            .collect()
    };
    assert_eq!(printed("import /a/{b}"), ["/a/b"]);
    assert_eq!(printed("import /a/{b, b}"), ["/a/b", "/a/b"]);
}

/// syntax: "Malformed groups rejected": each malformed group is `E2001` at the token that is
/// wrong, with a message that says what a group is.
#[test]
fn malformed_groups_rejected() {
    for (source, wrong, message) in [
        (
            "import /a/{}",
            "}",
            "an import group names at least one file",
        ),
        (
            "import /a/{b/c}",
            "/",
            "each name of an import group is one file",
        ),
        (
            "import /a/{b.c}",
            ".",
            "each name of an import group is one file",
        ),
        (
            "import /a/{b, {c}}",
            "{",
            "each name of an import group is one file",
        ),
        (
            "import /a/{..}",
            "..",
            "import paths cannot contain '.' or '..'",
        ),
        ("import /a/{*}", "*", "there is no star import"),
        ("import a/{b}", "/", "an import names a file"),
        (
            "import /a/{b}/c",
            "/",
            "an import group ends its import line",
        ),
        ("import /a/{b} as c", "as", "an import takes no alias"),
        ("import /a/{b as c}", "as", "an import takes no alias"),
        (
            "import /a/{b, c\nfun main() {}",
            "fun",
            "expected ',' or '}' in an import group",
        ),
        // The word `as` on the next line is a name missing its comma, not an alias that the
        // group would accept as one more name.
        (
            "import /a/{b\nas}",
            "as",
            "expected ',' or '}' in an import group",
        ),
    ] {
        let error = parse_source(source).expect_err(source);
        assert_eq!(error.code, "E2001", "{}", source);
        assert!(
            error.message.contains(message),
            "{}: {}",
            source,
            error.message
        );
        assert_eq!(spanned(source, error.span), wrong, "{}", source);
    }
}

/// syntax: "Internal declarations and fields".
#[test]
fn internal_declarations_and_fields() {
    let file = parse(
        "internal fun helper(): Int = 1\ninternal val limit: Int = 3\n\
         internal struct NodeId : Copy { internal val word: Int }\n\
         internal enum Mode { On }\ninternal val Int.twice: Int get() = this * 2\n\
         struct Short(internal val n: Int, internal var m: Int)",
    );
    for declaration in &file.declarations[..5] {
        assert_eq!(declaration.visibility(), Visibility::Internal);
    }
    let Declaration::Struct(node) = &file.declarations[2] else {
        panic!("a struct");
    };
    assert_eq!(node.fields[0].visibility, Some(Visibility::Internal));
    let Declaration::Struct(short) = &file.declarations[5] else {
        panic!("a struct");
    };
    assert_eq!(short.visibility, Visibility::Private);
    assert!(short
        .fields
        .iter()
        .all(|field| field.visibility == Some(Visibility::Internal)));
    assert_eq!(Visibility::Internal.to_string(), "internal");
}

/// syntax: "The word internal stays an identifier".
#[test]
fn the_word_internal_stays_an_identifier() {
    let file = parse(
        "fun f(internal: Int): Int = internal + 1\nstruct Flags(internal: Int)\n\
         struct Wide { val internal: Int }",
    );
    let Declaration::Function(function) = &file.declarations[0] else {
        panic!("a function");
    };
    assert_eq!(function.params[0].name, "internal");
    let Declaration::Struct(flags) = &file.declarations[1] else {
        panic!("a struct");
    };
    assert_eq!(flags.fields[0].name, "internal");
    assert_eq!(flags.fields[0].visibility, None);
}

/// syntax: "Two visibility modifiers rejected".
#[test]
fn two_visibility_modifiers_rejected() {
    for source in [
        "public internal fun f(): Int = 1",
        "internal public fun f(): Int = 1",
        "internal internal fun f(): Int = 1",
        "private internal val x: Int = 1",
        "struct S(internal private val n: Int)",
        "struct S(public internal val n: Int)",
    ] {
        let error = parse_source(source).expect_err(source);
        assert_eq!(error.code, "E2001", "{}", source);
    }
}

/// syntax: "Parsing a declared subject".
#[test]
fn parsing_a_declared_subject() {
    let body = expr_body("fun f(): Int = when (val s = find()) { null -> 0; else -> 1 }\n");
    let ExprKind::When {
        subject,
        target,
        branches,
    } = &body.kind
    else {
        panic!("expected a when expression");
    };
    let subject = subject.as_ref().expect("a subject declaration");
    assert_eq!(subject.name, "s");
    assert_eq!(subject.ty, None);
    assert!(matches!(
        target.as_ref().expect("an initializer").kind,
        ExprKind::Call { .. }
    ));
    assert_eq!(branches.len(), 2);
    assert_eq!(body.to_string(), "when (val s = find()) { ... 2 branches }");

    let body = expr_body("fun g(): Int = when (val n: Int? = pick()) { null -> 0; else -> 1 }\n");
    let ExprKind::When {
        subject,
        target,
        branches,
    } = &body.kind
    else {
        panic!("expected a when expression");
    };
    let subject = subject.as_ref().expect("a subject declaration");
    assert_eq!(subject.name, "n");
    assert_eq!(
        subject.ty.as_ref().map(ToString::to_string).as_deref(),
        Some("Int?")
    );
    assert!(target.is_some());
    assert_eq!(branches.len(), 2);

    // A `when` without a declaration has none.
    let body = expr_body("fun h(x: Int): Int = when (x) { else -> 1 }\n");
    assert!(matches!(&body.kind, ExprKind::When { subject: None, .. }));
}

/// syntax: "Malformed subject declarations rejected".
#[test]
fn malformed_subject_declarations_rejected() {
    for source in [
        "fun f(): Int { return when (var s = find()) { else -> 1 } }",
        "fun f(): Int { return when (val s) { else -> 1 } }",
        "fun f(): Int { return when (val (a, b) = pair()) { else -> 1 } }",
    ] {
        let error = parse_source(source).expect_err(source);
        assert_eq!(error.code, "E2001", "{}", source);
        assert!(
            error
                .message
                .contains("A 'when' subject declares one 'val' with an initializer"),
            "{}: {}",
            source,
            error.message
        );
    }
}

// --- Type tests and casts (`uniform-words` D7 and D8)

/// The operand and the type, as written, of a type test, with whether it is negated.
#[track_caller]
fn type_test(e: &Expr) -> (&Expr, String, bool) {
    match &e.kind {
        ExprKind::TypeTest { expr, ty, negated } => (expr, ty.to_string(), *negated),
        other => panic!("expected a type test, got {:?}", other),
    }
}

/// The operand and the type, as written, of a cast, with whether it is safe.
#[track_caller]
fn cast(e: &Expr) -> (&Expr, String, bool) {
    match &e.kind {
        ExprKind::Cast { expr, ty, safe } => (expr, ty.to_string(), *safe),
        other => panic!("expected a cast, got {:?}", other),
    }
}

#[track_caller]
fn binary(e: &Expr) -> (BinaryOp, &Expr, &Expr) {
    match &e.kind {
        ExprKind::Binary { op, left, right } => (*op, left, right),
        other => panic!("expected a binary operator, got {:?}", other),
    }
}

/// syntax: "Type tests and casts parse".
#[test]
fn type_tests_and_casts_parse() {
    let body = expr_body("fun f(x: Any, y: Any?): Boolean = x is Double && y !is Char");
    let (op, left, right) = binary(&body);
    assert_eq!(op, BinaryOp::And);
    let (operand, ty, negated) = type_test(left);
    assert_eq!(
        (ident(operand), ty.as_str(), negated),
        ("x", "Double", false)
    );
    let (operand, ty, negated) = type_test(right);
    assert_eq!((ident(operand), ty.as_str(), negated), ("y", "Char", true));

    let body = expr_body("fun g(x: Any): Double = x as Double");
    let (operand, ty, safe) = cast(&body);
    assert_eq!((ident(operand), ty.as_str(), safe), ("x", "Double", false));
    // The cast spans its operand and its type.
    assert_eq!(body.span.end - body.span.start, "x as Double".len());

    let body = expr_body("fun h(x: Any?): Char? = x as? Char");
    let (operand, ty, safe) = cast(&body);
    assert_eq!((ident(operand), ty.as_str(), safe), ("x", "Char", true));
    // `as?` is `as` directly followed by `?`; the type may be nullable itself.
    let body = expr_body("fun h(x: Any?): Char? = x as? Char?");
    assert_eq!(cast(&body).1, "Char?");
    let body = expr_body("fun h(x: Any?): Boolean = x !is Char?");
    assert_eq!(type_test(&body).1, "Char?");
}

/// syntax: "A test or cast without a type rejected".
#[test]
fn a_test_or_cast_without_a_type_rejected() {
    for (source, operator, found) in [
        ("fun f(x: Any): Boolean = x is 1", "is", "1"),
        ("fun f(x: Any): Boolean = x !is 1", "!is", "1"),
        ("fun g(x: Any): Double = x as", "as", "<EOF>"),
        ("fun g(x: Any): Double? = x as? )", "as?", ")"),
        // A `?` apart from `as` is no safe cast, and starts no type.
        ("fun g(x: Any): Double? = x as ? Double", "as", "?"),
    ] {
        let error = parse_source(source).expect_err(source);
        assert_eq!(error.code, "E2001", "{}", source);
        let expected = format!("Expected a type after '{}'", operator);
        assert!(
            error.message.contains(&expected) && error.message.contains(found),
            "{}: {}",
            source,
            error.message
        );
    }
    // The error is at the token after the operator.
    let error = parse_source("fun f(x: Any): Boolean = x is 1").expect_err("no type");
    assert_eq!(error.span.column, 31);
}

/// syntax: "Precedence of casts and tests".
#[test]
fn precedence_of_casts_and_tests() {
    let body = |expression: &str| expr_body(&format!("fun f() = {}", expression));

    // `a * b as Double` is `a * (b as Double)`.
    let product = body("a * b as Double");
    let (op, left, right) = binary(&product);
    assert_eq!((op, ident(left)), (BinaryOp::Mul, "a"));
    assert_eq!(ident(cast(right).0), "b");

    // `-a as Double` is `(-a) as Double`.
    let negated = body("-a as Double");
    let (operand, ty, _) = cast(&negated);
    assert_eq!(ty, "Double");
    assert!(matches!(
        &operand.kind,
        ExprKind::Unary {
            op: UnaryOp::Neg,
            ..
        }
    ));

    // `x as Any as Double` is `(x as Any) as Double`.
    let twice = body("x as Any as Double");
    let (inner, ty, _) = cast(&twice);
    assert_eq!(ty, "Double");
    let (operand, ty, _) = cast(inner);
    assert_eq!((ident(operand), ty.as_str()), ("x", "Any"));

    // `x as? Double ?: 0.0` is `(x as? Double) ?: 0.0`.
    let fallback = body("x as? Double ?: 0.0");
    let (op, left, _) = binary(&fallback);
    assert_eq!(op, BinaryOp::Elvis);
    assert_eq!(cast(left), (cast(left).0, "Double".to_string(), true));

    // `a + b is Double` is `(a + b) is Double`.
    let sum = body("a + b is Double");
    let (operand, ty, negated) = type_test(&sum);
    assert_eq!((ty.as_str(), negated), ("Double", false));
    assert_eq!(binary(operand).0, BinaryOp::Add);

    // `x is Double == true` is `(x is Double) == true`.
    let compared = body("x is Double == true");
    let (op, left, _) = binary(&compared);
    assert_eq!(op, BinaryOp::Eq);
    assert_eq!(ident(type_test(left).0), "x");

    // Tests bind tighter than comparisons and looser than `?:` and ranges.
    let elvis = body("x ?: y is Double");
    assert_eq!(binary(type_test(&elvis).0).0, BinaryOp::Elvis);
    let both = body("x is Double && y as Double > 1.0");
    let (op, left, right) = binary(&both);
    assert_eq!(op, BinaryOp::And);
    type_test(left);
    let (op, left, _) = binary(right);
    assert_eq!(op, BinaryOp::Gt);
    cast(left);
    // Tests chain to the left: the right operand is a type.
    let chained = body("x is A is B");
    assert_eq!(type_test(&chained).1, "B");
    assert_eq!(type_test(type_test(&chained).0).1, "A");
}

/// syntax: "Type arguments after a cast".
#[test]
fn type_arguments_after_a_cast() {
    let body = expr_body("fun f(x: Any): Rc<List<Any?>> = x as Rc<List<Any?>>");
    let (operand, ty, safe) = cast(&body);
    assert_eq!(
        (ident(operand), ty.as_str(), safe),
        ("x", "Rc<List<Any?>>", false)
    );
    // A `<` directly after the type's name starts type arguments, so a comparison of a cast
    // is written with parentheses.
    assert!(parse_source("fun f(x: Any, y: Double): Boolean = x as Double < y").is_err());
    let compared = expr_body("fun f(x: Any, y: Double): Boolean = (x as Double) < y");
    assert_eq!(binary(&compared).0, BinaryOp::Lt);
}

/// syntax: "is and as as names".
#[test]
fn is_and_as_as_names() {
    let statements = block_stmts(
        "fun f(u: User): Int { val (name as n, email) = u; val as = 1; val is = as + n.length; return is }",
    );
    assert_eq!(statements.len(), 4);
    // A destructuring with the entry `name as n`.
    let StatementKind::Destructure { entries, .. } = &statements[0].kind else {
        panic!("expected a destructuring, got {:?}", statements[0].kind);
    };
    assert_eq!(entries.len(), 2);
    // A binding named `as`, and one named `is` whose value is the sum of `as` and `n.length`.
    let StatementKind::Local { name, .. } = &statements[1].kind else {
        panic!("expected a declaration, got {:?}", statements[1].kind);
    };
    assert_eq!(name, "as");
    let StatementKind::Local {
        name, initializer, ..
    } = &statements[2].kind
    else {
        panic!("expected a declaration, got {:?}", statements[2].kind);
    };
    assert_eq!(name, "is");
    let (op, left, right) = binary(initializer);
    assert_eq!((op, ident(left)), (BinaryOp::Add, "as"));
    assert!(matches!(&right.kind, ExprKind::MemberAccess { member, .. } if member == "length"));
    // `is` and `as` are names at the start of an expression, as arguments and as callees.
    let call = expr_body("fun g(is: Int, as: Int): Int = as(is, as)");
    assert!(matches!(&call.kind, ExprKind::Call { args, .. } if args.len() == 2));
}

/// syntax: "A line that starts with as".
#[test]
fn a_line_that_starts_with_as() {
    let statements = block_stmts("fun f(x: Int) {\n    val a = x\n    as(1)\n}");
    assert_eq!(statements.len(), 2);
    // The first line binds `a` to `x`: a cast does not continue onto a new line.
    let StatementKind::Local { initializer, .. } = &statements[0].kind else {
        panic!("expected a declaration, got {:?}", statements[0].kind);
    };
    assert_eq!(ident(initializer), "x");
    // The second is a call of `as`.
    let call = expr_of(&statements[1]);
    assert!(matches!(&call.kind, ExprKind::Call { callee, .. } if ident(callee) == "as"));
    // Neither does a test: `is` on a new line starts a statement.
    let statements = block_stmts("fun f(x: Int) {\n    val a = x\n    is(1)\n}");
    assert_eq!(statements.len(), 2);
}

/// syntax: "A negation of a value named is": `!is` is one token only as an infix operator;
/// where an operand starts, it is `!` before the name `is`, as before type tests existed.
#[test]
fn a_negation_of_a_value_named_is() {
    let body = expr_body("fun f(is: Boolean, x: Any): Boolean = !is || x !is Double");
    let (op, left, right) = binary(&body);
    assert_eq!(op, BinaryOp::Or);
    let ExprKind::Unary { op, expr } = &left.kind else {
        panic!("expected a negation, got {:?}", left.kind);
    };
    assert_eq!((*op, ident(expr)), (UnaryOp::Not, "is"));
    // The negation covers the two characters of `!` and the name after it.
    assert_eq!(
        (left.span.start, left.span.end, expr.span.start),
        (38, 41, 39)
    );
    assert!(matches!(
        &right.kind,
        ExprKind::TypeTest { negated: true, expr, .. } if ident(expr) == "x"
    ));
    // The name is an operand like any other: a callee, a receiver, an argument.
    let call = expr_body("fun g(is: () -> Boolean): Boolean = !is()");
    assert!(matches!(
        &call.kind,
        ExprKind::Unary { op: UnaryOp::Not, expr } if matches!(&expr.kind, ExprKind::Call { .. })
    ));
    let returned = block_stmts("fun h(is: Boolean): Boolean { return !is }");
    assert_eq!(returned.len(), 1);
}

// --- Infix calls of the bit functions (`numeric-tower`)

/// syntax: "Infix calls and their precedence".
#[test]
fn infix_calls_and_their_precedence() {
    for (source, parsed) in [
        // `Expr`'s text parenthesizes every binary expression.
        ("fun f() = 1 shl 2 + 3", "1.shl((2 + 3))"),
        ("fun f() = a and b == c", "(a.and(b) == c)"),
        ("fun f() = a or b xor c", "a.or(b).xor(c)"),
        ("fun f() = -8 shr 1", "(-8).shr(1)"),
    ] {
        let body = expr_body(source);
        assert_eq!(body.to_string(), parsed, "{}", source);
    }
    assert!(expr_body("fun f() = a shl b").is_infix_call());
    assert!(!expr_body("fun f() = a.shl(b)").is_infix_call());
}

// --- Inline functions and parameter modifiers (`shared-function-values` D4)

/// syntax: "Inline functions and parameter modifiers", "Modifier placement", and "Reified rejected".
#[test]
fn inline_functions_and_parameter_modifiers() {
    use prism_ast::{ClassMember, InlineModifier};

    let file = parse(
        "public inline fun <T> runWith(\n\
            body: () -> T,\n\
            noinline kept: (() -> Unit)?,\n\
            crossinline nested: () -> Unit,\n\
        ): T = body()\n\
        public operator inline fun Box.invoke(f: () -> Unit) = f()\n\
        @Composable\n\
        public inline fun helper(f: () -> Unit) = f()\n\
        class C {\n\
            public inline fun apply(f: () -> Unit, noinline g: () -> Unit) = f()\n\
        }\n\
        interface I {\n\
            private inline fun assist(f: () -> Unit) = f()\n\
        }\n\
        fun names(inline: Int, noinline: Int, crossinline: Int, reified: Int): Int {\n\
            val x = inline + noinline + crossinline + reified\n\
            return x\n\
        }\n",
    );
    let Declaration::Function(run_with) = &file.declarations[0] else {
        panic!("expected Function");
    };
    assert!(run_with.is_inline);
    assert_eq!(run_with.params[0].inline_modifier, InlineModifier::None);
    assert_eq!(run_with.params[1].inline_modifier, InlineModifier::Noinline);
    assert_eq!(
        run_with.params[2].inline_modifier,
        InlineModifier::Crossinline
    );

    let Declaration::Function(invoke) = &file.declarations[1] else {
        panic!("expected Function");
    };
    assert!(invoke.is_inline);
    assert!(invoke.is_operator);

    let Declaration::Function(helper) = &file.declarations[2] else {
        panic!("expected Function");
    };
    assert!(helper.is_inline);
    assert!(helper.is_compose);

    let Declaration::Class(class) = &file.declarations[3] else {
        panic!("expected Class");
    };
    let ClassMember::Function(member) = &class.members[0] else {
        panic!("expected member function");
    };
    assert!(member.function.is_inline);
    assert_eq!(
        member.function.params[1].inline_modifier,
        InlineModifier::Noinline
    );

    let Declaration::Class(interface) = &file.declarations[4] else {
        panic!("expected Interface");
    };
    let ClassMember::Function(member) = &interface.members[0] else {
        panic!("expected interface private inline member");
    };
    assert!(member.function.is_inline);

    // Misplaced modifiers all reject with E2001 (parse error).
    for (source, snippet) in [
        ("fun f(noinline g: () -> Unit) = g()", "inline fun"),
        ("fun f(crossinline g: () -> Unit) = g()", "inline fun"),
        ("inline fun f(noinline x: Int) = x", "function type"),
        ("inline fun f(crossinline x: String) = x", "function type"),
        (
            "inline fun f(noinline crossinline g: () -> Unit) = g()",
            "cannot be combined",
        ),
        (
            "inline fun f(noinline noinline g: () -> Unit) = g()",
            "written once",
        ),
        (
            "inline fun f(vararg noinline g: () -> Unit) = Unit",
            "vararg",
        ),
        ("inline fun <reified T> f(): Unit {}", "reified"),
        ("external inline fun f(g: () -> Unit): Unit", "external"),
        ("inline fun interface Cb { fun run() }", "fun interface"),
        ("inline class Box(val x: Int)", "inline"),
        ("inline struct Pair(val x: Int)", "inline"),
        ("inline val x: Int = 1", "inline"),
        ("class C(noinline val f: () -> Unit)", "inline fun"),
        ("struct S(noinline val f: () -> Unit)", "inline fun"),
        (
            "open class B { open inline fun f(g: () -> Unit) = g() }",
            "final",
        ),
        (
            "abstract class B { abstract inline fun f(g: () -> Unit) }",
            "final",
        ),
        (
            "open class B { open fun f(g: () -> Unit) = g() }\nclass D : B() { override inline fun f(g: () -> Unit) = g() }",
            "final",
        ),
        (
            "interface I { inline fun f(g: () -> Unit) = g() }",
            "private",
        ),
    ] {
        let error = parse_source(source)
            .expect_err(&format!("expected parse error for:\n{}", source));
        assert!(
            error.message.contains(snippet),
            "expected {:?} in {:?} for:\n{}",
            snippet,
            error.message,
            source
        );
    }
}
