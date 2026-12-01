//! Unit tests of the checker, over hand-built declarations and small sources.

use super::TypeChecker;
use crate::error::TypeError;
use crate::scope::{Mutability, Symbol};
use crate::types::{NominalId, Type, TypeDef, TypeParameter};
use prism_abi::{AbiType, ExportedSymbol, FileAbi, PrimKind};
use prism_ast::decl::Declaration;
use prism_ast::expr::{
    BinaryOp, CallArg, Expr, ExprKind, Literal, PatternKind, UnaryOp, WhenBranch, WhenPattern,
};
use prism_ast::module::SourceFile;
use prism_ast::statement::{Block, Statement, StatementKind};
use prism_ast::{Span, TypeMarker, Visibility};
use prism_typed_tree::{Item, ParameterKind};

/// Declares a struct with the given fields in `checker`'s module, returning its type.
fn declare_struct(
    checker: &mut TypeChecker,
    name: &str,
    fields: Vec<(String, bool, Type)>,
) -> Type {
    let id = NominalId::new(checker.module_path.clone(), name);
    checker.types.replace_definition(
        id.clone(),
        TypeDef::Struct {
            parameters: Vec::new(),
            fields,
        },
    );
    checker
        .env
        .define(Symbol::struct_decl(
            id.clone(),
            Visibility::Public,
            None,
            Span::dummy(),
        ))
        .unwrap();
    Type::plain_struct(id)
}

/// Declares an enum with the given variants in `checker`'s module, returning its type.
fn declare_enum(checker: &mut TypeChecker, name: &str, variants: Vec<(String, Vec<Type>)>) -> Type {
    let id = NominalId::new(checker.module_path.clone(), name);
    checker.types.replace_definition(
        id.clone(),
        TypeDef::Enum {
            parameters: Vec::new(),
            variants,
        },
    );
    checker
        .env
        .define(Symbol::enum_decl(
            id.clone(),
            Visibility::Public,
            None,
            Span::dummy(),
        ))
        .unwrap();
    Type::plain_enum(id)
}

/// Infers `e` in `checker`, returning its type.
fn infer(checker: &mut TypeChecker, e: &Expr) -> Type {
    let id = checker.infer_expr(e);
    checker.type_of(id).clone()
}

/// Checks `e` against `expected` in `checker`, returning the type of its node.
fn check(checker: &mut TypeChecker, e: &Expr, expected: &Type) -> Type {
    let id = checker.check_expr(e, expected);
    checker.type_of(id).clone()
}

fn statement(kind: StatementKind) -> Statement {
    Statement::new(kind, Span::dummy())
}

// Helper to wrap expression in Expr
fn value_pattern(value: Expr) -> WhenPattern {
    let span = value.span;
    WhenPattern::Pattern(prism_ast::Pattern::new(PatternKind::Value(value), span))
}

fn expr(kind: ExprKind) -> Expr {
    Expr::new(kind, Span::dummy())
}

/// type-system: "Results of mixed arithmetic": an `Int` plus a `Double` is a `Double` (D5 of
/// `numeric-tower`).
#[test]
fn test_mixed_numeric_operations_take_the_higher_rank() {
    let mut checker = TypeChecker::new(None, "<test>");
    let plus = expr(ExprKind::Binary {
        op: BinaryOp::Add,
        left: Box::new(expr(ExprKind::Literal(Literal::Int(1)))),
        right: Box::new(expr(ExprKind::Literal(Literal::Double(2.0)))),
    });

    let res = infer(&mut checker, &plus);
    assert_eq!(res, Type::Double);
    assert!(checker.errors.is_empty(), "{:?}", checker.errors);
}

#[test]
fn test_char_literal_and_indexing() {
    let mut checker = TypeChecker::new(None, "<test>");
    let char_expr = expr(ExprKind::Literal(Literal::Char('z' as u16)));
    assert_eq!(infer(&mut checker, &char_expr), Type::Char);

    let index_expr = expr(ExprKind::Index {
        target: Box::new(expr(ExprKind::Literal(Literal::String(
            "hello".to_string(),
        )))),
        indices: vec![expr(ExprKind::Literal(Literal::Int(0)))],
    });
    assert_eq!(infer(&mut checker, &index_expr), Type::Char);
}

#[test]
fn test_val_reassignment_rejected_e4003() {
    let mut checker = TypeChecker::new(None, "<test>");
    let init = statement(StatementKind::Local {
        is_var: false,
        name: "x".to_string(),
        ty: Some(prism_ast::types::Type::named("Int", Span::dummy())),
        initializer: expr(ExprKind::Literal(Literal::Int(42))),
        delegate: None,
    });
    checker.check_statement(&init);

    let reassign = statement(StatementKind::Assign {
        target: expr(ExprKind::Ident("x".to_string())),
        value: expr(ExprKind::Literal(Literal::Int(100))),
    });
    checker.check_statement(&reassign);

    assert_eq!(checker.errors.len(), 1);
    assert_eq!(checker.errors[0].code(), "E4003");
}

#[test]
fn test_error_sentinel_suppresses_cascade() {
    let mut checker = TypeChecker::new(None, "<test>");
    // undefined + 1
    let err_expr = expr(ExprKind::Binary {
        op: BinaryOp::Add,
        left: Box::new(expr(ExprKind::Ident("not_found".to_string()))),
        right: Box::new(expr(ExprKind::Literal(Literal::Int(1)))),
    });
    let res = infer(&mut checker, &err_expr);
    assert_eq!(res, Type::Error);
    // Only 1 error (E4001: unresolved symbol), no cascade E4002 error
    assert_eq!(checker.errors.len(), 1);
    assert_eq!(checker.errors[0].code(), "E4001");
}

#[test]
fn test_compose_context_enforcement_e4008() {
    let mut checker = TypeChecker::new(None, "<test>");
    let compose_fn_sym = Symbol::function(
        "MyView",
        Type::function(true, Vec::new(), Type::Unit),
        Visibility::Public,
        None,
        Span::dummy(),
    );
    checker.env.define(compose_fn_sym).unwrap();

    // Calling MyView in non-compose context
    let call = expr(ExprKind::Call {
        callee: Box::new(expr(ExprKind::Ident("MyView".to_string()))),
        type_arguments: Vec::new(),
        args: Vec::new(),
    });
    infer(&mut checker, &call);

    assert_eq!(checker.errors.len(), 1);
    assert_eq!(checker.errors[0].code(), "E4008");
}

#[test]
fn test_when_expression_exhaustiveness_e4009() {
    let mut checker = TypeChecker::new(None, "<test>");
    let when_no_else = expr(ExprKind::When {
        subject: None,
        target: Some(Box::new(expr(ExprKind::Literal(Literal::Int(1))))),
        branches: vec![WhenBranch {
            patterns: vec![value_pattern(expr(ExprKind::Literal(Literal::Int(1))))],
            guard: None,
            body: expr(ExprKind::Literal(Literal::String("one".to_string()))),
            span: Span::dummy(),
        }],
    });
    infer(&mut checker, &when_no_else);

    assert_eq!(checker.errors.len(), 1);
    assert_eq!(checker.errors[0].code(), "E4009");
}

#[test]
fn test_block_unit_and_trailing_expr() {
    let mut checker = TypeChecker::new(None, "<test>");
    let block_empty = expr(ExprKind::Block(Block {
        statements: Vec::new(),
        tail: None,
        span: Span::dummy(),
        close_brace: Span::dummy(),
    }));
    assert_eq!(infer(&mut checker, &block_empty), Type::Unit);

    let block_trailing = expr(ExprKind::Block(Block {
        statements: vec![statement(StatementKind::Local {
            is_var: false,
            name: "a".to_string(),
            ty: None,
            initializer: expr(ExprKind::Literal(Literal::Int(10))),
            delegate: None,
        })],
        tail: Some(Box::new(expr(ExprKind::Ident("a".to_string())))),
        span: Span::dummy(),
        close_brace: Span::dummy(),
    }));
    assert_eq!(infer(&mut checker, &block_trailing), Type::Int);
}

#[test]
fn test_call_signature_mismatch_e4004() {
    let mut checker = TypeChecker::new(None, "<test>");
    let fn_sym = Symbol::function(
        "add",
        Type::function(false, vec![Type::Int, Type::Int], Type::Int),
        Visibility::Public,
        None,
        Span::dummy(),
    );
    checker.env.define(fn_sym).unwrap();

    // Wrong arity
    let call_wrong_arity = expr(ExprKind::Call {
        callee: Box::new(expr(ExprKind::Ident("add".to_string()))),
        type_arguments: Vec::new(),
        args: vec![CallArg {
            name: None,
            value: expr(ExprKind::Literal(Literal::Int(1))),
            span: Span::dummy(),
            is_trailing_lambda: false,
            is_spread: false,
        }],
    });
    infer(&mut checker, &call_wrong_arity);
    assert_eq!(checker.errors.len(), 1);
    assert_eq!(checker.errors[0].code(), "E4004");

    // Wrong argument type
    let call_wrong_type = expr(ExprKind::Call {
        callee: Box::new(expr(ExprKind::Ident("add".to_string()))),
        type_arguments: Vec::new(),
        args: vec![
            CallArg {
                name: None,
                value: expr(ExprKind::Literal(Literal::Int(1))),
                span: Span::dummy(),
                is_trailing_lambda: false,
                is_spread: false,
            },
            CallArg {
                name: None,
                value: expr(ExprKind::Literal(Literal::String("bad".to_string()))),
                span: Span::dummy(),
                is_trailing_lambda: false,
                is_spread: false,
            },
        ],
    });
    infer(&mut checker, &call_wrong_type);
    assert_eq!(checker.errors.len(), 2);
    assert_eq!(checker.errors[1].code(), "E4004");
}

#[test]
fn test_closure_checking_against_fn_type() {
    let mut checker = TypeChecker::new(None, "<test>");
    let closure = expr(ExprKind::Closure {
        params: vec![prism_ast::ClosureParameter {
            name: "n".to_string(),
            ty: None,
            span: Span::dummy(),
            destructured: None,
        }],
        arrow: Some(Span::dummy()),
        body: Block {
            statements: Vec::new(),
            tail: Some(Box::new(expr(ExprKind::Binary {
                op: BinaryOp::Add,
                left: Box::new(expr(ExprKind::Ident("n".to_string()))),
                right: Box::new(expr(ExprKind::Literal(Literal::Int(1)))),
            }))),
            span: Span::dummy(),
            close_brace: Span::dummy(),
        },
    });

    let expected_fn = Type::function(false, vec![Type::Int], Type::Int);

    let checked = check(&mut checker, &closure, &expected_fn);
    assert_eq!(checked, expected_fn);
    assert!(checker.errors.is_empty());
}

#[test]
fn test_when_diverging_branch_with_nothing() {
    let mut checker = TypeChecker::new(None, "<test>");
    checker.in_function = true;
    checker.current_expected_return = Some(Type::Int);
    let when_expr = expr(ExprKind::When {
        subject: None,
        target: Some(Box::new(expr(ExprKind::Literal(Literal::Int(0))))),
        branches: vec![
            WhenBranch {
                patterns: vec![value_pattern(expr(ExprKind::Literal(Literal::Int(0))))],
                guard: None,
                body: expr(ExprKind::Return(
                    None,
                    Some(Box::new(expr(ExprKind::Literal(Literal::Int(99))))),
                )),
                span: Span::dummy(),
            },
            WhenBranch {
                patterns: vec![WhenPattern::Else],
                guard: None,
                body: expr(ExprKind::Literal(Literal::Int(42))),
                span: Span::dummy(),
            },
        ],
    });

    // The 'return' branch has Nothing, so unified type is Int
    let ty = infer(&mut checker, &when_expr);
    assert_eq!(ty, Type::Int);
    assert!(checker.errors.is_empty());
}

#[test]
fn test_struct_instantiation_and_field_access() {
    let mut checker = TypeChecker::new(None, "<test>");
    declare_struct(
        &mut checker,
        "Point",
        vec![
            ("x".to_string(), false, Type::Int),
            ("y".to_string(), true, Type::Int),
        ],
    );

    // Valid positional instantiation
    let call_pos = expr(ExprKind::Call {
        callee: Box::new(expr(ExprKind::Ident("Point".to_string()))),
        type_arguments: Vec::new(),
        args: vec![
            CallArg {
                name: None,
                value: expr(ExprKind::Literal(Literal::Int(10))),
                span: Span::dummy(),
                is_trailing_lambda: false,
                is_spread: false,
            },
            CallArg {
                name: None,
                value: expr(ExprKind::Literal(Literal::Int(20))),
                span: Span::dummy(),
                is_trailing_lambda: false,
                is_spread: false,
            },
        ],
    });
    let res_pos = infer(&mut checker, &call_pos);
    assert!(matches!(res_pos, Type::Struct { ref id, .. } if id.name == "Point"));

    // Valid named field instantiation
    let call_named = expr(ExprKind::Call {
        callee: Box::new(expr(ExprKind::Ident("Point".to_string()))),
        type_arguments: Vec::new(),
        args: vec![
            CallArg {
                name: Some("x".to_string()),
                value: expr(ExprKind::Literal(Literal::Int(10))),
                span: Span::dummy(),
                is_trailing_lambda: false,
                is_spread: false,
            },
            CallArg {
                name: Some("y".to_string()),
                value: expr(ExprKind::Literal(Literal::Int(20))),
                span: Span::dummy(),
                is_trailing_lambda: false,
                is_spread: false,
            },
        ],
    });
    let res_named = infer(&mut checker, &call_named);
    assert!(matches!(res_named, Type::Struct { ref id, .. } if id.name == "Point"));

    // Field access: p.x -> Int
    let field_access = expr(ExprKind::MemberAccess {
        target: Box::new(call_pos),
        member: "x".to_string(),
        is_safe_nav: false,
    });
    assert_eq!(infer(&mut checker, &field_access), Type::Int);

    // Unknown field access: p.z -> E4006
    let unknown_field = expr(ExprKind::MemberAccess {
        target: Box::new(expr(ExprKind::Ident("Point".to_string()))),
        member: "z".to_string(),
        is_safe_nav: false,
    });
    assert_eq!(infer(&mut checker, &unknown_field), Type::Error);
    assert!(checker.errors.iter().any(|e| e.code() == "E4006"));
}

#[test]
fn test_struct_field_mutability_validation_e4003() {
    let mut checker = TypeChecker::new(None, "<test>");
    declare_struct(
        &mut checker,
        "User",
        vec![
            ("id".to_string(), false, Type::Int),
            ("age".to_string(), true, Type::Int),
        ],
    );

    // val u = User(1, 20)
    let init_val = statement(StatementKind::Local {
        is_var: false,
        name: "u".to_string(),
        ty: None,
        initializer: expr(ExprKind::Call {
            callee: Box::new(expr(ExprKind::Ident("User".to_string()))),
            type_arguments: Vec::new(),
            args: vec![
                CallArg {
                    name: None,
                    value: expr(ExprKind::Literal(Literal::Int(1))),
                    span: Span::dummy(),
                    is_trailing_lambda: false,
                    is_spread: false,
                },
                CallArg {
                    name: None,
                    value: expr(ExprKind::Literal(Literal::Int(20))),
                    span: Span::dummy(),
                    is_trailing_lambda: false,
                    is_spread: false,
                },
            ],
        }),
        delegate: None,
    });
    checker.check_statement(&init_val);

    // u.id = 2 -> E4003 (immutable field)
    let assign_val_field = statement(StatementKind::Assign {
        target: expr(ExprKind::MemberAccess {
            target: Box::new(expr(ExprKind::Ident("u".to_string()))),
            member: "id".to_string(),
            is_safe_nav: false,
        }),
        value: expr(ExprKind::Literal(Literal::Int(2))),
    });
    checker.check_statement(&assign_val_field);
    assert!(checker.errors.iter().any(|e| e.code() == "E4003"));

    // u.age = 21 is accepted: a `var` field is writable through any path, a `val` binding
    // included (D1 of `mutable-fields-through-references`).
    let assign_val_binding = statement(StatementKind::Assign {
        target: expr(ExprKind::MemberAccess {
            target: Box::new(expr(ExprKind::Ident("u".to_string()))),
            member: "age".to_string(),
            is_safe_nav: false,
        }),
        value: expr(ExprKind::Literal(Literal::Int(21))),
    });
    checker.check_statement(&assign_val_binding);
    assert_eq!(
        checker
            .errors
            .iter()
            .filter(|e| e.code() == "E4003")
            .count(),
        1
    );

    // var u2 = User(2, 30)
    let init_var = statement(StatementKind::Local {
        is_var: true,
        name: "u2".to_string(),
        ty: None,
        initializer: expr(ExprKind::Call {
            callee: Box::new(expr(ExprKind::Ident("User".to_string()))),
            type_arguments: Vec::new(),
            args: vec![
                CallArg {
                    name: None,
                    value: expr(ExprKind::Literal(Literal::Int(2))),
                    span: Span::dummy(),
                    is_trailing_lambda: false,
                    is_spread: false,
                },
                CallArg {
                    name: None,
                    value: expr(ExprKind::Literal(Literal::Int(30))),
                    span: Span::dummy(),
                    is_trailing_lambda: false,
                    is_spread: false,
                },
            ],
        }),
        delegate: None,
    });
    checker.check_statement(&init_var);

    // u2.age = 31 -> OK (mutable field on mutable var binding)
    let initial_err_count = checker.errors.len();
    let assign_var = statement(StatementKind::Assign {
        target: expr(ExprKind::MemberAccess {
            target: Box::new(expr(ExprKind::Ident("u2".to_string()))),
            member: "age".to_string(),
            is_safe_nav: false,
        }),
        value: expr(ExprKind::Literal(Literal::Int(31))),
    });
    checker.check_statement(&assign_var);
    assert_eq!(checker.errors.len(), initial_err_count);
}

#[test]
fn test_enum_variant_constructor_typing() {
    let mut checker = TypeChecker::new(None, "<test>");
    declare_enum(
        &mut checker,
        "Option",
        vec![
            ("None".to_string(), Vec::new()),
            ("Some".to_string(), vec![Type::Int]),
        ],
    );

    // Qualified unit variant: Option.None -> Option
    let none_access = expr(ExprKind::MemberAccess {
        target: Box::new(expr(ExprKind::Ident("Option".to_string()))),
        member: "None".to_string(),
        is_safe_nav: false,
    });
    let res_none = infer(&mut checker, &none_access);
    assert!(matches!(res_none, Type::Enum { ref id, .. } if id.name == "Option"));

    // Qualified variant constructor call: Option.Some(42) -> Option
    let some_call = expr(ExprKind::Call {
        type_arguments: Vec::new(),
        callee: Box::new(expr(ExprKind::MemberAccess {
            target: Box::new(expr(ExprKind::Ident("Option".to_string()))),
            member: "Some".to_string(),
            is_safe_nav: false,
        })),
        args: vec![CallArg {
            name: None,
            value: expr(ExprKind::Literal(Literal::Int(42))),
            span: Span::dummy(),
            is_trailing_lambda: false,
            is_spread: false,
        }],
    });
    let res_some = infer(&mut checker, &some_call);
    assert!(matches!(res_some, Type::Enum { ref id, .. } if id.name == "Option"));

    // Option.Some("bad") -> E4004 (argument type mismatch)
    let some_bad = expr(ExprKind::Call {
        type_arguments: Vec::new(),
        callee: Box::new(expr(ExprKind::MemberAccess {
            target: Box::new(expr(ExprKind::Ident("Option".to_string()))),
            member: "Some".to_string(),
            is_safe_nav: false,
        })),
        args: vec![CallArg {
            name: None,
            value: expr(ExprKind::Literal(Literal::String("bad".to_string()))),
            span: Span::dummy(),
            is_trailing_lambda: false,
            is_spread: false,
        }],
    });
    infer(&mut checker, &some_bad);
    assert!(checker.errors.iter().any(|e| e.code() == "E4004"));
}

#[test]
fn test_reference_and_borrow_typing() {
    let mut checker = TypeChecker::new(None, "<test>");
    let init_val = statement(StatementKind::Local {
        is_var: false,
        name: "x".to_string(),
        ty: None,
        initializer: expr(ExprKind::Literal(Literal::Int(42))),
        delegate: None,
    });
    checker.check_statement(&init_val);

    // Shared borrow: &x -> &Int
    let shared_borrow = expr(ExprKind::Unary {
        op: UnaryOp::Borrow,
        expr: Box::new(expr(ExprKind::Ident("x".to_string()))),
    });
    assert_eq!(
        infer(&mut checker, &shared_borrow),
        Type::Reference {
            mutable: false,
            inner: Box::new(Type::Int),
        }
    );

    // Mutable borrow on val: &mut x -> E4003
    let mut_borrow_val = expr(ExprKind::Unary {
        op: UnaryOp::BorrowMut,
        expr: Box::new(expr(ExprKind::Ident("x".to_string()))),
    });
    infer(&mut checker, &mut_borrow_val);
    assert!(checker.errors.iter().any(|e| e.code() == "E4003"));

    // Mutable borrow on var: &mut y -> &mut Int
    let init_var = statement(StatementKind::Local {
        is_var: true,
        name: "y".to_string(),
        ty: None,
        initializer: expr(ExprKind::Literal(Literal::Int(100))),
        delegate: None,
    });
    checker.check_statement(&init_var);
    let mut_borrow_var = expr(ExprKind::Unary {
        op: UnaryOp::BorrowMut,
        expr: Box::new(expr(ExprKind::Ident("y".to_string()))),
    });
    assert_eq!(
        infer(&mut checker, &mut_borrow_var),
        Type::Reference {
            mutable: true,
            inner: Box::new(Type::Int),
        }
    );
}

#[test]
fn test_nullability_safe_nav_and_elvis() {
    let mut checker = TypeChecker::new(None, "<test>");
    let point_ty = declare_struct(
        &mut checker,
        "Point",
        vec![("x".to_string(), false, Type::Int)],
    );
    let opt_point_ty = Type::Nullable(Box::new(point_ty));
    let init_opt = statement(StatementKind::Local {
        is_var: false,
        name: "opt".to_string(),
        ty: None,
        initializer: expr(ExprKind::Literal(Literal::Null)),
        delegate: None,
    });
    checker.check_statement(&init_opt);
    checker.env.update_type("opt", opt_point_ty);

    // Safe nav: opt?.x -> Int?
    let safe_nav = expr(ExprKind::MemberAccess {
        target: Box::new(expr(ExprKind::Ident("opt".to_string()))),
        member: "x".to_string(),
        is_safe_nav: true,
    });
    assert_eq!(
        infer(&mut checker, &safe_nav),
        Type::Nullable(Box::new(Type::Int))
    );

    // Elvis: opt_int ?: 0 -> Int
    let elvis = expr(ExprKind::Binary {
        op: BinaryOp::Elvis,
        left: Box::new(expr(ExprKind::Literal(Literal::Null))),
        right: Box::new(expr(ExprKind::Literal(Literal::Int(0)))),
    });
    assert_eq!(infer(&mut checker, &elvis), Type::Int);
}

#[test]
fn test_heap_indirection_field_access() {
    let mut checker = TypeChecker::new(None, "<test>");
    let point_ty = Type::Heap(Box::new(declare_struct(
        &mut checker,
        "Point",
        vec![("x".to_string(), false, Type::Int)],
    )));
    checker
        .env
        .define(Symbol::variable(
            "h",
            point_ty,
            Mutability::Val,
            Span::dummy(),
        ))
        .unwrap();

    // Transparent dereference on Heap<Point>: h.x -> Int
    let field_access = expr(ExprKind::MemberAccess {
        target: Box::new(expr(ExprKind::Ident("h".to_string()))),
        member: "x".to_string(),
        is_safe_nav: false,
    });
    assert_eq!(infer(&mut checker, &field_access), Type::Int);
}

#[test]
fn test_cross_module_abi_ingestion_and_package_visibility() {
    // ABI defined in package 'core.math'
    let abi = FileAbi {
        package: Some("core.math".to_string()),
        module: "core/math/math".to_string(),
        in_library: false,
        type_definitions: Vec::new(),
        symbols: vec![
            ExportedSymbol::Function {
                visibility: Visibility::Public,
                kind: prism_abi::FunctionKind::Prism,
                is_compose: false,
                is_inline: false,
                is_operator: false,
                drives_composition: false,
                track_caller: false,
                asserts: false,
                true_for_null: false,
                receiver: None,
                context: None,
                name: "add".to_string(),
                type_parameters: Vec::new(),
                params: vec![
                    prism_abi::AbiParameter {
                        name: "a".to_string(),
                        ty: AbiType::Prim(PrimKind::Int),
                        kind: ParameterKind::Plain,
                        inline_modifier: prism_ast::InlineModifier::None,
                        default: None,
                        default_inputs: prism_ast::DefaultInputs::ALL,
                        is_vararg: false,
                    },
                    prism_abi::AbiParameter {
                        name: "b".to_string(),
                        ty: AbiType::Prim(PrimKind::Int),
                        kind: ParameterKind::Plain,
                        inline_modifier: prism_ast::InlineModifier::None,
                        default: None,
                        default_inputs: prism_ast::DefaultInputs::ALL,
                        is_vararg: false,
                    },
                ],
                return_type: AbiType::Prim(PrimKind::Int),
            },
            ExportedSymbol::Function {
                visibility: Visibility::Package,
                kind: prism_abi::FunctionKind::Prism,
                is_compose: false,
                is_inline: false,
                is_operator: false,
                drives_composition: false,
                track_caller: false,
                asserts: false,
                true_for_null: false,
                receiver: None,
                context: None,
                name: "internal_calc".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: AbiType::Prim(PrimKind::Int),
            },
        ],
        abi_hash: prism_abi::ContentHash([1; 32]),
    };

    // Case 1: Ingested from external package 'app.ui'
    let mut ext_checker = TypeChecker::new(Some("app.ui".to_string()), "<test>");
    ext_checker.ingest_file_abi(&abi);

    // Calling public 'add' -> OK
    let call_pub = expr(ExprKind::Call {
        callee: Box::new(expr(ExprKind::Ident("add".to_string()))),
        type_arguments: Vec::new(),
        args: vec![
            CallArg {
                name: None,
                value: expr(ExprKind::Literal(Literal::Int(1))),
                span: Span::dummy(),
                is_trailing_lambda: false,
                is_spread: false,
            },
            CallArg {
                name: None,
                value: expr(ExprKind::Literal(Literal::Int(2))),
                span: Span::dummy(),
                is_trailing_lambda: false,
                is_spread: false,
            },
        ],
    });
    assert_eq!(infer(&mut ext_checker, &call_pub), Type::Int);
    assert!(ext_checker.errors.is_empty());

    // Calling package-visible 'internal_calc' from external package -> E4007
    let call_pkg = expr(ExprKind::Call {
        callee: Box::new(expr(ExprKind::Ident("internal_calc".to_string()))),
        type_arguments: Vec::new(),
        args: Vec::new(),
    });
    infer(&mut ext_checker, &call_pkg);
    assert!(ext_checker.errors.iter().any(|e| e.code() == "E4007"));

    // Case 2: Ingested from identical package 'core.math'
    let mut same_checker = TypeChecker::new(Some("core.math".to_string()), "<test>");
    same_checker.ingest_file_abi(&abi);
    assert_eq!(infer(&mut same_checker, &call_pkg), Type::Int);
    assert!(same_checker.errors.is_empty());
}

#[test]
fn test_default_param_omission_and_named_args() {
    let mut checker = TypeChecker::new(None, "<test>");
    let fn_ty = Type::function(
        false,
        vec![Type::String, Type::Int, Type::String],
        Type::String,
    );
    let sym = Symbol::function_with_defaults(
        "greet",
        fn_ty,
        vec!["msg".to_string(), "count".to_string(), "prefix".to_string()],
        vec![
            None,
            Some(prism_ast::DefaultInputs::ALL),
            Some(prism_ast::DefaultInputs::ALL),
        ],
        Visibility::Public,
        None,
        Span::dummy(),
    );
    checker.env.define(sym).unwrap();

    // 1. Omit default parameters: greet("hello") -> OK
    let call_one = expr(ExprKind::Call {
        callee: Box::new(expr(ExprKind::Ident("greet".to_string()))),
        type_arguments: Vec::new(),
        args: vec![CallArg {
            name: None,
            value: expr(ExprKind::Literal(Literal::String("hello".to_string()))),
            span: Span::dummy(),
            is_trailing_lambda: false,
            is_spread: false,
        }],
    });
    assert_eq!(infer(&mut checker, &call_one), Type::String);
    assert!(checker.errors.is_empty());

    // 2. Named arguments: greet(msg = "hi", prefix = ">>") -> OK
    let call_named = expr(ExprKind::Call {
        callee: Box::new(expr(ExprKind::Ident("greet".to_string()))),
        type_arguments: Vec::new(),
        args: vec![
            CallArg {
                name: Some("msg".to_string()),
                value: expr(ExprKind::Literal(Literal::String("hi".to_string()))),
                span: Span::dummy(),
                is_trailing_lambda: false,
                is_spread: false,
            },
            CallArg {
                name: Some("prefix".to_string()),
                value: expr(ExprKind::Literal(Literal::String(">>".to_string()))),
                span: Span::dummy(),
                is_trailing_lambda: false,
                is_spread: false,
            },
        ],
    });
    assert_eq!(infer(&mut checker, &call_named), Type::String);
    assert!(checker.errors.is_empty());

    // 3. Duplicate named argument -> E4004
    let call_dup = expr(ExprKind::Call {
        callee: Box::new(expr(ExprKind::Ident("greet".to_string()))),
        type_arguments: Vec::new(),
        args: vec![
            CallArg {
                name: Some("msg".to_string()),
                value: expr(ExprKind::Literal(Literal::String("a".to_string()))),
                span: Span::dummy(),
                is_trailing_lambda: false,
                is_spread: false,
            },
            CallArg {
                name: Some("msg".to_string()),
                value: expr(ExprKind::Literal(Literal::String("b".to_string()))),
                span: Span::dummy(),
                is_trailing_lambda: false,
                is_spread: false,
            },
        ],
    });
    infer(&mut checker, &call_dup);
    assert!(checker.errors.iter().any(|e| e.code() == "E4004"));
    checker.errors.clear();

    // 4. Missing required parameter -> E4004
    let call_missing = expr(ExprKind::Call {
        callee: Box::new(expr(ExprKind::Ident("greet".to_string()))),
        type_arguments: Vec::new(),
        args: vec![CallArg {
            name: Some("count".to_string()),
            value: expr(ExprKind::Literal(Literal::Int(2))),
            span: Span::dummy(),
            is_trailing_lambda: false,
            is_spread: false,
        }],
    });
    infer(&mut checker, &call_missing);
    assert!(checker.errors.iter().any(|e| e.code() == "E4004"));
}

#[test]
fn test_struct_named_args_and_validation() {
    let mut checker = TypeChecker::new(None, "<test>");
    declare_struct(
        &mut checker,
        "Point",
        vec![
            ("x".to_string(), false, Type::Int),
            ("y".to_string(), false, Type::Int),
        ],
    );

    // Valid named: Point(x = 1, y = 2) -> OK
    let call_ok = expr(ExprKind::Call {
        callee: Box::new(expr(ExprKind::Ident("Point".to_string()))),
        type_arguments: Vec::new(),
        args: vec![
            CallArg {
                name: Some("x".to_string()),
                value: expr(ExprKind::Literal(Literal::Int(1))),
                span: Span::dummy(),
                is_trailing_lambda: false,
                is_spread: false,
            },
            CallArg {
                name: Some("y".to_string()),
                value: expr(ExprKind::Literal(Literal::Int(2))),
                span: Span::dummy(),
                is_trailing_lambda: false,
                is_spread: false,
            },
        ],
    });
    infer(&mut checker, &call_ok);
    assert!(checker.errors.is_empty());

    // Duplicate field: Point(x = 1, x = 2) -> E4004
    let call_dup = expr(ExprKind::Call {
        callee: Box::new(expr(ExprKind::Ident("Point".to_string()))),
        type_arguments: Vec::new(),
        args: vec![
            CallArg {
                name: Some("x".to_string()),
                value: expr(ExprKind::Literal(Literal::Int(1))),
                span: Span::dummy(),
                is_trailing_lambda: false,
                is_spread: false,
            },
            CallArg {
                name: Some("x".to_string()),
                value: expr(ExprKind::Literal(Literal::Int(2))),
                span: Span::dummy(),
                is_trailing_lambda: false,
                is_spread: false,
            },
        ],
    });
    infer(&mut checker, &call_dup);
    assert!(checker.errors.iter().any(|e| e.code() == "E4004"));
    checker.errors.clear();

    // Missing field: Point(x = 1) -> E4004
    let call_missing = expr(ExprKind::Call {
        callee: Box::new(expr(ExprKind::Ident("Point".to_string()))),
        type_arguments: Vec::new(),
        args: vec![CallArg {
            name: Some("x".to_string()),
            value: expr(ExprKind::Literal(Literal::Int(1))),
            span: Span::dummy(),
            is_trailing_lambda: false,
            is_spread: false,
        }],
    });
    infer(&mut checker, &call_missing);
    assert!(checker.errors.iter().any(|e| e.code() == "E4004"));
}

#[test]
fn test_exhaustive_enum_when_without_else() {
    let mut checker = TypeChecker::new(None, "<test>");
    let color_ty = declare_enum(
        &mut checker,
        "Color",
        vec![
            ("Red".to_string(), Vec::new()),
            ("Green".to_string(), Vec::new()),
            ("Blue".to_string(), Vec::new()),
        ],
    );
    checker
        .env
        .define(Symbol::variable(
            "c",
            color_ty.clone(),
            Mutability::Val,
            Span::dummy(),
        ))
        .unwrap();
    checker
        .env
        .define(Symbol::top_level_variable(
            "Red",
            color_ty.clone(),
            Mutability::Val,
            Visibility::Public,
            None,
            Span::dummy(),
        ))
        .unwrap();
    checker
        .env
        .define(Symbol::top_level_variable(
            "Green",
            color_ty.clone(),
            Mutability::Val,
            Visibility::Public,
            None,
            Span::dummy(),
        ))
        .unwrap();
    checker
        .env
        .define(Symbol::top_level_variable(
            "Blue",
            color_ty.clone(),
            Mutability::Val,
            Visibility::Public,
            None,
            Span::dummy(),
        ))
        .unwrap();

    // Exhaustive: covers Red, Green, Blue without else -> OK
    let when_exhaustive = expr(ExprKind::When {
        subject: None,
        target: Some(Box::new(expr(ExprKind::Ident("c".to_string())))),
        branches: vec![
            WhenBranch {
                patterns: vec![value_pattern(expr(ExprKind::Ident("Red".to_string())))],
                guard: None,
                body: expr(ExprKind::Literal(Literal::Int(1))),
                span: Span::dummy(),
            },
            WhenBranch {
                patterns: vec![value_pattern(expr(ExprKind::Ident("Green".to_string())))],
                guard: None,
                body: expr(ExprKind::Literal(Literal::Int(2))),
                span: Span::dummy(),
            },
            WhenBranch {
                patterns: vec![value_pattern(expr(ExprKind::Ident("Blue".to_string())))],
                guard: None,
                body: expr(ExprKind::Literal(Literal::Int(3))),
                span: Span::dummy(),
            },
        ],
    });
    let ty = infer(&mut checker, &when_exhaustive);
    assert_eq!(ty, Type::Int);
    assert!(checker.errors.is_empty());

    // Incomplete: covers only Red, Green without else -> E4009
    let when_incomplete = expr(ExprKind::When {
        subject: None,
        target: Some(Box::new(expr(ExprKind::Ident("c".to_string())))),
        branches: vec![
            WhenBranch {
                patterns: vec![value_pattern(expr(ExprKind::Ident("Red".to_string())))],
                guard: None,
                body: expr(ExprKind::Literal(Literal::Int(1))),
                span: Span::dummy(),
            },
            WhenBranch {
                patterns: vec![value_pattern(expr(ExprKind::Ident("Green".to_string())))],
                guard: None,
                body: expr(ExprKind::Literal(Literal::Int(2))),
                span: Span::dummy(),
            },
        ],
    });
    infer(&mut checker, &when_incomplete);
    assert!(checker.errors.iter().any(|e| e.code() == "E4009"));
}

#[test]
fn test_top_level_return_rejected() {
    let mut checker = TypeChecker::new(None, "<test>");
    let ret_expr = expr(ExprKind::Return(
        None,
        Some(Box::new(expr(ExprKind::Literal(Literal::Int(42))))),
    ));
    infer(&mut checker, &ret_expr);
    assert!(checker.errors.iter().any(|e| e.code() == "E4005"));
}

#[test]
fn test_compose_isolation_across_closure() {
    let mut checker = TypeChecker::new(None, "<test>");
    let comp_fn = Symbol::function(
        "MyView",
        Type::function(true, Vec::new(), Type::Unit),
        Visibility::Public,
        None,
        Span::dummy(),
    );
    checker.env.define(comp_fn).unwrap();

    // Enclosing context is composable
    checker.push_compose_context(true);

    // A standard (non-composable) closure: { MyView() }
    let closure = expr(ExprKind::Closure {
        params: Vec::new(),
        arrow: None,
        body: Block {
            statements: Vec::new(),
            tail: Some(Box::new(expr(ExprKind::Call {
                callee: Box::new(expr(ExprKind::Ident("MyView".to_string()))),
                type_arguments: Vec::new(),
                args: Vec::new(),
            }))),
            span: Span::dummy(),
            close_brace: Span::dummy(),
        },
    });

    // Inferring the closure should not leak the outer compose context -> emits E4008!
    infer(&mut checker, &closure);
    assert!(checker.errors.iter().any(|e| e.code() == "E4008"));
}

#[test]
fn test_duplicate_struct_fields_and_enum_variants_rejected() {
    let mut checker = TypeChecker::new(None, "<test>");
    let source_file = SourceFile {
        annotations: Vec::new(),
        annotation_uses: Vec::new(),
        package: None,
        imports: Vec::new(),
        declarations: vec![
            Declaration::Struct(prism_ast::StructDecl {
                annotations: Vec::new(),
                visibility: Visibility::Public,
                name: "DupPoint".to_string(),
                name_span: Span::dummy(),
                type_parameters: Vec::new(),
                marker: None,
                fields: vec![
                    prism_ast::StructField {
                        annotations: Vec::new(),
                        visibility: None,
                        name: "x".to_string(),
                        is_var: false,
                        ty: prism_ast::Type::named("Int", Span::dummy()),
                        default: None,
                        span: Span::dummy(),
                    },
                    prism_ast::StructField {
                        annotations: Vec::new(),
                        visibility: None,
                        name: "x".to_string(),
                        is_var: false,
                        ty: prism_ast::Type::named("Int", Span::dummy()),
                        default: None,
                        span: Span::dummy(),
                    },
                ],
                span: Span::dummy(),
            }),
            Declaration::Enum(prism_ast::EnumDecl {
                annotations: Vec::new(),
                visibility: Visibility::Public,
                name: "DupEnum".to_string(),
                name_span: Span::dummy(),
                type_parameters: Vec::new(),
                marker: None,
                class_form: None,
                variants: vec![
                    prism_ast::EnumVariant {
                        name: "Val".to_string(),
                        fields: Vec::new(),
                        span: Span::dummy(),
                    },
                    prism_ast::EnumVariant {
                        name: "Val".to_string(),
                        fields: Vec::new(),
                        span: Span::dummy(),
                    },
                ],
                span: Span::dummy(),
            }),
        ],
        span: Span::dummy(),
    };

    checker.register_module_declarations(&source_file);
    assert_eq!(
        checker
            .errors
            .iter()
            .filter(|e| e.code() == "E4010")
            .count(),
        3
    );
}

#[test]
fn test_indexing_indirection_peeling_and_heap_rejection() {
    let mut checker = TypeChecker::new(None, "<test>");
    // Borrowed string: &String
    let ref_str_ty = Type::Reference {
        mutable: false,
        inner: Box::new(Type::String),
    };
    checker
        .env
        .define(Symbol::variable(
            "s",
            ref_str_ty,
            Mutability::Val,
            Span::dummy(),
        ))
        .unwrap();

    let index_expr = expr(ExprKind::Index {
        target: Box::new(expr(ExprKind::Ident("s".to_string()))),
        indices: vec![expr(ExprKind::Literal(Literal::Int(0)))],
    });
    assert_eq!(infer(&mut checker, &index_expr), Type::Char);
    assert!(checker.errors.is_empty());

    // Non-collection Heap: Heap<Int> -> cannot index -> E4002
    let heap_int_ty = Type::Heap(Box::new(Type::Int));
    checker
        .env
        .define(Symbol::variable(
            "h",
            heap_int_ty,
            Mutability::Val,
            Span::dummy(),
        ))
        .unwrap();
    let bad_index = expr(ExprKind::Index {
        target: Box::new(expr(ExprKind::Ident("h".to_string()))),
        indices: vec![expr(ExprKind::Literal(Literal::Int(0)))],
    });
    infer(&mut checker, &bad_index);
    assert!(checker.errors.iter().any(|e| e.code() == "E4002"));
}

/// Parses and fully checks a Prism source file, returning the accumulated errors.
fn check_source(src: &str) -> Vec<TypeError> {
    let file = prism_parser::parse_source(src).expect("source must parse");
    let mut checker = TypeChecker::new(file.package.as_ref().map(|p| p.package_string()), "<test>");
    checker.check_module(&file);
    checker.errors
}

fn error_codes(errors: &[TypeError]) -> Vec<&'static str> {
    errors.iter().map(|e| e.code()).collect()
}

const USER_STRUCT: &str = "struct User {\n    val id: Int\n    var name: String\n}\n";

#[test]
fn test_field_access_on_annotated_param_by_value() {
    let src = format!(
        "{}fun byValue(user: User): String = user.name.clone()\n",
        USER_STRUCT
    );
    assert!(check_source(&src).is_empty());
}

#[test]
fn test_field_access_through_shared_reference() {
    let src = format!(
            "{}fun byRef(user: &User): String = user.name.clone()\nfun idOf(user: &User): Int = user.id\n",
            USER_STRUCT
        );
    assert!(check_source(&src).is_empty());
}

#[test]
fn test_field_assignment_through_mutable_reference() {
    let ok = format!(
        "{}fun byMut(user: &mut User, n: String): Unit {{\n    user.name = n\n}}\n",
        USER_STRUCT
    );
    assert!(check_source(&ok).is_empty());

    // Assigning to a `val` field through `&mut` is still an immutability violation.
    let val_field = format!(
        "{}fun setId(user: &mut User): Unit {{\n    user.id = 1\n}}\n",
        USER_STRUCT
    );
    assert_eq!(error_codes(&check_source(&val_field)), vec!["E4003"]);

    // Mutable borrow of a `val` field resolves the struct and is rejected.
    let borrow_val = format!(
        "{}fun borrowId(user: &mut User): Unit {{\n    val r = &mut user.id\n}}\n",
        USER_STRUCT
    );
    assert_eq!(error_codes(&check_source(&borrow_val)), vec!["E4003"]);

    // Assigning a mismatched value type to a resolved field is rejected.
    let mismatch = format!(
        "{}fun setName(user: &mut User): Unit {{\n    user.name = 42\n}}\n",
        USER_STRUCT
    );
    assert_eq!(error_codes(&check_source(&mismatch)), vec!["E4002"]);
}

#[test]
fn test_safe_navigation_on_annotated_nullable_struct() {
    let ok = format!(
        "{}fun nameOf(user: User?): String? = user?.name?.clone()\n",
        USER_STRUCT
    );
    assert!(check_source(&ok).is_empty());

    // `user?.name` is `String?`, so it is not assignable to the `String` return type.
    let not_null = format!(
        "{}fun nameOf(user: User?): String = user?.name?.clone()\n",
        USER_STRUCT
    );
    assert_eq!(error_codes(&check_source(&not_null)), vec!["E4005"]);
}

#[test]
fn test_field_access_on_annotated_local_val() {
    let src = "struct Point {\n    val x: Int\n    val y: Int\n}\nfun main(): Int {\n    val p: Point = Point(1, 2)\n    return p.x + p.y\n}\n";
    assert!(check_source(src).is_empty());
}

#[test]
fn test_chained_field_access_through_struct_typed_field() {
    // `Order` references `User` before it is declared (forward reference in Pass 1).
    let src = format!(
            "struct Order {{\n    val user: User\n}}\n{}fun buyer(order: &Order): String = order.user.name.clone()\n",
            USER_STRUCT
        );
    assert!(check_source(&src).is_empty());
}

#[test]
fn test_enum_typed_param_when_exhaustiveness() {
    let enum_decl = "enum Status {\n    Active,\n    Inactive\n}\n";
    let exhaustive = format!(
        "{}fun describe(s: Status): Int = when (s) {{\n    Active -> 1,\n    Inactive -> 0\n}}\n",
        enum_decl
    );
    assert!(check_source(&exhaustive).is_empty());

    let partial = format!(
        "{}fun describe(s: Status): Int = when (s) {{\n    Active -> 1\n}}\n",
        enum_decl
    );
    assert_eq!(error_codes(&check_source(&partial)), vec!["E4009"]);
}

#[test]
fn test_unknown_nominal_type_stays_opaque() {
    // The annotation itself is accepted; member access on the opaque type is E4006.
    assert!(check_source("fun id(x: Missing): Missing = x\n").is_empty());
    assert_eq!(
        error_codes(&check_source("fun size(x: Missing): Int = x.size\n")),
        vec!["E4006"]
    );

    // Unknown fields on a resolved struct are still rejected.
    let src = format!("{}fun bad(user: User): Int = user.age\n", USER_STRUCT);
    assert_eq!(error_codes(&check_source(&src)), vec!["E4006"]);
}

#[test]
fn test_field_access_on_struct_imported_from_abi() {
    let models = prism_parser::parse_source(
            "package demo.models\npublic struct Address {\n    val city: String\n}\npublic struct User {\n    var name: String\n    val email: String?\n    val home: Address\n}\n",
        )
        .expect("models must parse");
    let abi = FileAbi::extract(&models, "demo/models/models", &prism_abi::no_imports)
        .expect("models ABI must extract");

    let app = prism_parser::parse_source(
            "package demo.app\nfun nameOf(user: &User): String = user.name.clone()\nfun rename(user: &mut User, n: String): Unit {\n    user.name = n\n}\nfun emailOf(user: &User): String? = user.email.clone()\nfun cityOf(user: User): String = user.home.city.clone()\n",
        )
        .expect("app must parse");
    let mut checker = TypeChecker::new(Some("demo.app".to_string()), "<test>");
    checker.ingest_file_abi(&abi);
    checker.check_module(&app);
    assert!(checker.errors.is_empty(), "{:?}", checker.errors);
}

/// type-system: "Exported function missing return type rejected with dedicated code": only an
/// expression body needs its type declared (D4 of `unit-return-inference`).
#[test]
fn test_exported_function_missing_return_type_e4011() {
    for src in [
        "public fun twice(x: Int) = x * 2\n",
        "package fun helper(x: Int) = x\n",
        "public fun Int.twice() = this * 2\n",
    ] {
        assert_eq!(error_codes(&check_source(src)), vec!["E4011"], "{}", src);
    }
    // Private functions may still omit the return type.
    assert!(check_source("fun local(x: Int) {\n}\nfun twice(x: Int) = x * 2\n").is_empty());
}

/// type-system: "A block body without a return type returns Unit at every visibility" (D1 of
/// `unit-return-inference`).
#[test]
fn block_body_without_a_return_type_returns_unit_at_every_visibility() {
    let src = "public fun greet(name: String) {\n}\n\
                   package fun helper(x: Int) {\n}\n\
                   public fun Int.show() {\n}\n\
                   public compose fun Title() {\n}\n\
                   fun main() {\n    val a: Unit = greet(\"Ada\")\n    val b: Unit = helper(1)\n    val c: Unit = 1.show()\n}\n";
    assert!(check_source(src).is_empty(), "{:?}", check_source(src));
    let checker = registered(src);
    for name in ["greet", "helper"] {
        match checker.env.lookup(name).map(|symbol| symbol.ty()) {
            Some(Type::Fn { ret, .. }) => assert_eq!(ret.as_ref(), &Type::Unit, "{}", name),
            other => panic!("{}: {:?}", name, other),
        }
    }
}

/// type-system: "Returning a value from a block body without a return type" (D3 of
/// `unit-return-inference`): `E4005`, with help naming the type to declare, outside closures
/// only.
#[test]
fn returning_a_value_from_a_block_body_without_a_return_type() {
    let errors =
        check_source("public fun f(x: Int) {\n    if (x > 0) {\n        return x\n    }\n}\n");
    assert_eq!(error_codes(&errors), vec!["E4005"]);
    match &errors[0] {
            TypeError::ReturnTypeMismatch { help: Some(help), .. } => assert_eq!(
                help,
                "a block body without a return type returns 'Unit'; declare the type it returns, as in ': Int'"
            ),
            other => panic!("{:?}", other),
        }
    // `null` suggests no type; a closure's own return keeps the generic help.
    let errors = check_source("fun g() {\n    return null\n}\n");
    assert!(
        matches!(&errors[..], [TypeError::ReturnTypeMismatch { help: Some(help), .. }]
            if help == "a block body without a return type returns 'Unit'; declare the type it returns")
    );
    let errors =
        check_source("fun run(f: () -> Int) {}\nfun h() {\n    run { return@run \"s\" }\n}\n");
    assert!(
        matches!(
            &errors[..],
            [TypeError::ReturnTypeMismatch { help: None, .. }]
        ),
        "{:?}",
        errors
    );
}

/// type-system: "A library declaration without a body or return type returns Unit" (D5 of
/// `unit-return-inference`).
#[test]
fn a_library_declaration_without_a_body_or_return_type_returns_unit() {
    let file = prism_parser::parse_source(
            "package prism.core\npublic intrinsic fun <T> print(value: &T)\nfun main() {\n    val u: Unit = print(1)\n}\n",
        )
        .expect("source must parse");
    let mut checker = TypeChecker::new(Some("prism.core".to_string()), "prism/core");
    checker.check_module(&file);
    assert!(checker.errors.is_empty(), "{:?}", checker.errors);
}

/// A checker that has registered `src`, for querying the `Copy` and `Clone` predicates.
fn registered(src: &str) -> TypeChecker {
    let file = prism_parser::parse_source(src).expect("source must parse");
    let mut checker = TypeChecker::new(None, "<test>");
    checker.check_module(&file);
    checker
}

#[test]
fn copy_and_clone_tables_cover_every_kind_of_type() {
    let checker = registered(
            "struct P : Copy { val x: Int }\nstruct C : Clone { val s: String }\nstruct M { val x: Int }\nenum E : Copy { A }\n",
        );
    let nominal = |name: &str| Type::plain_struct(NominalId::new("<test>", name));
    let reference = |mutable, inner: Type| Type::Reference {
        mutable,
        inner: Box::new(inner),
    };
    let nullable = |inner: Type| Type::Nullable(Box::new(inner));
    let heap = |inner: Type| Type::Heap(Box::new(inner));
    let function = Type::function(false, Vec::new(), Type::Unit);
    // (type, is Copy, is Clone)
    let table = [
        (Type::Int, true, true),
        (Type::Double, true, true),
        (Type::Bool, true, true),
        (Type::Char, true, true),
        (Type::Unit, true, true),
        (Type::Nothing, true, true),
        (Type::plain_struct(NominalId::builtin_range()), true, true),
        (reference(false, Type::String), true, true),
        (reference(true, Type::Int), false, false),
        (Type::String, false, true),
        (nullable(Type::Int), true, true),
        (nullable(Type::String), false, true),
        (nullable(function.clone()), false, true),
        (heap(Type::Int), false, true),
        (heap(function.clone()), false, true),
        (function, false, true),
        (
            Type::Parameter(prism_typed_tree::TypeParameter {
                index: 0,
                name: "T".into(),
                bound: None,
                ..Default::default()
            }),
            false,
            false,
        ),
        (Type::Opaque("UInt64".into()), false, false),
        (Type::Error, true, true),
        (nominal("P"), true, true),
        (nominal("C"), false, true),
        (nominal("M"), false, false),
        (Type::plain_enum(NominalId::new("<test>", "E")), true, true),
    ];
    for (ty, copy, clone) in table {
        assert_eq!(checker.is_copy(&ty), copy, "is_copy({ty})");
        assert_eq!(checker.is_clone(&ty), clone, "is_clone({ty})");
    }
}

#[test]
fn marker_of_a_type_known_only_through_a_reference() {
    // `Money` is defined in `shop/models`, which this file does not import; only the field
    // type recorded in `shop/api`'s ABI says that it is `Copy`.
    let models = prism_parser::parse_source(
            "package shop\npublic struct Money : Copy { val cents: Int }\npublic struct Note { val text: String }\n",
        )
        .unwrap();
    let exported = prism_abi::declared_types(&models, true);
    let bind = |name: &str| {
        exported
            .get(name)
            .map(|header| (header.clone(), "shop/models".to_string()))
    };
    let api = prism_parser::parse_source(
        "package shop\nimport models\npublic struct Order { val price: Money, val note: Note }\n",
    )
    .unwrap();
    let mut checker = TypeChecker::new(None, "app");
    checker.ingest_file_abi(&FileAbi::extract(&api, "shop/api", &bind).unwrap());
    let money = Type::plain_struct(NominalId::new("shop/models", "Money"));
    let note = Type::plain_struct(NominalId::new("shop/models", "Note"));
    assert!(checker
        .type_def(&NominalId::new("shop/models", "Money"))
        .is_none());
    assert!(checker.is_copy(&money));
    assert!(!checker.is_copy(&note));
    assert!(!checker.is_clone(&note));
}

#[test]
fn marker_check_reports_each_offending_field_once() {
    let errors = check_source(
            "struct User : Copy { val id: Int, val name: String, val tags: Heap<Int> }\nenum Event : Copy { Click(Int, Int), Text(String) }\n",
        );
    let messages: Vec<String> = errors.iter().map(TypeError::message).collect();
    assert_eq!(error_codes(&errors), vec!["E4016"; 3], "{messages:?}");
    assert!(messages[0].contains("field 'name'") && messages[0].contains("'String'"));
    assert!(messages[1].contains("field 'tags'"));
    assert!(messages[2].contains("payload 1 of variant 'Text'"));
}

#[test]
fn generic_declarations_record_their_type_parameters_and_marker_parameters() {
    let file = prism_parser::parse_source(
            "struct Pair<A, B> : Copy { val a: A, val b: Int }\nenum Option<T> { Some(T), None }\nfun <T : Clone> keep(x: T): T = x\nfun f(p: Pair<Int, String>): Int = p.b\n",
        )
        .expect("source must parse");
    let mut checker = TypeChecker::new(None, "main");
    let typed = checker.check_module(&file);
    assert!(checker.errors.is_empty(), "{:?}", checker.errors);
    let pair = NominalId::new("main", "Pair");
    let names: Vec<&str> = checker
        .types
        .parameters(&pair)
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, vec!["A", "B"]);
    // Only `A` occurs in a field, so only `A` conditions the marker.
    assert_eq!(checker.types.marker_parameters(&pair), &[0]);
    let fields = checker.types.struct_fields(&pair).unwrap();
    assert!(matches!(&fields[0].2, Type::Parameter(p) if p.name == "A" && p.index == 0));
    let option = NominalId::new("main", "Option");
    assert_eq!(checker.types.parameters(&option).len(), 1);
    let keep = checker.env.lookup("keep").expect("keep is declared");
    let bounds: Vec<Option<TypeMarker>> = keep.type_parameters().iter().map(|p| p.bound).collect();
    assert_eq!(bounds, vec![Some(TypeMarker::Clone)]);
    let item = typed.items.iter().find_map(|item| match item {
        Item::Function(f) if f.path.name == "keep" => Some(f),
        _ => None,
    });
    assert_eq!(item.expect("keep is an item").type_parameters.len(), 1);
}

#[test]
fn annotations_of_generic_types_keep_their_arguments_and_bind_parameters_first() {
    let file = prism_parser::parse_source(
        "struct T { val n: Int }\nstruct Box<T>(val v: T)\nfun <T> f(b: Box<T>, t: T) {}\n",
    )
    .expect("source must parse");
    let mut checker = TypeChecker::new(None, "main");
    checker.check_module(&file);
    assert!(checker.errors.is_empty(), "{:?}", checker.errors);
    let Some(Type::Fn { params, .. }) = checker.env.lookup("f").map(|s| s.ty()) else {
        panic!("f is a function");
    };
    let parameter = Type::Parameter(TypeParameter {
        index: 0,
        name: "T".to_string(),
        bound: None,
        ..Default::default()
    });
    assert_eq!(
        params,
        vec![
            Type::Struct {
                id: NominalId::new("main", "Box"),
                arguments: vec![parameter.clone()],
            },
            parameter,
        ]
    );
    assert_eq!(
            error_codes(&check_source("struct Box<T>(val v: T)\nfun f(b: Box) {}\nfun g(b: Box<&Int>) {}\nfun <T> h(x: T<Int>) {}\n")),
            vec!["E4020", "E4022", "E4020"]
        );
}
