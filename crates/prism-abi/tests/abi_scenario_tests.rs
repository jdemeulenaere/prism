//! Scenario coverage for `openspec/specs/compilation-and-abi`: every form of a scenario's WHEN
//! that `abi_tests.rs` does not already pin down. Hash scenarios live here, not in the
//! data-driven fixtures of `prism-cli`, because they compare two extractions.

use prism_abi::{
    declared_types, no_imports, type_definitions, AbiError, AbiType, AbiTypeMembers,
    AbiTypeParameter, ContentHash, ExportedSymbol, FileAbi, NominalKind,
};
use prism_ast::{ReceiverMode, TypeMarker, Variance, Visibility};
use prism_parser::parse_source;

fn extract(src: &str) -> FileAbi {
    FileAbi::extract(
        &parse_source(src).expect("source must parse"),
        "test/file",
        &no_imports,
    )
    .expect("ABI must extract")
}

fn extract_err(src: &str) -> AbiError {
    FileAbi::extract(
        &parse_source(src).expect("source must parse"),
        "test/file",
        &no_imports,
    )
    .expect_err("ABI extraction must fail")
}

fn assert_hash_differs(before: &str, after: &str, what: &str) {
    assert_ne!(
        extract(before).abi_hash,
        extract(after).abi_hash,
        "{} must change the ABI hash",
        what
    );
}

fn assert_hash_equal(before: &str, after: &str, what: &str) {
    assert_eq!(
        extract(before).abi_hash,
        extract(after).abi_hash,
        "{} must not change the ABI hash",
        what
    );
}

// --- Phase 1 surface extraction

#[test]
fn surface_extraction_records_package_and_every_exported_kind() {
    let abi = extract(
        r#"
        package demo.math

        public struct Point {
            val x: Double
            var y: Double
        }

        package enum Shape {
            Dot
            Circle(Double)
        }

        public fun area(p: Point, scale: Int = 2): Double = 1.0

        package fun helper(): Int = 1

        public val origin: Point = Point(0.0, 0.0)
        "#,
    );

    // `Float` is an alias of `Double`, and the ABI records `Double`.
    assert_eq!(abi.package.as_deref(), Some("demo.math"));
    assert_eq!(abi.symbols.len(), 5);

    let mut seen = Vec::new();
    for symbol in &abi.symbols {
        match symbol {
            ExportedSymbol::Struct {
                visibility,
                name,
                fields,
                ..
            } => {
                assert_eq!((name.as_str(), *visibility), ("Point", Visibility::Public));
                let shapes: Vec<_> = fields
                    .iter()
                    .map(|(n, is_var, ty)| (n.as_str(), *is_var, ty.to_string()))
                    .collect();
                assert_eq!(
                    shapes,
                    vec![
                        ("x", false, "Double".to_string()),
                        ("y", true, "Double".to_string())
                    ]
                );
                seen.push("struct");
            }
            ExportedSymbol::Enum {
                visibility,
                name,
                variants,
                ..
            } => {
                assert_eq!((name.as_str(), *visibility), ("Shape", Visibility::Package));
                let shapes: Vec<_> = variants
                    .iter()
                    .map(|(n, payload)| {
                        (
                            n.as_str(),
                            payload.iter().map(|t| t.to_string()).collect::<Vec<_>>(),
                        )
                    })
                    .collect();
                assert_eq!(
                    shapes,
                    vec![("Dot", vec![]), ("Circle", vec!["Double".to_string()])]
                );
                seen.push("enum");
            }
            ExportedSymbol::Function {
                visibility,
                name,
                params,
                return_type,
                ..
            } if name == "area" => {
                assert_eq!(*visibility, Visibility::Public);
                assert_eq!(params.len(), 2);
                assert_eq!(params[0].name, "p");
                assert_eq!(params[1].ty.to_string(), "Int");
                assert!(params[1].default.is_some(), "the default value is recorded");
                assert_eq!(return_type.to_string(), "Double");
                seen.push("area");
            }
            ExportedSymbol::Function {
                visibility, name, ..
            } => {
                assert_eq!(
                    (name.as_str(), *visibility),
                    ("helper", Visibility::Package)
                );
                seen.push("helper");
            }
            ExportedSymbol::Var {
                visibility, name, ..
            } => {
                assert_eq!((name.as_str(), *visibility), ("origin", Visibility::Public));
                seen.push("var");
            }
            ExportedSymbol::ExtensionProperty { .. } | ExportedSymbol::Class { .. } => {
                panic!("no property and no class in the source")
            }
        }
    }
    seen.sort();
    assert_eq!(seen, vec!["area", "enum", "helper", "struct", "var"]);
}

#[test]
fn surface_extraction_does_not_typecheck_bodies() {
    // The body is ill-typed and mentions an unknown name; Phase 1 never reads it.
    let abi = extract("public fun broken(): Int = missing + \"s\"\n");
    assert_eq!(abi.symbols.len(), 1);
}

// --- Private symbols excluded

#[test]
fn private_symbols_of_every_kind_are_excluded() {
    let with_private = extract(
        r#"
        package demo
        struct HiddenStruct { val a: Int }
        enum HiddenEnum { A, B }
        val hiddenVar: Int = 1
        fun hiddenFun(): Int = 1
        "#,
    );
    assert!(with_private.symbols.is_empty());
    assert_eq!(
        with_private.abi_hash,
        extract("package demo\n").abi_hash,
        "private declarations of any kind leave the hash of an empty surface"
    );
}

#[test]
fn private_struct_and_enum_changes_do_not_alter_the_hash() {
    assert_hash_equal(
        "package demo\npublic fun f(): Int = 1\nstruct S { val a: Int }\nenum E { A }\n",
        "package demo\npublic fun f(): Int = 1\nstruct S { val a: String, val b: Int }\nenum E { A, B(Int) }\n",
        "changing private structs and enums",
    );
}

// --- Exported function without explicit return type

#[test]
fn exported_expression_body_without_return_type_is_rejected_for_both_visibilities() {
    for (src, visibility) in [
        ("public fun add(a: Int, b: Int) = a + b\n", "public"),
        ("package fun add(a: Int, b: Int) = a + b\n", "package"),
    ] {
        match extract_err(src) {
            AbiError::MissingExplicitReturnType {
                function_name,
                visibility: found,
                ..
            } => {
                assert_eq!(function_name, "add");
                assert_eq!(found, visibility);
            }
            other => panic!("expected MissingExplicitReturnType, got {:?}", other),
        }
    }
}

/// "Exported block body without a return type recorded as Unit" (D1 of
/// `unit-return-inference`): recorded as `Unit`, with the hash of the source writing `: Unit`.
#[test]
fn exported_block_body_without_a_return_type_recorded_as_unit() {
    let without =
        "package lib\npublic fun log(x: Int) {\n    println(x)\n}\npackage fun Int.show() {\n}\n";
    let with = "package lib\npublic fun log(x: Int): Unit {\n    println(x)\n}\npackage fun Int.show(): Unit {\n}\n";
    let abi = extract(without);
    assert_eq!(abi.symbols.len(), 2);
    for symbol in &abi.symbols {
        match symbol {
            ExportedSymbol::Function { return_type, .. } => {
                assert_eq!(return_type, &AbiType::Unit)
            }
            other => panic!("expected a function, got {:?}", other),
        }
    }
    assert_hash_equal(without, with, "writing ': Unit' on a block body");
}

#[test]
fn private_expression_body_without_return_type_is_accepted() {
    assert!(extract("fun add(a: Int, b: Int) = a + b\n")
        .symbols
        .is_empty());
}

#[test]
fn exported_variable_without_type_is_rejected() {
    match extract_err("package fun helper(): Int = 1\npublic val limit = 10\n") {
        AbiError::MissingExplicitVarType {
            var_name,
            visibility,
            ..
        } => {
            assert_eq!(var_name, "limit");
            assert_eq!(visibility, "public");
        }
        other => panic!("expected MissingExplicitVarType, got {:?}", other),
    }
}

// --- Modifying a public function signature, one component at a time

#[test]
fn changing_only_a_parameter_type_changes_the_hash() {
    assert_hash_differs(
        "public fun f(x: Int): Int = 1\n",
        "public fun f(x: String): Int = 1\n",
        "a parameter type",
    );
}

#[test]
fn changing_only_the_return_type_changes_the_hash() {
    assert_hash_differs(
        "public fun f(x: Int): Int = 1\n",
        "public fun f(x: Int): Double = 1.0\n",
        "the return type",
    );
}

#[test]
fn adding_or_removing_a_parameter_changes_the_hash() {
    assert_hash_differs(
        "public fun f(x: Int): Int = 1\n",
        "public fun f(x: Int, y: Int): Int = 1\n",
        "adding a parameter",
    );
}

#[test]
fn making_a_return_type_nullable_changes_the_hash() {
    assert_hash_differs(
        "public fun f(): Int = 1\n",
        "public fun f(): Int? = 1\n",
        "a nullable return type",
    );
}

#[test]
fn changing_the_visibility_of_an_export_changes_the_hash() {
    assert_hash_differs(
        "public fun f(): Int = 1\n",
        "package fun f(): Int = 1\n",
        "public to package",
    );
}

#[test]
fn changing_a_struct_field_type_or_an_enum_payload_changes_the_hash() {
    assert_hash_differs(
        "public struct S { val a: Int }\n",
        "public struct S { val a: String }\n",
        "a struct field type",
    );
    assert_hash_differs(
        "public enum E { A(Int) }\n",
        "public enum E { A(String) }\n",
        "an enum payload type",
    );
}

// --- Private helpers

#[test]
fn adding_removing_or_editing_a_private_helper_leaves_the_hash() {
    let base = "public fun f(): Int = 1\n";
    assert_hash_equal(
        base,
        "public fun f(): Int = 1\nfun helper(): Int = 2\n",
        "adding a private helper",
    );
    assert_hash_equal(
        "public fun f(): Int = 1\nfun helper(): Int = 2\n",
        "public fun f(): Int = 1\nfun helper(x: String): String = x\n",
        "rewriting a private helper",
    );
    assert_hash_equal(
        "public fun f(): Int = 1\nfun helper(): Int = 2\n",
        base,
        "removing a private helper",
    );
}

// --- Reordering

#[test]
fn reordering_declarations_of_mixed_kinds_leaves_the_hash() {
    assert_hash_equal(
        "package demo\npublic struct S { val a: Int }\npublic enum E { A, B }\npublic val v: Int = 1\npublic fun f(): Int = 1\n",
        "package demo\npublic fun f(): Int = 1\npublic val v: Int = 1\npublic enum E { A, B }\npublic struct S { val a: Int }\n",
        "reordering structs, enums, variables and functions",
    );
}

#[test]
fn reordering_private_declarations_among_exports_leaves_the_hash() {
    assert_hash_equal(
        "fun p(): Int = 1\npublic fun f(): Int = 1\npublic fun g(): Int = 2\n",
        "public fun g(): Int = 2\nfun p(): Int = 1\npublic fun f(): Int = 1\n",
        "moving private declarations between exports",
    );
}

// --- Generic bodies (D3 of `instance-cache`: no body is part of the ABI)

/// compilation-and-abi: "Modifying a generic function body keeps the ABI hash".
#[test]
fn modifying_a_generic_function_body_keeps_the_abi_hash() {
    assert_hash_equal(
        "public fun <T> keep(x: T): T = x\n",
        "public fun <T> keep(x: T): T {\n    val y = x\n    return y\n}\n",
        "a generic function body",
    );
    assert_hash_equal(
        "public fun <T> show(x: T, n: Int): String = \"n = $n\"\n",
        "public fun <T> show(x: T, n: Int): String = \"m = ${n + 1}\"\n",
        "a template in a generic body",
    );
}

/// compilation-and-abi: "Modifying public function signature", for a generic.
#[test]
fn changing_a_generic_signature_changes_the_abi_hash() {
    assert_hash_differs(
        "public fun <T> drop(x: T): Int = 1\n",
        "public fun <T> drop(x: &T): Int = 1\n",
        "a generic parameter becoming a borrow",
    );
}

// --- Copy and Clone markers

/// Extracts `api` (module `shop/api`), binding type names to the types `models` (module
/// `shop/models`) exports, as Phase 1 does for a direct import.
fn extract_importing(models: &str, api: &str) -> FileAbi {
    let models = parse_source(models).expect("models must parse");
    let exported = declared_types(&models, true);
    let bind = |name: &str| {
        exported
            .get(name)
            .map(|header| (header.clone(), "shop/models".to_string()))
    };
    FileAbi::extract(
        &parse_source(api).expect("api must parse"),
        "shop/api",
        &bind,
    )
    .expect("ABI must extract")
}

fn struct_field_type<'a>(abi: &'a FileAbi, struct_name: &str, field: &str) -> &'a AbiType {
    abi.symbols
        .iter()
        .find_map(|s| match s {
            ExportedSymbol::Struct { name, fields, .. } if name == struct_name => fields
                .iter()
                .find(|(f, _, _)| f == field)
                .map(|(_, _, ty)| ty),
            _ => None,
        })
        .expect("field must exist")
}

#[test]
fn adding_or_changing_a_marker_changes_the_abi_hash() {
    let plain = "public struct Point { val x: Int }\n";
    let clone = "public struct Point : Clone { val x: Int }\n";
    let copy = "public struct Point : Copy { val x: Int }\n";
    assert_hash_differs(plain, clone, "adding ': Clone'");
    assert_hash_differs(clone, copy, "changing ': Clone' to ': Copy'");
    assert_hash_differs(
        "public enum Color { Red }\n",
        "public enum Color : Copy { Red }\n",
        "adding ': Copy' to an enum",
    );
    assert!(matches!(
        &extract(copy).symbols[0],
        ExportedSymbol::Struct {
            marker: Some(TypeMarker::Copy),
            ..
        }
    ));
    assert!(matches!(
        &extract("public enum Color : Clone { Red }\n").symbols[0],
        ExportedSymbol::Enum {
            marker: Some(TypeMarker::Clone),
            ..
        }
    ));
}

#[test]
fn marker_on_a_private_type() {
    let export = "public fun f(): Int = 1\n";
    assert_hash_equal(
        &format!("{export}struct Secret {{ val x: Int }}\n"),
        &format!("{export}struct Secret : Copy {{ val x: Int }}\n"),
        "a marker on an unmentioned private struct",
    );
    // A private type that an exported signature mentions carries its marker in that reference.
    assert_hash_differs(
        "struct Secret { val x: Int }\npublic fun f(s: Secret): Int = 1\n",
        "struct Secret : Copy { val x: Int }\npublic fun f(s: Secret): Int = 1\n",
        "a marker on a private struct named by an exported signature",
    );
}

const MODELS: &str = "package shop\npublic struct Money : Copy { val cents: Int }\npublic struct Note : Clone { val text: String }\n";
const API: &str =
    "package shop\nimport models\npublic struct Order { val price: Money, val note: Note }\n";

#[test]
fn referenced_type_records_its_marker() {
    let abi = extract_importing(MODELS, API);
    assert!(matches!(
        struct_field_type(&abi, "Order", "price"),
        AbiType::Nominal { marker: Some(TypeMarker::Copy), module, name, .. }
            if module == "shop/models" && name == "Money"
    ));
    assert!(matches!(
        struct_field_type(&abi, "Order", "note"),
        AbiType::Nominal { marker: Some(TypeMarker::Clone), name, .. } if name == "Note"
    ));
}

#[test]
fn changing_a_referenced_types_marker() {
    let models_without_copy = MODELS.replace("Money : Copy", "Money");
    assert_hash_differs(MODELS, &models_without_copy, "removing ': Copy' from Money");
    assert_ne!(
        extract_importing(MODELS, API).abi_hash,
        extract_importing(&models_without_copy, API).abi_hash,
        "the importer's ABI hash must change with a referenced type's marker"
    );
}

#[test]
fn built_in_range_in_an_exported_signature() {
    let abi =
        extract("public struct Span : Copy { val r: Range }\npublic fun f(r: Range): Range = r\n");
    assert_eq!(struct_field_type(&abi, "Span", "r"), &AbiType::Range);
    let user_range =
        extract("public struct Range { val a: Int }\npublic fun f(r: Range): Range = r\n");
    let ExportedSymbol::Function { return_type, .. } = user_range
        .symbols
        .iter()
        .find(|s| matches!(s, ExportedSymbol::Function { .. }))
        .unwrap()
    else {
        unreachable!()
    };
    assert!(matches!(return_type, AbiType::Nominal { name, .. } if name == "Range"));
}

// --- Extension Functions in the ABI

const USER: &str = "public struct User { var name: String }\npublic struct Team { val id: Int }\n";

/// Extracts `src` as module `models/user`.
fn extract_user_module(src: &str) -> FileAbi {
    FileAbi::extract(
        &parse_source(src).expect("source must parse"),
        "models/user",
        &no_imports,
    )
    .expect("ABI must extract")
}

/// Extracts `ui` (module `ui/ui`), binding type names to the types `models/user` exports.
fn extract_ui(ui: &str) -> FileAbi {
    let models = parse_source(USER).expect("models must parse");
    let exported = declared_types(&models, true);
    let bind = |name: &str| {
        exported
            .get(name)
            .map(|header| (header.clone(), "models/user".to_string()))
    };
    FileAbi::extract(&parse_source(ui).expect("ui must parse"), "ui/ui", &bind)
        .expect("ABI must extract")
}

fn user_record(abi: &FileAbi) -> &ExportedSymbol {
    abi.symbols
        .iter()
        .find(|s| matches!(s, ExportedSymbol::Struct { name, .. } if name == "User"))
        .expect("User is exported")
}

#[test]
fn exported_extension_recorded_with_its_receiver() {
    let abi = extract_user_module(
        "public struct User { var name: String }\npublic mut fun User.rename(n: String): Unit {}\n",
    );
    let Some(ExportedSymbol::Function {
        receiver: Some(receiver),
        name,
        params,
        return_type,
        ..
    }) = abi
        .symbols
        .iter()
        .find(|s| matches!(s, ExportedSymbol::Function { .. }))
    else {
        panic!("expected an exported extension: {:?}", abi.symbols);
    };
    assert_eq!(name, "rename");
    assert_eq!(params.len(), 1);
    assert_eq!(
        (params[0].name.as_str(), params[0].ty.to_string()),
        ("n", "String".to_string())
    );
    assert_eq!(return_type, &AbiType::Unit);
    assert_eq!(receiver.mode, ReceiverMode::Mutable);
    assert!(
        matches!(&receiver.ty, AbiType::Nominal { module, name, .. } if module == "models/user" && name == "User"),
        "{:?}",
        receiver.ty
    );
}

#[test]
fn adding_an_extension_in_another_file() {
    let models_before = extract_user_module(USER);
    let ui_before = extract_ui("import /models/user\npublic fun ping(): Int = 1\n");
    let ui_after = extract_ui(
        "import /models/user\npublic fun ping(): Int = 1\npublic fun User.shout(): String = name\n",
    );
    // The receiver type's file is extracted from its own source alone.
    assert_eq!(models_before.abi_hash, extract_user_module(USER).abi_hash);
    assert_ne!(ui_before.abi_hash, ui_after.abi_hash);
}

#[test]
fn adding_an_extension_in_the_receiver_type_s_file() {
    let before = extract_user_module(USER);
    let after = extract_user_module(&format!("{}public fun User.shout(): String = name\n", USER));
    assert_ne!(before.abi_hash, after.abi_hash);
    assert_eq!(user_record(&before), user_record(&after));
}

#[test]
fn changing_a_receiver_mode_or_type_changes_the_abi_hash() {
    assert_hash_differs(
        &format!("{}public fun User.reset(): Unit {{ }}\n", USER),
        &format!("{}public mut fun User.reset(): Unit {{ }}\n", USER),
        "making a receiver mutable",
    );
    assert_hash_differs(
        &format!("{}public fun User.reset(): Unit {{ }}\n", USER),
        &format!("{}public consuming fun User.reset(): Unit {{ }}\n", USER),
        "making a receiver consuming",
    );
    assert_hash_differs(
        &format!("{}public fun User.size(): Int = 1\n", USER),
        &format!("{}public fun Team.size(): Int = 1\n", USER),
        "changing the receiver type",
    );
    assert_hash_differs(
        &format!("{}public fun size(): Int = 1\n", USER),
        &format!("{}public fun User.size(): Int = 1\n", USER),
        "adding a receiver",
    );
}

#[test]
fn extensions_sharing_a_name() {
    let plain = "public fun describe(): String = \"a\"\n";
    let user = "public fun User.describe(): String = \"b\"\n";
    let team = "public fun Team.describe(): String = \"c\"\n";
    let orders = [
        [plain, user, team],
        [plain, team, user],
        [user, plain, team],
        [user, team, plain],
        [team, plain, user],
        [team, user, plain],
    ];
    let hashes: Vec<ContentHash> = orders
        .iter()
        .map(|order| extract(&format!("{}{}", USER, order.concat())).abi_hash)
        .collect();
    assert!(hashes.iter().all(|h| *h == hashes[0]), "{:?}", hashes);

    let abi = extract(&format!("{}{}", USER, orders[0].concat()));
    let receivers: Vec<Option<String>> = abi
        .symbols
        .iter()
        .filter_map(|s| match s {
            ExportedSymbol::Function { name, receiver, .. } if name == "describe" => {
                Some(receiver.as_ref().map(|r| r.ty.to_string()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        receivers,
        vec![None, Some("Team".to_string()), Some("User".to_string())],
        "three distinct functions, sorted by receiver"
    );
}

#[test]
fn extension_body_or_private_extension_edits() {
    assert_hash_equal(
        &format!("{}public fun User.shout(): String = name\n", USER),
        &format!("{}public fun User.shout(): String = name + \"!\"\n", USER),
        "editing a non-generic extension body",
    );
    assert_hash_equal(
        USER,
        &format!("{}fun User.secret(): Int = 1\n", USER),
        "adding a private extension",
    );
    assert_hash_equal(
        &format!("{}fun User.secret(): Int = 1\n", USER),
        &format!("{}fun User.secret(x: Int): String = \"x\"\n", USER),
        "modifying a private extension",
    );
}

// --- Generic Signatures in the ABI

#[test]
fn type_parameters_recorded_by_position() {
    let abi = FileAbi::extract(
        &parse_source(
            "public struct T { val n: Int }\npublic struct Box<T>(val v: T)\npublic fun <A, B : Copy> pair(a: A, b: B): Box<A> = Box(a)\n",
        )
        .expect("source must parse"),
        "lib/box",
        &no_imports,
    )
    .expect("ABI must extract");
    let parameter = |index: u32, name: &str| AbiType::Parameter {
        index,
        name: name.to_string(),
    };
    let boxed = abi
        .symbols
        .iter()
        .find(|s| matches!(s, ExportedSymbol::Struct { name, .. } if name == "Box"))
        .expect("Box is exported");
    let ExportedSymbol::Struct {
        type_parameters,
        fields,
        marker_parameters,
        ..
    } = boxed
    else {
        unreachable!()
    };
    assert_eq!(
        type_parameters,
        &vec![AbiTypeParameter {
            name: "T".to_string(),
            bound: None,
            variance: Variance::Invariant,
            upper_bound: None
        }]
    );
    assert_eq!(fields[0].2, parameter(0, "T"));
    assert_eq!(marker_parameters, &vec![0]);
    let Some(ExportedSymbol::Function {
        type_parameters,
        params,
        return_type,
        ..
    }) = abi
        .symbols
        .iter()
        .find(|s| matches!(s, ExportedSymbol::Function { name, .. } if name == "pair"))
    else {
        panic!("pair is exported");
    };
    assert_eq!(
        type_parameters,
        &vec![
            AbiTypeParameter {
                name: "A".to_string(),
                bound: None,
                variance: Variance::Invariant,
                upper_bound: None
            },
            AbiTypeParameter {
                name: "B".to_string(),
                bound: Some(TypeMarker::Copy),
                variance: Variance::Invariant,
                upper_bound: None
            },
        ]
    );
    assert_eq!(params[0].ty, parameter(0, "A"));
    assert_eq!(params[1].ty, parameter(1, "B"));
    assert_eq!(
        return_type,
        &AbiType::Nominal {
            kind: NominalKind::Struct,
            marker: None,
            marker_parameters: vec![0],
            module: "lib/box".to_string(),
            name: "Box".to_string(),
            args: vec![parameter(0, "A")],
        }
    );
}

#[test]
fn changing_a_bound_changes_the_abi_hash() {
    assert_hash_differs(
        "public fun <T> keep(x: T): Int = 1\n",
        "public fun <T : Copy> keep(x: T): Int = 1\n",
        "bounding a type parameter",
    );
    assert_hash_differs(
        "public struct Box<T>(val v: T)\n",
        "public struct Box<T, U>(val v: T)\n",
        "adding a type parameter to a struct",
    );
}

/// compilation-and-abi: "The type parameters of a class": renaming a class's type parameter
/// keeps the hash; removing `out` or loosening a bound changes it.
#[test]
fn the_type_parameters_of_a_class() {
    let source = "public interface Source<out T> { public fun next(): T }\npublic class Cell<T : Any>(public val value: T) : Source<T> { override fun next(): T = value }\n";
    assert_hash_equal(
        source,
        &source.replace(
            "Cell<T : Any>(public val value: T) : Source<T> { override fun next(): T",
            "Cell<E : Any>(public val value: E) : Source<E> { override fun next(): E",
        ),
        "renaming a class's type parameter",
    );
    assert_hash_differs(
        source,
        &source.replace("Source<out T>", "Source<T>"),
        "removing 'out'",
    );
    assert_hash_differs(
        source,
        &source.replace("T : Any>", "T : Any?>"),
        "making a bound nullable",
    );
    assert_hash_differs(
        "public class Box(public val n: Int)\n",
        "public class Box<T>(public val n: Int)\n",
        "adding a type parameter to a class",
    );
}

#[test]
fn renaming_a_type_parameter_of_a_struct() {
    assert_hash_equal(
        "public struct Box<T>(val v: T)\n",
        "public struct Box<U>(val v: U)\n",
        "renaming a type parameter",
    );
}

/// The return type of exported function `name` in `abi`.
fn return_type_of<'a>(abi: &'a FileAbi, function: &str) -> &'a AbiType {
    abi.symbols
        .iter()
        .find_map(|s| match s {
            ExportedSymbol::Function {
                name, return_type, ..
            } if name == function => Some(return_type),
            _ => None,
        })
        .expect("function must be exported")
}

#[test]
fn marker_parameters_recorded() {
    let state = "public struct Handle<T> : Copy { val id: Int }\npublic struct Box<T> : Copy { val v: T }\n";
    let state_abi = extract(state);
    let markers: Vec<(&str, &Vec<u32>)> = state_abi
        .symbols
        .iter()
        .filter_map(|s| match s {
            ExportedSymbol::Struct {
                name,
                marker_parameters,
                ..
            } => Some((name.as_str(), marker_parameters)),
            _ => None,
        })
        .collect();
    assert_eq!(markers, vec![("Box", &vec![0]), ("Handle", &vec![])]);

    let parsed = parse_source(state).expect("state must parse");
    let exported = declared_types(&parsed, true);
    let bind = |name: &str| {
        exported
            .get(name)
            .map(|header| (header.clone(), "lib/state".to_string()))
    };
    let api = FileAbi::extract(
        &parse_source(
            "import /lib/state\npublic fun handle(): Handle<String> = handle()\npublic fun box(): Box<String> = box()\n",
        )
        .expect("api must parse"),
        "app/api",
        &bind,
    )
    .expect("ABI must extract");
    let marker_parameters_of = |ty: &AbiType| match ty {
        AbiType::Nominal {
            marker_parameters, ..
        } => marker_parameters.clone(),
        other => panic!("expected a nominal type, got {:?}", other),
    };
    assert_eq!(
        marker_parameters_of(return_type_of(&api, "handle")),
        Vec::<u32>::new()
    );
    assert_eq!(marker_parameters_of(return_type_of(&api, "box")), vec![0]);

    // The marker parameters are covered by the hash.
    assert_hash_differs(
        "public struct Box<T> : Copy { val v: T }\n",
        "public struct Box<T> : Copy { val v: Int }\n",
        "changing which type parameters condition a marker",
    );
}

// --- Generic extensions (D3 of `instance-cache`)

const BOX: &str = "public struct Box<T>(val v: T)\n";

/// compilation-and-abi: "Changing a generic extension body", the ABI half.
#[test]
fn changing_a_generic_extension_body() {
    assert_hash_equal(
        &format!("{}public fun <T> Box<T>.get(): &T = &v\n", BOX),
        &format!(
            "{}public fun <T> Box<T>.get(): &T {{\n    val r = &v\n    return r\n}}\n",
            BOX
        ),
        "a generic extension body",
    );
}

/// compilation-and-abi: "Changing a non-generic extension of a generic type".
#[test]
fn changing_a_non_generic_extension_of_a_generic_type() {
    assert_hash_equal(
        &format!("{}public fun Box<Int>.sum(): Int = v\n", BOX),
        &format!("{}public fun Box<Int>.sum(): Int = v + 1\n", BOX),
        "a non-generic extension body",
    );
}

// --- Definitions of reachable types (D2 and D3 of `codegen-aggregates`)

const LIB_A: &str = "package lib\n\
     struct Secret : Copy { val k: Int }\n\
     public struct Outer : Copy { val s: Secret, val n: Int }\n\
     struct Helper { val h: Int }\n";

/// The ABI of `source` as module `lib/a`, with no imports.
fn extract_lib(source: &str) -> FileAbi {
    FileAbi::extract(&parse_source(source).unwrap(), "lib/a", &no_imports).unwrap()
}

fn reachable_names(abi: &FileAbi) -> Vec<String> {
    abi.type_definitions
        .iter()
        .map(|d| format!("{}::{}", d.module, d.name))
        .collect()
}

const GEO_CORE: &str = "package geo\npublic struct Vec : Copy { val x: Int }\n";
const GEO_SHAPES: &str = "package geo\nimport /geo/core\n\
     public struct Circle : Copy { val center: Vec, val r: Int }\n";

/// The ABIs of `geo/core` and of `geo/shapes`, which imports it, extracted as `extract_abis`
/// does: each file's definitions read first, then each ABI walking all of them.
fn extract_geo(core: &str, shapes: &str) -> (FileAbi, FileAbi) {
    let core = parse_source(core).unwrap();
    let shapes = parse_source(shapes).unwrap();
    let core_exports = declared_types(&core, true);
    let bind_shapes = |name: &str| {
        core_exports
            .get(name)
            .map(|header| (header.clone(), "geo/core".to_string()))
    };
    let mut definitions = type_definitions(&core, "geo/core", &no_imports);
    definitions.extend(type_definitions(&shapes, "geo/shapes", &bind_shapes));
    let lookup = |module: &str, name: &str| {
        definitions
            .iter()
            .find(|d| d.module == module && d.name == name)
            .cloned()
    };
    (
        FileAbi::extract_with_definitions(&core, "geo/core", &no_imports, &lookup).unwrap(),
        FileAbi::extract_with_definitions(&shapes, "geo/shapes", &bind_shapes, &lookup).unwrap(),
    )
}

#[test]
fn a_private_field_type_is_recorded() {
    let abi = extract_lib(LIB_A);
    assert!(abi
        .symbols
        .iter()
        .any(|s| matches!(s, ExportedSymbol::Struct { name, .. } if name == "Outer")));
    assert_eq!(reachable_names(&abi), ["lib/a::Secret"]);
    let AbiTypeMembers::Fields(fields) = &abi.type_definitions[0].members else {
        panic!("Secret is a struct");
    };
    assert_eq!(
        fields,
        &[(
            "k".to_string(),
            false,
            AbiType::Prim(prism_abi::PrimKind::Int)
        )]
    );
}

#[test]
fn a_type_of_a_module_the_importer_does_not_import() {
    let (core, shapes) = extract_geo(GEO_CORE, GEO_SHAPES);
    assert_eq!(reachable_names(&core), Vec::<String>::new());
    assert_eq!(reachable_names(&shapes), ["geo/core::Vec"]);
    assert_eq!(shapes.type_definitions[0].kind(), NominalKind::Struct);
}

#[test]
fn changing_a_reachable_type_changes_the_hashes() {
    // Vec gains a field: the hashes of both geo files change.
    let (core, shapes) = extract_geo(GEO_CORE, GEO_SHAPES);
    let (core2, shapes2) = extract_geo(
        "package geo\npublic struct Vec : Copy { val x: Int, val y: Int }\n",
        GEO_SHAPES,
    );
    assert_ne!(core.abi_hash, core2.abi_hash);
    assert_ne!(shapes.abi_hash, shapes2.abi_hash);

    // The private Secret gains a field: the hashes of lib/a change.
    let lib = extract_lib(LIB_A);
    let secret = extract_lib(&LIB_A.replace("val k: Int", "val k: Int, val j: Int"));
    assert_ne!(lib.abi_hash, secret.abi_hash);

    // The private Helper, which no export reaches, changes: no hash changes.
    let helper = extract_lib(&LIB_A.replace("val h: Int", "val h: Int, var g: Bool"));
    assert_eq!(lib.abi_hash, helper.abi_hash);
}

#[test]
fn a_cycle_through_heap_terminates() {
    let abi = extract_lib(
        "package lib\n\
         enum Node { Leaf(Int), Branch(Heap<Node>, Heap<Tree>) }\n\
         struct Tree { val root: Node? }\n\
         public fun make(t: Tree): Int = 1\n",
    );
    assert_eq!(reachable_names(&abi), ["lib/a::Node", "lib/a::Tree"]);
}

#[test]
fn reachable_types_keep_the_hash_stable_across_reordering() {
    let before = extract_lib(
        "package lib\n\
         struct B { val n: Int }\n\
         struct A { val b: B }\n\
         public fun f(a: A): Int = 1\n\
         public fun g(): Int = 2\n",
    );
    let after = extract_lib(
        "package lib\n\
         public fun g(): Int = 2\n\
         struct A { val b: B }\n\
         public fun f(a: A): Int = 1\n\
         struct B { val n: Int }\n",
    );
    assert_eq!(reachable_names(&before), ["lib/a::A", "lib/a::B"]);
    assert_eq!(before.abi_hash, after.abi_hash);
    let plain = |source: &str| extract_lib(source).abi_hash;
    assert_eq!(
        plain("package lib\npublic fun f(): Int = 1\npublic fun g(): Int = 2\n"),
        plain("package lib\npublic fun g(): Int = 2\npublic fun f(): Int = 1\n")
    );
}

// --- Receivers and contexts in the ABI (receiver-lambdas)

#[test]
fn a_receiver_function_type_round_trips() {
    let abi = FileAbi::extract(
        &parse_source(
            "package layout\npublic struct ColumnScope : Copy {}\npublic fun column(content: ColumnScope.() -> Unit): Unit { content(ColumnScope()) }\npublic fun build(f: mut ColumnScope.(Int) -> Unit): Unit {}",
        )
        .expect("source must parse"),
        "layout/column",
        &no_imports,
    )
    .expect("ABI must extract");
    let parameter_type = |name: &str| {
        abi.symbols
            .iter()
            .find_map(|symbol| match symbol {
                ExportedSymbol::Function {
                    name: function,
                    params,
                    ..
                } if function == name => Some(params[0].ty.clone()),
                _ => None,
            })
            .expect("the function is exported")
    };
    let content = parameter_type("column");
    let AbiType::Fn {
        receiver: true,
        params,
        kinds,
        ..
    } = &content
    else {
        panic!(
            "expected a function type with a receiver, found {:?}",
            content
        );
    };
    assert_eq!(kinds, &[prism_ast::ParameterKind::Plain]);
    let [AbiType::Ref {
        mutable: false,
        inner,
    }] = params.as_slice()
    else {
        panic!(
            "expected the receiver as a shared borrow, found {:?}",
            params
        );
    };
    assert!(
        matches!(&**inner, AbiType::Nominal { module, name, .. } if module == "layout/column" && name == "ColumnScope")
    );
    assert_eq!(content.to_string(), "ColumnScope.() -> Unit");
    assert_eq!(
        parameter_type("build").to_string(),
        "mut ColumnScope.(Int) -> Unit"
    );
}

#[test]
fn receivers_and_contexts_change_the_abi_hash() {
    let prelude = "public struct ColumnScope : Copy {}\npublic struct RowScope : Copy {}\npublic struct Modifier : Copy {}\n";
    let column = |ty: &str| format!("{prelude}public fun column(content: {ty}): Unit {{}}");
    assert_hash_differs(
        &column("ColumnScope.() -> Unit"),
        &column("(&ColumnScope) -> Unit"),
        "dropping a function type's receiver",
    );
    assert_hash_differs(
        &column("ColumnScope.() -> Unit"),
        &column("mut ColumnScope.() -> Unit"),
        "making a function type's receiver mutable",
    );
    let weight = |context: &str| {
        format!("{prelude}context(scope: {context}) public fun Modifier.weight(w: Double): Modifier = this")
    };
    assert_hash_differs(
        &weight("RowScope"),
        &weight("ColumnScope"),
        "changing a context's type",
    );
    assert_hash_differs(
        &weight("RowScope"),
        &format!("{prelude}public fun Modifier.weight(w: Double): Modifier = this"),
        "dropping a context",
    );
}

#[test]
fn extensions_differing_by_context_in_the_abi() {
    let prelude = "public struct ColumnScope : Copy {}\npublic struct RowScope : Copy {}\npublic struct Modifier : Copy {}\n";
    let row = "context(scope: RowScope) public fun Modifier.weight(w: Double): Modifier = this\n";
    let column =
        "context(scope: ColumnScope) public fun Modifier.weight(w: Double): Modifier = this\n";
    let abi = extract(&format!("{prelude}{row}{column}"));
    let contexts: Vec<String> = abi
        .symbols
        .iter()
        .filter_map(|symbol| match symbol {
            ExportedSymbol::Function {
                name,
                context: Some(context),
                ..
            } if name == "weight" => Some(context.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(contexts.len(), 2, "two distinct functions");
    assert_hash_equal(
        &format!("{prelude}{row}{column}"),
        &format!("{prelude}{column}{row}"),
        "reordering extensions differing by context",
    );
    let text: Vec<String> = abi
        .symbols
        .iter()
        .filter_map(ExportedSymbol::declaration_text)
        .filter(|text| text.contains("weight"))
        .collect();
    assert_eq!(
        text,
        [
            "context(ColumnScope) public fun Modifier.weight(w: Double): Modifier",
            "context(RowScope) public fun Modifier.weight(w: Double): Modifier",
        ]
    );
}

// --- Companion values (D4 of `ui-toolkit`)

const GAP_TYPES: &str = r#"
    package lib

    public struct Gap : Copy { val size: Int }

    public struct Gaps : Copy { val None: Gap }
"#;

/// compilation-and-abi: "A struct and its companion value are exported".
#[test]
fn a_struct_and_its_companion_value_are_exported() {
    let abi = extract(&format!(
        "{GAP_TYPES}\npublic val Gap: Gaps = Gaps(Gap(0))\n"
    ));
    let text: Vec<String> = abi
        .symbols
        .iter()
        .filter_map(ExportedSymbol::declaration_text)
        .filter(|text| text.contains(" Gap"))
        .collect();
    assert!(
        text.iter().any(|t| t == "public val Gap: Gaps"),
        "{:?}",
        text
    );
    assert!(
        abi.symbols.iter().any(|symbol| matches!(
            symbol,
            ExportedSymbol::Struct { name, visibility: Visibility::Public, marker: Some(TypeMarker::Copy), .. }
                if name == "Gap"
        )),
        "the struct is exported beside its value"
    );
}

/// compilation-and-abi: "Adding a companion value changes the ABI hash".
#[test]
fn adding_a_companion_value_changes_the_abi_hash() {
    assert_hash_differs(
        GAP_TYPES,
        &format!("{GAP_TYPES}\npublic val Gap: Gaps = Gaps(Gap(0))\n"),
        "adding a companion value",
    );
    assert_hash_equal(
        &format!("{GAP_TYPES}\npublic val Gap: Gaps = Gaps(Gap(0))\n"),
        &format!(
            "package lib\n\npublic val Gap: Gaps = Gaps(Gap(0))\n{}",
            GAP_TYPES.replace("package lib", "")
        ),
        "the order of a struct and its companion value",
    );
}

// --- Operator functions and equality operators (operator-conventions)

const VECTOR: &str = "package geometry\npublic struct Vector2 : Copy { val x: Int, val y: Int }\n";
const MODELS_USER: &str = "package models\npublic struct User { val id: Int, val name: String }\n";

#[test]
fn marking_a_function_operator_changes_the_hash() {
    let plain = format!(
        "{}public fun Vector2.plus(other: Vector2): Vector2 = other\n",
        VECTOR
    );
    let operator = format!(
        "{}public operator fun Vector2.plus(other: Vector2): Vector2 = other\n",
        VECTOR
    );
    assert_hash_differs(&plain, &operator, "marking a function operator");
    let abi = extract(&operator);
    assert!(abi.symbols.iter().any(|symbol| matches!(
        symbol,
        ExportedSymbol::Function { name, is_operator: true, .. } if name == "plus"
    )));
    assert!(extract(&plain).symbols.iter().all(|symbol| !matches!(
        symbol,
        ExportedSymbol::Function {
            is_operator: true,
            ..
        }
    )));
}

#[test]
fn adding_an_equality_operator_changes_the_type_s_definition() {
    let with_equals = format!(
        "{}public operator fun User.equals(other: &User): Bool = id == other.id\n",
        MODELS_USER
    );
    assert_hash_differs(MODELS_USER, &with_equals, "adding an equality operator");
    let abi = extract(&with_equals);
    assert!(abi.symbols.iter().any(|symbol| matches!(
        symbol,
        ExportedSymbol::Struct { name, equality: true, .. } if name == "User"
    )));
    // The definition among the reachable types records it too, so instance keys reaching
    // `User` change.
    let definitions = |src: &str| {
        type_definitions(&parse_source(src).unwrap(), "models/user", &no_imports)
            .into_iter()
            .find(|definition| definition.name == "User")
            .unwrap()
    };
    let (before, after) = (definitions(MODELS_USER), definitions(&with_equals));
    assert!(!before.equality && after.equality);
    assert_ne!(before.hash(), after.hash());
    // An unmarked `equals`, or one on a type of another file, is no equality operator.
    let unmarked = format!(
        "{}public fun User.equals(other: &User): Bool = id == other.id\n",
        MODELS_USER
    );
    assert!(!definitions(&unmarked).equality);
}

#[test]
fn editing_an_operator_body_recompiles_nothing_downstream() {
    let with = |equals: &str, plus: &str| {
        format!(
            "{}public operator fun User.equals(other: &User): Bool = {}\n\
             public operator fun User.plus(other: &User): Int = {}\n",
            MODELS_USER, equals, plus
        )
    };
    assert_hash_equal(
        &with("id == other.id", "id"),
        &with("name == other.name", "id + other.id"),
        "editing an operator body",
    );
}

// --- Vararg parameters (D14 of `vararg`)

#[test]
fn vararg_parameters_round_trip() {
    let abi = extract("public fun sum(vararg xs: Int): Int = xs.size\n");
    let ExportedSymbol::Function { params, .. } = &abi.symbols[0] else {
        panic!("expected a function");
    };
    assert!(params[0].is_vararg);
    // The recorded type is the list the body sees.
    assert_eq!(params[0].ty.to_string(), "List<Int>");
    assert_eq!(params[0].signature_text(), "vararg xs: Int");
    assert_eq!(
        abi.symbols[0].declaration_text().as_deref(),
        Some("public fun sum(vararg xs: Int): Int")
    );
}

#[test]
fn making_a_parameter_vararg_changes_the_hash() {
    assert_hash_differs(
        "public fun sum(xs: List<Int>): Int = 0\n",
        "public fun sum(vararg xs: Int): Int = 0\n",
        "making a parameter vararg",
    );
    assert_hash_equal(
        "public fun sum(vararg xs: Int): Int = 0\n",
        "public fun sum(vararg xs: Int): Int = 1\n",
        "editing a vararg function's body",
    );
}

// --- kotlin-spellings

/// Scenario "Ignored annotations are no part of the ABI": on a declaration, a parameter, a
/// type, a field and a default value, with any arguments.
#[test]
fn ignored_annotations_are_no_part_of_the_abi() {
    assert_hash_equal(
        "public fun area(w: Int, h: Int): Int = w * h\n",
        "@Deprecated(\"Use size\") @Suppress(\"unused\")\npublic fun area(@Suppress(\"x\") w: Int, h: Int): Int = w * h\n",
        "an ignored annotation on a function and its parameter",
    );
    assert_hash_equal(
        "public struct P(val x: Int = 1)\npublic fun f(n: Int = 2): List<Int> = listOf(n)\n",
        "@file:Suppress(\"unused\")\n@Stable public struct P(@field:JvmField val x: @Stable Int = @Suppress(\"x\") 1)\n@JvmName(\"g\") public fun f(n: @JvmSuppressWildcards Int = @Suppress(\"y\") 2): @Immutable List<@Stable Int> = listOf(n)\n",
        "ignored annotations on a file, a struct, a field, types and default values",
    );
}

/// "Library-Only Declarations Are Rejected in the Workspace": only the library's own
/// annotations are, on a declaration or a field.
#[test]
fn only_the_library_s_annotations_are_library_only() {
    for (source, modifier) in [
        ("@Keeper struct S(val n: Int)\n", "@Keeper"),
        ("@Stable @TrackCaller fun f(): Int = 1\n", "@TrackCaller"),
        ("struct S(@Stable @Embedded val n: Int)\n", "@Embedded"),
    ] {
        match extract_err(source) {
            AbiError::LibraryOnlyDeclaration {
                modifier: found, ..
            } => {
                assert_eq!(found, modifier, "{}", source)
            }
            other => panic!("{}: expected E3002, got {:?}", source, other),
        }
    }
    extract("@Stable @Preview(showBackground = true) fun f(): Int = 1\n");
}

/// Scenario "Two spellings, one ABI hash": `@Composable` or `compose`, on a function and on
/// function types, through a nullable and with a receiver.
#[test]
fn two_spellings_one_abi_hash() {
    let kotlin = "public struct RowScope : Copy {}\n\
        @Composable public fun Row(on: Boolean, content: @Composable RowScope.() -> Unit) { }\n\
        @Composable public fun Field(label: @Composable (() -> Unit)? = null) { }\n\
        public fun later(f: escaping @Composable () -> Unit) { }\n";
    let prism = "public struct RowScope : Copy {}\n\
        public compose fun Row(on: Bool, content: compose RowScope.() -> Unit) { }\n\
        public compose fun Field(label: (compose () -> Unit)? = null) { }\n\
        public fun later(f: escaping compose () -> Unit) { }\n";
    assert_hash_equal(kotlin, prism, "the spelling of composables");
    assert_eq!(extract(kotlin).symbols, extract(prism).symbols);
    assert_hash_differs(
        kotlin,
        &kotlin.replace("@Composable public fun Row", "public fun Row"),
        "a function that is no longer composable",
    );
}

/// Scenario "A composable getter changes the ABI hash", and one that is not composable keeps
/// the hash it had.
#[test]
fn a_composable_getter_changes_the_abi_hash() {
    let plain =
        "public struct Theme : Copy { val base: Int }\npublic val Theme.accent: Int get() = base\n";
    let composable = "public struct Theme : Copy { val base: Int }\npublic val Theme.accent: Int @Composable get() = base\n";
    assert_hash_differs(plain, composable, "a getter becoming composable");
    assert_hash_equal(
        composable,
        &composable.replace("= base", "= base + 1"),
        "the body of a composable getter",
    );
    let property = extract(composable)
        .symbols
        .into_iter()
        .find(|symbol| matches!(symbol, ExportedSymbol::ExtensionProperty { .. }))
        .expect("the property");
    assert!(matches!(
        property,
        ExportedSymbol::ExtensionProperty {
            compose_getter: true,
            ..
        }
    ));
    assert_eq!(
        property.declaration_text().as_deref(),
        Some("public val Theme.accent: Int @Composable get()")
    );
}

/// Scenario "Constness changes the ABI hash", and no initializer is part of it.
#[test]
fn constness_changes_the_abi_hash() {
    let plain = "public val Limit: Int = 30\n";
    let constant = "public const val Limit: Int = 30\n";
    assert_hash_differs(plain, constant, "a value becoming constant");
    assert_hash_equal(
        constant,
        "public const val Limit: Int = 40 + 2\n",
        "a constant's initializer",
    );
    let symbol = extract(constant).symbols.remove(0);
    assert!(matches!(symbol, ExportedSymbol::Var { is_const: true, .. }));
    assert_eq!(
        symbol.declaration_text().as_deref(),
        Some("public const val Limit: Int")
    );
    assert_eq!(
        extract(plain).symbols[0].declaration_text().as_deref(),
        Some("public val Limit: Int")
    );
}

// --- smart-casts

/// The ABI of a file of the bundled library.
fn extract_library(src: &str) -> FileAbi {
    FileAbi::extract_with_origin(
        &parse_source(src).expect("source must parse"),
        "prism/test",
        &no_imports,
        &|_, _| None,
        true,
    )
    .expect("ABI must extract")
}

/// Scenario "Fact annotations change the ABI hash": each of `@Asserts` and `@TrueForNull` is a
/// flag of its function's entry, hashed and printed as the annotation.
#[test]
fn fact_annotations_change_the_abi_hash() {
    let texts = |abi: &FileAbi| -> Vec<String> {
        abi.symbols
            .iter()
            .filter_map(ExportedSymbol::declaration_text)
            .collect()
    };
    let annotated = extract_library("@Asserts public fun require(value: Boolean): Unit {}\n");
    let plain = extract_library("public fun require(value: Boolean): Unit {}\n");
    assert_ne!(annotated.abi_hash, plain.abi_hash);
    assert!(
        matches!(
            &annotated.symbols[..],
            [ExportedSymbol::Function {
                asserts: true,
                true_for_null: false,
                ..
            }]
        ),
        "{:?}",
        annotated.symbols
    );
    assert!(
        texts(&annotated)[0].starts_with("@Asserts public fun require"),
        "{:?}",
        texts(&annotated)
    );
    assert!(
        texts(&plain)[0].starts_with("public fun require"),
        "{:?}",
        texts(&plain)
    );

    let annotated =
        extract_library("@TrueForNull public fun isNullOrEmpty(value: &String?): Boolean = true\n");
    let plain = extract_library("public fun isNullOrEmpty(value: &String?): Boolean = true\n");
    assert_ne!(annotated.abi_hash, plain.abi_hash);
    assert!(
        texts(&annotated)[0].starts_with("@TrueForNull public fun isNullOrEmpty"),
        "{:?}",
        texts(&annotated)
    );
    // The two annotations are two flags.
    let asserts =
        extract_library("@Asserts public fun isNullOrEmpty(value: &String?): Boolean = true\n");
    assert_ne!(annotated.abi_hash, asserts.abi_hash);
    // A workspace file may write neither (`E3002`).
    for source in [
        "@Asserts fun require(value: Boolean) {}\n",
        "@TrueForNull fun empty(value: &String?): Boolean = true\n",
    ] {
        assert!(
            matches!(extract_err(source), AbiError::LibraryOnlyDeclaration { .. }),
            "{}",
            source
        );
    }
}

/// Scenario "A body that tests its argument says nothing": what a body tests is no part of
/// its function's entry, so editing it changes no hash.
#[test]
fn a_body_that_tests_its_argument_says_nothing() {
    assert_hash_equal(
        "public fun mustExist(s: &String?) { if (s == null) { stop() } }\nfun stop() {}\n",
        "public fun mustExist(s: &String?) {}\nfun stop() {}\n",
        "removing the test of a body",
    );
    let abi =
        extract("public fun mustExist(s: &String?) { if (s == null) { stop() } }\nfun stop() {}\n");
    assert!(
        matches!(
            &abi.symbols[..],
            [ExportedSymbol::Function {
                asserts: false,
                true_for_null: false,
                ..
            }]
        ),
        "{:?}",
        abi.symbols
    );
}

/// Scenario "A signature over words in the ABI" (`uniform-words`): `Any` is a built-in type of
/// the ABI, recorded by its name alone.
#[test]
fn a_signature_over_words_in_the_abi() {
    let abi = extract("public fun describe(value: Any?): Any = value ?: false\n");
    let symbol = &abi.symbols[0];
    assert_eq!(
        symbol.declaration_text().as_deref(),
        Some("public fun describe(value: Any?): Any")
    );
    let ExportedSymbol::Function {
        params,
        return_type,
        ..
    } = symbol
    else {
        panic!("a function, found {:?}", symbol);
    };
    assert_eq!(
        params[0].ty,
        AbiType::Nullable(Box::new(AbiType::Prim(prism_abi::PrimKind::Any)))
    );
    assert_eq!(*return_type, AbiType::Prim(prism_abi::PrimKind::Any));
    // Nothing of how a word is encoded is in the ABI: the type is its name.
    assert_eq!(return_type.to_string(), "Any");
}

/// Scenario "Any and its nullable differ in the hash, bodies do not" (`uniform-words`): the
/// ABI hash covers `Any` as it covers every built-in type, and no body.
#[test]
fn any_and_its_nullable_differ_in_the_hash_bodies_do_not() {
    let plain = "public fun pick(value: Any): Boolean = value is Double\n";
    assert_hash_differs(
        plain,
        "public fun pick(value: Any?): Boolean = value is Double\n",
        "a parameter becoming nullable",
    );
    assert_hash_equal(
        plain,
        "public fun pick(value: Any): Boolean = value is Char\n",
        "a body testing for another type",
    );
    assert_hash_equal(
        plain,
        "public fun pick(value: Any): Boolean = (value.clone() as? Rc<Double>) != null\n",
        "a body casting instead of testing",
    );
    // `Any` is not another built-in type's hash.
    assert_hash_differs(
        plain,
        "public fun pick(value: Double): Boolean = true\n",
        "a parameter of another built-in type",
    );
}

/// The scenario "Overloads recorded and ordered" of the `compilation-and-abi` spec: each
/// exported function of an overloaded name is its own entry, and their order in the file
/// does not change the hash.
#[test]
fn overloads_recorded_and_ordered() {
    let first = "package lib\n\
        public fun area(r: Double): Double = r\n\
        public fun area(w: Double, h: Double): Double = w\n";
    let swapped = "package lib\n\
        public fun area(w: Double, h: Double): Double = w\n\
        public fun area(r: Double): Double = r\n";
    let abi = extract(first);
    let texts: Vec<String> = abi
        .symbols
        .iter()
        .filter(|symbol| symbol.name() == "area")
        .filter_map(|symbol| symbol.declaration_text())
        .collect();
    assert_eq!(
        texts,
        [
            "public fun area(r: Double): Double",
            "public fun area(w: Double, h: Double): Double"
        ]
    );
    assert_hash_equal(first, swapped, "reordering the overloads of a name");
    let swapped_texts: Vec<String> = extract(swapped)
        .symbols
        .iter()
        .filter(|symbol| symbol.name() == "area")
        .filter_map(|symbol| symbol.declaration_text())
        .collect();
    assert_eq!(texts, swapped_texts);
}

/// The scenario "Adding an overload changes the hash" of the `compilation-and-abi` spec.
#[test]
fn adding_an_overload_changes_the_hash() {
    let before = "package lib\npublic fun area(r: Double): Double = r\n";
    let after = "package lib\n\
        public fun area(r: Double): Double = r\n\
        public fun area(side: Int): Int = side\n";
    assert_hash_differs(before, after, "adding an overload");
    // A private overload is not in the ABI ("A private overload stays out").
    let private = "package lib\n\
        public fun area(r: Double): Double = r\n\
        fun area(s: &String): Double = 0.0\n";
    assert_hash_equal(before, private, "adding a private overload");
}

// --- Classes (the `classes` change)

/// The printed entry of the exported class `name` of `abi`.
fn class_entry(abi: &FileAbi, name: &str) -> Vec<String> {
    abi.symbols
        .iter()
        .find_map(|symbol| match symbol {
            ExportedSymbol::Class {
                visibility,
                name: found,
                class,
            } if found == name => Some(class.render(*visibility, found)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no class {} in {:?}", name, abi.symbols))
}

const TODO_CLASS: &str = "package lib\npublic class Todo(val id: Int) {\n    private var cache: Int = 0\n    var done: Boolean = false\n    fun toggle() { done = !done }\n}\n";

/// compilation-and-abi: "The printed entry of a class" and "The printed properties of a
/// class".
#[test]
fn the_printed_entry_of_a_class() {
    let abi = extract(
        "package lib\npublic class Todo(val id: Int, private val secret: Int, title: String = \"x\") {\n    var done: Boolean = false\n        private set\n    val label: String\n        get() = \"t\"\n    private var cache: Int = 0\n    fun toggle() { done = !done }\n    private fun reset() { }\n    class Mark(val at: Int)\n}\n",
    );
    assert_eq!(
        class_entry(&abi, "Todo"),
        [
            "public class Todo",
            "  constructor(id: Int, secret: Int, title: String = ...)",
            "  var done: Boolean private set",
            "  val id: Int",
            "  val label: String get()",
            "  fun toggle(): Unit",
            "  class Todo.Mark",
        ]
    );
    assert_eq!(
        class_entry(&abi, "Todo.Mark"),
        [
            "public class Todo.Mark",
            "  constructor(at: Int)",
            "  val at: Int"
        ]
    );
}

/// compilation-and-abi: "Changing an inferred member's initializer". A member without a
/// written type is in the entry by name and kind, and its inferred type is in no hash.
#[test]
fn an_inferred_member_is_recorded_by_name() {
    let before = "package lib\npublic class Model {\n    val items = listOf(1)\n    fun total() = items.size\n}\n";
    let after = before.replace("listOf(1)", "listOf(\"a\")");
    let entry = class_entry(&extract(before), "Model");
    assert!(
        entry.contains(&"  val items: <inferred>".to_string()),
        "{:?}",
        entry
    );
    assert!(
        entry.contains(&"  fun total(): <inferred>".to_string()),
        "{:?}",
        entry
    );
    assert_hash_equal(before, &after, "an inferred member's initializer");
}

/// compilation-and-abi: "Edits that keep the hash".
#[test]
fn class_edits_that_keep_the_hash() {
    for (what, old, new) in [
        (
            "a private property added",
            "    private var cache: Int = 0\n",
            "    private var cache: Int = 0\n    private val extra: String = \"x\"\n",
        ),
        (
            "a private property removed",
            "    private var cache: Int = 0\n",
            "",
        ),
        (
            "an initializer",
            "var done: Boolean = false",
            "var done: Boolean = id > 3",
        ),
        (
            "an init block",
            "    fun toggle()",
            "    init { cache = 1 }\n    fun toggle()",
        ),
        ("a body", "done = !done", "done = true"),
    ] {
        assert_hash_equal(TODO_CLASS, &TODO_CLASS.replace(old, new), what);
    }
    let reordered = "package lib\npublic class Todo(val id: Int) {\n    fun toggle() { done = !done }\n    var done: Boolean = false\n    private var cache: Int = 0\n}\n";
    assert_hash_equal(TODO_CLASS, reordered, "the order of the members");
}

/// compilation-and-abi: "Edits that change the hash".
#[test]
fn class_edits_that_change_the_hash() {
    for (what, old, new) in [
        (
            "a var made val",
            "var done: Boolean = false",
            "val done: Boolean = false",
        ),
        (
            "a private setter",
            "var done: Boolean = false\n",
            "var done: Boolean = false\n        private set\n",
        ),
        (
            "a written getter",
            "var done: Boolean = false\n",
            "var done: Boolean = false\n        get() = field\n",
        ),
        (
            "a constructor parameter with a default",
            "Todo(val id: Int)",
            "Todo(val id: Int, rank: Int = 0)",
        ),
        (
            "a member made visible",
            "private var cache: Int = 0",
            "var cache: Int = 0",
        ),
        (
            "a member's signature",
            "fun toggle()",
            "fun toggle(twice: Boolean)",
        ),
        (
            "a default added",
            "Todo(val id: Int)",
            "Todo(val id: Int = 1)",
        ),
    ] {
        assert_hash_differs(TODO_CLASS, &TODO_CLASS.replace(old, new), what);
    }
}

/// A private class has no entry, and changes no hash.
#[test]
fn a_private_class_is_not_exported() {
    let with_class = "package lib\nclass Hidden(val id: Int)\npublic fun one(): Int = 1\n";
    let without = "package lib\npublic fun one(): Int = 1\n";
    assert!(extract(with_class)
        .symbols
        .iter()
        .all(|symbol| !matches!(symbol, ExportedSymbol::Class { .. })));
    assert_hash_equal(with_class, without, "a private class");
}

/// A private subclass reached through an exported signature keeps its superclass out of
/// `FileAbi::type_definitions` and `FileAbi::abi_hash`, both in its declaring file and
/// transitively in files that re-export it, while `type_definitions` still records the private
/// superclass for `ProgramDefinitions` (generic instances' display depth).
#[test]
fn a_reached_private_subclass_hides_its_superclass_from_abi_and_hash() {
    let build = |base_src: &str, a_src: &str, c_src: &str| {
        let base_ast = parse_source(base_src).unwrap();
        let a_ast = parse_source(a_src).unwrap();
        let c_ast = parse_source(c_src).unwrap();

        let base_exports = declared_types(&base_ast, true);
        let a_exports = declared_types(&a_ast, true);
        let bind_a = |name: &str| {
            base_exports
                .get(name)
                .map(|header| (header.clone(), "demo/base".to_string()))
        };
        let bind_c = |name: &str| {
            a_exports
                .get(name)
                .map(|header| (header.clone(), "demo/a".to_string()))
        };

        let mut definitions = type_definitions(&base_ast, "demo/base", &no_imports);
        definitions.extend(type_definitions(&a_ast, "demo/a", &bind_a));
        definitions.extend(type_definitions(&c_ast, "demo/c", &bind_c));
        let lookup = |module: &str, name: &str| {
            definitions
                .iter()
                .find(|d| d.module == module && d.name == name)
                .cloned()
        };

        let a_abi = FileAbi::extract_with_definitions(&a_ast, "demo/a", &bind_a, &lookup).unwrap();
        let c_abi = FileAbi::extract_with_definitions(&c_ast, "demo/c", &bind_c, &lookup).unwrap();
        (definitions, a_abi, c_abi)
    };

    let base_v1 =
        "package demo\npublic open class PubBase {\n    public fun greet(): String = \"hi\"\n}\n";
    let base_v2 = "package demo\npublic open class PubBase {\n    public fun greet(): String = \"hi\"\n    public fun extra(): Int = 1\n}\n";
    let a_pub_base = "package demo\nimport base\nclass PrivSub : PubBase()\npublic fun make(): PrivSub = PrivSub()\n";
    let a_secret_base = "package demo\nopen class SecretBase\nclass PrivSub : SecretBase()\npublic fun make(): PrivSub = PrivSub()\n";
    let c_src = "package demo\nimport a\npublic fun pass(): PrivSub = make()\n";

    let (defs_v1, a_v1, c_v1) = build(base_v1, a_pub_base, c_src);
    let (_defs_v2, a_v2, c_v2) = build(base_v2, a_pub_base, c_src);
    let (_defs_secret, a_secret, c_secret) = build(base_v1, a_secret_base, c_src);

    // ProgramDefinitions keeps PrivateClass with its superclass so generic instances compute
    // the display depth accurately.
    let priv_def = defs_v1
        .iter()
        .find(|d| d.module == "demo/a" && d.name == "PrivSub")
        .expect("PrivSub in ProgramDefinitions");
    assert!(matches!(
        &priv_def.members,
        AbiTypeMembers::PrivateClass {
            superclass: Some(AbiType::Nominal { module, name, .. }),
            ..
        } if module == "demo/base" && name == "PubBase"
    ));

    // FileAbi::type_definitions records ONLY opaque PrivSub (no superclass, no PubBase/SecretBase).
    for abi in [&a_v1, &a_v2, &a_secret] {
        assert_eq!(abi.type_definitions.len(), 1);
        let reached = &abi.type_definitions[0];
        assert_eq!(
            (reached.module.as_str(), reached.name.as_str()),
            ("demo/a", "PrivSub")
        );
        let AbiTypeMembers::Class(class) = &reached.members else {
            panic!(
                "expected opaque Class entry in FileAbi, got {:?}",
                reached.members
            );
        };
        assert!(class.superclass.is_none());
        assert!(class.interfaces.is_empty());
        assert!(class.functions.is_empty());
    }
    assert_eq!(
        a_v1.abi_hash, a_v2.abi_hash,
        "editing PubBase must not change a's ABI hash"
    );
    assert_eq!(
        a_v1.abi_hash, a_secret.abi_hash,
        "changing PrivSub's superclass must not change a's ABI hash"
    );
    assert_eq!(
        c_v1.abi_hash, c_v2.abi_hash,
        "editing PubBase must not change c's ABI hash"
    );
    assert_eq!(
        c_v1.abi_hash, c_secret.abi_hash,
        "changing PrivSub's superclass must not change c's ABI hash"
    );
}

/// `shared-function-values` D4: `inline`, `noinline` and `crossinline` are recorded in the ABI,
/// printed in signatures, and covered by the ABI hash (top-level functions and class members).
#[test]
fn inline_modifiers_in_abi_and_hash() {
    let base = "package demo\n\
        public inline fun apply(\n\
            body: () -> Int,\n\
            noinline kept: () -> Int,\n\
            crossinline nested: () -> Int,\n\
        ): Int = body()\n";
    let abi = extract(base);
    assert_eq!(
        abi.symbols[0].declaration_text().as_deref(),
        Some(
            "public inline fun apply(body: () -> Int, noinline kept: () -> Int, crossinline nested: () -> Int): Int"
        )
    );
    let ExportedSymbol::Function {
        is_inline, params, ..
    } = &abi.symbols[0]
    else {
        panic!("expected Function");
    };
    assert!(*is_inline);
    assert_eq!(params[0].inline_modifier, prism_ast::InlineModifier::None);
    assert_eq!(
        params[1].inline_modifier,
        prism_ast::InlineModifier::Noinline
    );
    assert_eq!(
        params[2].inline_modifier,
        prism_ast::InlineModifier::Crossinline
    );

    assert_hash_differs(
        "package demo\npublic fun run(f: () -> Int): Int = f()\n",
        "package demo\npublic inline fun run(f: () -> Int): Int = f()\n",
        "making a function inline",
    );
    assert_hash_differs(
        "package demo\npublic inline fun run(f: () -> Int): Int = f()\n",
        "package demo\npublic inline fun run(noinline f: () -> Int): Int = f()\n",
        "adding noinline to a parameter",
    );
    assert_hash_differs(
        "package demo\npublic inline fun run(noinline f: () -> Int): Int = f()\n",
        "package demo\npublic inline fun run(crossinline f: () -> Int): Int = f()\n",
        "changing noinline to crossinline",
    );
    assert_hash_differs(
        "package demo\npublic class Runner {\n    public fun run(f: () -> Int): Int = f()\n}\n",
        "package demo\npublic class Runner {\n    public inline fun run(f: () -> Int): Int = f()\n}\n",
        "making a member function inline",
    );
    assert_hash_differs(
        "package demo\npublic class Runner {\n    public inline fun run(f: () -> Int): Int = f()\n}\n",
        "package demo\npublic class Runner {\n    public inline fun run(noinline f: () -> Int): Int = f()\n}\n",
        "adding noinline to a member parameter",
    );

    let member_abi = extract(
        "package demo\npublic class Runner {\n    public inline fun run(noinline f: () -> Int): Int = f()\n}\n",
    );
    let ExportedSymbol::Class {
        visibility,
        name,
        class,
    } = &member_abi.symbols[0]
    else {
        panic!("expected Class");
    };
    let lines = class.render(*visibility, name).join("\n");
    assert!(
        lines.contains("  inline fun run(noinline f: () -> Int): Int"),
        "expected inline member in display_lines, got:\n{}",
        lines
    );
}
