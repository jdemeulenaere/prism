//! End-to-end integration tests for `prism check` driving workspace resolution.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn create_temp_dir(test_name: &str) -> PathBuf {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("prism_cli_e2e_{}_{}", test_name, ts));
    fs::create_dir_all(&path).unwrap();
    path
}

fn prism_bin() -> &'static str {
    env!("CARGO_BIN_EXE_prism")
}

/// The `prism` binary, with a build cache shared by these tests in the temporary directory, so
/// that they exercise the cache without touching the user's (`cache_tests.rs` tests the cache
/// itself).
fn prism() -> Command {
    let mut command = Command::new(prism_bin());
    command.env(
        "PRISM_CACHE",
        std::env::temp_dir().join("prism_cli_e2e_build_cache"),
    );
    command
}

#[test]
fn test_cli_binary_check_single_file_success() {
    let temp = create_temp_dir("single_file");
    let file = temp.join("main.prism");
    fs::write(&file, "fun main(): Int = 42\n").unwrap();

    let output = prism()
        .arg("check")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("✓ Check passed"));
    assert!(stdout.contains("Total units: 1"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_root_anchored_import() {
    let temp = create_temp_dir("root_import");
    let core_dir = temp.join("core");
    let app_dir = temp.join("app");
    fs::create_dir_all(&core_dir).unwrap();
    fs::create_dir_all(&app_dir).unwrap();

    let fmt = core_dir.join("fmt.prism");
    fs::write(
        &fmt,
        "package core\npublic fun format_num(x: Int): Int = x\n",
    )
    .unwrap();

    let main = app_dir.join("main.prism");
    fs::write(
        &main,
        "package app\nimport /core/fmt\nfun main(): Int = format_num(10)\n",
    )
    .unwrap();

    // Check entry file with root-anchored import
    let output = prism()
        .arg("check")
        .arg(&main)
        .output()
        .expect("failed to execute prism CLI");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("✓ Check passed"));
    assert!(stdout.contains("Total units: 2"));
    assert!(stdout.contains("fmt.prism"));
    assert!(stdout.contains("package: core"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_sibling_import() {
    let temp = create_temp_dir("sibling_import");
    let pkg_dir = temp.join("widgets");
    fs::create_dir_all(&pkg_dir).unwrap();

    let button = pkg_dir.join("button.prism");
    fs::write(
        &button,
        "package widgets\npackage fun render_btn(): Int = 1\n",
    )
    .unwrap();

    let page = pkg_dir.join("page.prism");
    fs::write(
        &page,
        "package widgets\nimport button\npublic fun render_page(): Int = render_btn()\n",
    )
    .unwrap();

    let output = prism()
        .arg("check")
        .arg(&page)
        .output()
        .expect("failed to execute prism CLI");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("✓ Check passed"));
    assert!(stdout.contains("Total units: 2"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_check_directory_multi_package() {
    let temp = create_temp_dir("multi_package");
    let core_dir = temp.join("core");
    let app_dir = temp.join("app");
    fs::create_dir_all(&core_dir).unwrap();
    fs::create_dir_all(&app_dir).unwrap();

    let helper = core_dir.join("helper.prism");
    fs::write(&helper, "package core\npublic fun help(): Int = 99\n").unwrap();

    let entry = app_dir.join("entry.prism");
    fs::write(
        &entry,
        "package app\nimport /core/helper\nfun main(): Int = help()\n",
    )
    .unwrap();

    // Check whole workspace directory
    let output = prism()
        .arg("check")
        .arg(&temp)
        .output()
        .expect("failed to execute prism CLI");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("✓ Check passed"));
    assert!(stdout.contains("Total units: 2"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_package_path_mismatch_e1001() {
    let temp = create_temp_dir("mismatch_e1001");
    let sub = temp.join("sub");
    fs::create_dir_all(&sub).unwrap();

    let file = sub.join("view.prism");
    // Directory is sub, but declared package is other.pkg
    fs::write(&file, "package other.pkg\nfun f(): Int = 1\n").unwrap();

    let output = prism()
        .arg("check")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E1001]: package path mismatch"));
    assert!(stderr.contains("does not match declared package 'other.pkg'"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_file_not_found_e1002() {
    let temp = create_temp_dir("missing_e1002");
    let file = temp.join("main.prism");
    fs::write(&file, "import /core/missing\nfun main(): Int = 0\n").unwrap();

    let output = prism()
        .arg("check")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E1002]: imported file not found"));
    assert!(stderr.contains("cannot resolve import '/core/missing'"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_package_heterogeneity_e1003() {
    let temp = create_temp_dir("heterogeneity_e1003");
    let pkg_dir = temp.join("pkg");
    fs::create_dir_all(&pkg_dir).unwrap();

    let f1 = pkg_dir.join("f1.prism");
    let f2 = pkg_dir.join("f2.prism");
    fs::write(&f1, "package pkg\nfun a(): Int = 1\n").unwrap();
    fs::write(&f2, "package other\nfun b(): Int = 2\n").unwrap();

    let output = prism()
        .arg("check")
        .arg(&pkg_dir)
        .output()
        .expect("failed to execute prism CLI");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E1003]: conflicting package in directory"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_mutual_recursion_succeeds() {
    let temp = create_temp_dir("mutual_recursion");
    let pkg_dir = temp.join("cycle");
    fs::create_dir_all(&pkg_dir).unwrap();

    let a = pkg_dir.join("a.prism");
    let b = pkg_dir.join("b.prism");
    fs::write(&a, "package cycle\nimport b\npublic fun a(): Int = 1\n").unwrap();
    fs::write(&b, "package cycle\nimport a\npublic fun b(): Int = 2\n").unwrap();

    let output = prism()
        .arg("check")
        .arg(&a)
        .output()
        .expect("failed to execute prism CLI");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("✓ Check passed"));
    assert!(stdout.contains("Total units: 2"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
#[cfg(unix)]
fn test_cli_binary_symlink_escape_rejected_e1005() {
    let temp = create_temp_dir("cli_symlink_escape");
    let outside = create_temp_dir("cli_outside");
    let secret = outside.join("secret.prism");
    fs::write(&secret, "package pkg\npublic fun secret(): Int = 42\n").unwrap();

    let pkg_dir = temp.join("pkg");
    fs::create_dir_all(&pkg_dir).unwrap();
    let link = pkg_dir.join("escaped.prism");
    std::os::unix::fs::symlink(&secret, &link).unwrap();

    let output = prism()
        .arg("check")
        .arg(&link)
        .output()
        .expect("failed to execute prism CLI");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E1005]: import escapes workspace boundary"));

    fs::remove_dir_all(&temp).ok();
    fs::remove_dir_all(&outside).ok();
}

#[test]
fn test_cli_binary_syntax_error_e2001() {
    let temp = create_temp_dir("syntax_err");
    let file = temp.join("bad.prism");
    fs::write(&file, "fun main(\n").unwrap();

    let output = prism()
        .arg("check")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E2001]: syntax error"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_abi_violation_e3001() {
    let temp = create_temp_dir("abi_e3001");
    let file = temp.join("api.prism");
    // Public function without explicit return type
    fs::write(&file, "public fun compute(x: Int) = x * 2\n").unwrap();

    let output = prism()
        .arg("check")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E3001]: ABI specification violation"));
    assert!(stderr.contains("compute"));
    assert!(stderr.contains(
        "help: declare the type it returns, as in ': Int', or write a block body, which returns 'Unit'"
    ));

    fs::remove_dir_all(&temp).ok();
}

/// The E3001 note names the declaration's position as `line:column`, not as a byte range printed
/// like a pair of positions (`4:1-14:48` for a 13-line file).
#[test]
fn test_cli_binary_abi_violation_note_points_at_the_declaration() {
    let temp = create_temp_dir("abi_e3001_note");
    let file = temp.join("api.prism");
    fs::write(
        &file,
        "\n\n\npublic fun compute(x: Int) = x * 2\n\nfun main() {\n}\n",
    )
    .unwrap();

    let output = prism()
        .arg("check")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("api.prism:4:1\n"), "{stderr}");
    assert!(
        stderr.contains("   = note: ABI violation at 4:1: public function 'compute'"),
        "{stderr}"
    );

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_return_type_mismatch_e4005() {
    let temp = create_temp_dir("return_type_mismatch_e4005");
    let file = temp.join("main.prism");
    fs::write(&file, "fun main(): Int = \"wrong type\"\n").unwrap();

    let output = prism()
        .arg("check")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E4005]: return type mismatch: expected 'Int', found 'String'"));
    assert!(stderr.contains("main.prism:1:19"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_package_visibility_e4007() {
    let temp = create_temp_dir("package_visibility_e4007");
    let core_dir = temp.join("core");
    let app_dir = temp.join("app");
    fs::create_dir_all(&core_dir).unwrap();
    fs::create_dir_all(&app_dir).unwrap();

    let secret = core_dir.join("secret.prism");
    fs::write(
        &secret,
        "package core\npackage fun internal_fn(): Int = 42\n",
    )
    .unwrap();

    let main = app_dir.join("main.prism");
    fs::write(
        &main,
        "package app\nimport /core/secret\nfun main(): Int = internal_fn()\n",
    )
    .unwrap();

    let output = prism()
        .arg("check")
        .arg(&main)
        .output()
        .expect("failed to execute prism CLI");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E4007]: symbol 'internal_fn' in package 'core' has package visibility and cannot be accessed from package 'app'"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_compose_context_e4008() {
    let temp = create_temp_dir("compose_context_e4008");
    let file = temp.join("ui.prism");
    fs::write(
        &file,
        "compose fun Button(): Unit {}\nfun regular(): Unit {\n    Button()\n}\n",
    )
    .unwrap();

    let output = prism()
        .arg("check")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E4008]: composable function 'Button' can only be invoked within a composable context"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_non_exhaustive_when_e4009() {
    let temp = create_temp_dir("when_e4009");
    let file = temp.join("check_when.prism");
    fs::write(
        &file,
        "fun classify(x: Int): String = when (x) { 0 -> \"zero\" }\n",
    )
    .unwrap();

    let output = prism()
        .arg("check")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("error[E4009]: 'when' expression in value position is not exhaustive: '_' is not covered"),
        "{stderr}"
    );
    assert!(
        stderr.contains("help: add a branch for '_', or an 'else -> ...' branch"),
        "{stderr}"
    );

    fs::write(
        &file,
        "enum Shape { Circle(Double), Rect(Double, Double) }\nfun f(s: Shape): Double = when (s) { Shape.Circle(val r) -> r }\n",
    )
    .unwrap();
    let output = prism().arg("check").arg(&file).output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("'Shape.Rect(_, _)' is not covered"),
        "{stderr}"
    );

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_val_immutability_e4003() {
    let temp = create_temp_dir("immutability_e4003");
    let file = temp.join("reassign.prism");
    fs::write(&file, "fun main(): Unit {\n    val x = 1\n    x = 2\n}\n").unwrap();

    let output = prism()
        .arg("check")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E4003]: cannot reassign to immutable 'val' binding 'x'"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_struct_and_nominal_type_success() {
    let temp = create_temp_dir("struct_success");
    let file = temp.join("point.prism");
    fs::write(
        &file,
        "struct Point {\n    val x: Int,\n    val y: Int\n}\n\nfun main(): Int {\n    val p = Point(10, 20)\n    return p.x\n}\n",
    )
    .unwrap();

    let output = prism()
        .arg("check")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("✓ Check passed"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_default_params_success() {
    let temp = create_temp_dir("default_params");
    let file = temp.join("defaults.prism");
    fs::write(
        &file,
        "fun greet(msg: String, count: Int = 1): String = msg\n\nfun main(): String {\n    val a = greet(\"hello\")\n    val b = greet(\"world\", 2)\n    return a\n}\n",
    )
    .unwrap();

    let output = prism()
        .arg("check")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("✓ Check passed"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_exhaustive_enum_when_success() {
    let temp = create_temp_dir("exhaustive_enum_when");
    let file = temp.join("enum_when.prism");
    fs::write(
        &file,
        "enum Status {\n    Active,\n    Inactive\n}\n\nfun describe(s: Status): Int = when (s) {\n    Active -> 1,\n    Inactive -> 0\n}\n",
    )
    .unwrap();

    let output = prism()
        .arg("check")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("✓ Check passed"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_top_level_return_rejected_e4005() {
    let temp = create_temp_dir("top_level_return");
    let file = temp.join("top_return.prism");
    fs::write(&file, "val x = return 10\n").unwrap();

    let output = prism()
        .arg("check")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E4005]"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_unannotated_private_block_function_success() {
    let temp = create_temp_dir("unannotated_block_fn");
    let file = temp.join("block_fn.prism");
    fs::write(
        &file,
        "fun do_side_effect() {\n    val x = 1\n}\n\nfun main(): Unit {\n    do_side_effect()\n}\n",
    )
    .unwrap();

    let output = prism()
        .arg("check")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("✓ Check passed"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_field_access_through_annotated_params_success() {
    let temp = create_temp_dir("annotated_field_access");
    let file = temp.join("users.prism");
    fs::write(
        &file,
        "struct User {\n    val id: Int\n    var name: String\n}\nfun byValue(user: User): String = user.name.clone()\nfun byRef(user: &User): String = user.name.clone()\nfun byMut(user: &mut User, n: String): Unit {\n    user.name = n\n}\n",
    )
    .unwrap();

    let output = prism()
        .arg("check")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("✓ Check passed"));

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_field_access_on_imported_struct_success() {
    let temp = create_temp_dir("imported_struct_field_access");
    let pkg_dir = temp.join("models");
    fs::create_dir_all(&pkg_dir).unwrap();

    fs::write(
        pkg_dir.join("user.prism"),
        "package models\npublic struct User {\n    val id: Int\n    var name: String\n}\n",
    )
    .unwrap();

    let service = pkg_dir.join("service.prism");
    fs::write(
        &service,
        "package models\nimport user\npublic fun rename(user: &mut User, n: String): Unit {\n    user.name = n\n}\npublic fun nameOf(user: &User): String = user.name.clone()\n",
    )
    .unwrap();

    let output = prism()
        .arg("check")
        .arg(&service)
        .output()
        .expect("failed to execute prism CLI");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("✓ Check passed"));
    assert!(stdout.contains("Total units: 2"));

    fs::remove_dir_all(&temp).ok();
}

/// A block-bodied exported function without a return type returns `Unit` (D1 of
/// `unit-return-inference`); E4011 is only reachable without Phase 1 (checker tests).
#[test]
fn test_cli_binary_block_bodied_export_without_return_type_checks() {
    let temp = create_temp_dir("missing_return_e4011");
    let file = temp.join("api.prism");
    fs::write(&file, "public fun greet(name: String) {\n}\n").unwrap();

    let output = prism()
        .arg("check")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{}", stderr);

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_syntax_error_location_and_lexer_message() {
    let temp = create_temp_dir("syntax_location");
    let lexer_err = temp.join("lexer.prism");
    fs::write(&lexer_err, "fun f(): Int = 1\nfun g(): String = \"\\q\"\n").unwrap();
    let too_deep = temp.join("deep.prism");
    fs::write(
        &too_deep,
        format!("fun f(): Int = {}1{}\n", "(".repeat(300), ")".repeat(300)),
    )
    .unwrap();

    let output = prism()
        .arg("check")
        .arg(&lexer_err)
        .output()
        .expect("failed to execute prism CLI");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E2001]: syntax error"), "{}", stderr);
    assert!(stderr.contains("lexer.prism:2:19"), "{}", stderr);
    assert!(
        stderr.contains("Unknown escape sequence '\\q'"),
        "{}",
        stderr
    );
    assert!(!stderr.contains("<Error"), "{}", stderr);

    let output = prism()
        .arg("check")
        .arg(&too_deep)
        .output()
        .expect("failed to execute prism CLI");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E2002]: syntax error"), "{}", stderr);

    fs::remove_dir_all(&temp).ok();
}

/// Scenario "Annotations nested in arguments to any depth" (`syntax`): 100,000 annotations
/// nested in one another's arguments are one token, read in a loop. The lexer once read each
/// nested list by calling itself, and `prism check` aborted with a stack overflow.
#[test]
fn test_cli_binary_annotations_nested_to_any_depth_are_one_annotation() {
    let temp = create_temp_dir("nested_annotations");
    let depth = 100_000;
    let nested = temp.join("nested.prism");
    fs::write(
        &nested,
        format!(
            "{}\"x\"{}\nfun f(): Int = 1\n",
            "@Suppress(".repeat(depth),
            ")".repeat(depth)
        ),
    )
    .unwrap();
    let open = temp.join("open.prism");
    fs::write(
        &open,
        format!("{}\nfun f(): Int = 1\n", "@Suppress(".repeat(depth)),
    )
    .unwrap();

    let output = prism()
        .arg("check")
        .arg(&nested)
        .output()
        .expect("failed to execute prism CLI");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{}", stderr);

    let output = prism()
        .arg("check")
        .arg(&open)
        .output()
        .expect("failed to execute prism CLI");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E2001]: syntax error"), "{}", stderr);
    assert!(stderr.contains("open.prism:1:1"), "{}", stderr);
    assert!(
        stderr.contains("Expected ')' to close the arguments of '@Suppress'"),
        "{}",
        stderr
    );

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_imported_signatures_keep_their_declared_types() {
    let temp = create_temp_dir("imported_signature_types");
    for dir in ["lib", "model", "svc", "app"] {
        fs::create_dir_all(temp.join(dir)).unwrap();
    }
    fs::write(
        temp.join("lib/h.prism"),
        "package lib\npublic fun hof(f: ((Int) -> Int) -> Int): Int = f { k -> k + 1 }\npublic fun pick(f: (Int) -> Int?): Int = 1\n",
    )
    .unwrap();
    fs::write(
        temp.join("model/types.prism"),
        "package model\npublic struct Item {\n    val price: Int\n}\n",
    )
    .unwrap();
    // `svc/api` binds `Item` to `model/types` in its ABI.
    fs::write(
        temp.join("svc/api.prism"),
        "package svc\nimport /model/types\npublic fun first(): Item = Item(1)\n",
    )
    .unwrap();
    let main = temp.join("app/main.prism");
    fs::write(
        &main,
        "package app\nimport /lib/h\nimport /svc/api\nimport /model/types\nfun g(): Int = hof { k -> k(1) }\nfun p(): Int = pick { x -> null }\nfun q(): Int = first().price\n",
    )
    .unwrap();

    let output = prism()
        .arg("check")
        .arg(&main)
        .output()
        .expect("failed to execute prism CLI");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{}", stderr);

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_member_of_unimported_type_e4014() {
    let temp = create_temp_dir("member_of_unimported_type_e4014");
    for dir in ["model", "svc", "app"] {
        fs::create_dir_all(temp.join(dir)).unwrap();
    }
    fs::write(
        temp.join("model/types.prism"),
        "package model\npublic struct Item {\n    val price: Int\n}\n",
    )
    .unwrap();
    fs::write(
        temp.join("svc/api.prism"),
        "package svc\nimport /model/types\npublic fun first(): Item = Item(1)\npublic fun send(i: Item): Unit { }\n",
    )
    .unwrap();
    let main = temp.join("app/main.prism");
    fs::write(
        &main,
        "package app\nimport /svc/api\nfun keep() {\n    send(first())\n}\nfun price(): Int = first().price\n",
    )
    .unwrap();

    let output = prism()
        .arg("check")
        .arg(&main)
        .output()
        .expect("failed to execute prism CLI");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E4014]"), "{}", stderr);
    assert!(stderr.contains("add 'import /model/types'"), "{}", stderr);
    assert_eq!(stderr.matches("error[").count(), 1, "{}", stderr);

    fs::remove_dir_all(&temp).ok();
}

#[test]
fn test_cli_binary_nonexistent_target_e1000() {
    let temp = create_temp_dir("missing_target_e1000");

    for missing in [temp.join("nowhere.prism"), temp.join("nowhere")] {
        let output = prism()
            .arg("check")
            .arg(&missing)
            .output()
            .expect("failed to execute prism CLI");

        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("error[E1000]"), "stderr: {}", stderr);
    }

    fs::remove_dir_all(&temp).ok();
}

#[test]
#[cfg(unix)]
fn test_cli_binary_symlinked_directory_entry_rejected_e1005() {
    let temp = create_temp_dir("cli_dir_symlink_escape");
    let outside = create_temp_dir("cli_dir_outside");
    fs::write(
        outside.join("secret.prism"),
        "package pkg\npublic fun secret(): Int = 42\n",
    )
    .unwrap();

    let pkg_dir = temp.join("pkg");
    fs::create_dir_all(&pkg_dir).unwrap();
    fs::write(
        pkg_dir.join("a.prism"),
        "package pkg\npublic fun a(): Int = 1\n",
    )
    .unwrap();
    std::os::unix::fs::symlink(outside.join("secret.prism"), pkg_dir.join("link.prism")).unwrap();

    // Both the package directory and the workspace root that contains it reject the entry.
    for target in [&pkg_dir, &temp] {
        let output = prism()
            .arg("check")
            .arg(target)
            .output()
            .expect("failed to execute prism CLI");

        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("error[E1005]"), "stderr: {}", stderr);
    }

    fs::remove_dir_all(&temp).ok();
    fs::remove_dir_all(&outside).ok();
}

/// Runs `prism dump-typed-tree` on a single-file workspace holding `source`.
fn dump_typed_tree(test_name: &str, source: &str) -> std::process::Output {
    let temp = create_temp_dir(test_name);
    let file = temp.join("main.prism");
    fs::write(&file, source).unwrap();
    let output = prism()
        .arg("dump-typed-tree")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");
    fs::remove_dir_all(&temp).ok();
    output
}

/// typed-tree: "Dumping a file".
#[test]
fn test_cli_binary_dump_typed_tree_is_deterministic() {
    let source = "fun f(a: Int): Int = a + 1\n";
    let first = dump_typed_tree("dump_first", source);
    let second = dump_typed_tree("dump_second", source);
    assert!(first.status.success());
    assert!(second.status.success());
    let text = String::from_utf8_lossy(&first.stdout);
    assert!(text.contains("fun main::f(a: Int): Int @1:1"), "{}", text);
    assert!(text.contains("binary +: Int @1:22"), "{}", text);
    assert_eq!(first.stdout, second.stdout);
}

/// Runs `prism` with `arguments` and then the path of a single-file workspace holding `source`,
/// returning its standard output; the command must succeed.
fn prism_output_on(test_name: &str, arguments: &[&str], source: &str) -> String {
    let temp = create_temp_dir(test_name);
    let file = temp.join("main.prism");
    fs::write(&file, source).unwrap();
    let output = prism()
        .args(arguments)
        .arg("main.prism")
        .current_dir(&temp)
        .output()
        .expect("failed to execute prism CLI");
    fs::remove_dir_all(&temp).ok();
    assert!(
        output.status.success(),
        "prism {:?}: {}",
        arguments,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).to_string()
}

/// compose: "The two spellings compile alike" (D1 of `kotlin-spellings`). The second source
/// is the first with `compose` for `@Composable` and `Bool` for `Boolean`, padded so that every
/// token keeps its line and column, since the dumps print positions.
#[test]
fn test_cli_binary_the_two_spellings_compile_alike() {
    let kotlin = "import /prism/compose/runtime/composition\nimport /prism/compose/runtime/state\nimport /prism/core\n\
        public struct RowScope : Copy {}\n\
        @Composable public fun Row(on: Int, content: @Composable RowScope.() -> Unit) { val scope = RowScope(); if (on > 0) { scope.content() } }\n\
        @Composable public fun Label(text: &String, bold: Boolean, extra: (@Composable () -> Unit)?) { if (bold) { println(text) } }\n\
        @Composable public fun Screen(on: State<Int>) { Row(on.value) { Label(\"on\", true, null) } }\n\
        fun main() { val on = mutableStateOf(1); val c = composition { Screen(on) }; on.value = 0; println(c.recompose()) }\n";
    let prism_spelling = kotlin
        .replace("@Composable public fun", "public compose     fun")
        .replace("@Composable", "compose    ")
        .replace("Boolean", "Bool   ");
    assert!(!prism_spelling.contains('@') && !prism_spelling.contains("Boolean"));
    assert_eq!(prism_spelling.len(), kotlin.len());
    for (name, arguments) in [
        ("check", &["check"][..]),
        ("typed_tree", &["dump-typed-tree"]),
        ("mir", &["dump-mir"]),
        ("composed_mir", &["dump-mir", "--composed"]),
        ("abi", &["abi"]),
        ("run", &["run", "--check-allocations"]),
    ] {
        let first = prism_output_on(&format!("spelling_kotlin_{}", name), arguments, kotlin);
        let second = prism_output_on(
            &format!("spelling_prism_{}", name),
            arguments,
            &prism_spelling,
        );
        assert!(!first.is_empty(), "prism {:?} printed nothing", arguments);
        assert_eq!(first, second, "prism {:?}", arguments);
    }
}

/// typed-tree: "Dumping a file with type errors".
#[test]
fn test_cli_binary_dump_typed_tree_with_type_errors() {
    let output = dump_typed_tree("dump_type_error", "fun f(): Int = nope + 1\n");
    assert!(!output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stdout.contains("fun main::f(): Int @1:1"), "{}", stdout);
    assert!(stdout.contains("error: <error> @1:16"), "{}", stdout);
    assert!(stderr.contains("error[E4001]"), "{}", stderr);
}

/// typed-tree: "Dumping a file with a syntax error".
#[test]
fn test_cli_binary_dump_typed_tree_with_a_syntax_error() {
    let output = dump_typed_tree("dump_syntax_error", "fun f(: Int = 1\n");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(stderr.contains("error[E2"), "{}", stderr);
}

/// Runs `prism dump-mir` on a single-file workspace holding `source`.
fn dump_mir(test_name: &str, source: &str) -> std::process::Output {
    let temp = create_temp_dir(test_name);
    let file = temp.join("main.prism");
    fs::write(&file, source).unwrap();
    let output = prism()
        .arg("dump-mir")
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");
    fs::remove_dir_all(&temp).ok();
    output
}

/// mir: "Dumping a file".
#[test]
fn test_cli_binary_dump_mir_is_deterministic() {
    let source = "fun f(a: Int): Int = a + 1\n";
    let first = dump_mir("dump_mir_first", source);
    let second = dump_mir("dump_mir_second", source);
    assert!(first.status.success());
    assert!(second.status.success());
    let text = String::from_utf8_lossy(&first.stdout);
    assert!(text.contains("fun main::f(_1: Int): Int @1:1"), "{}", text);
    assert!(text.contains("_0 = copy _1 + const 1 @1:22"), "{}", text);
    assert_eq!(first.stdout, second.stdout);
}

/// mir: "Counted MIR Dump" (`count-optimizer`): `prism dump-mir --counted` prints the counted
/// phase of `examples/run/main.prism`, in the naive mode as in the default one.
#[test]
fn the_counted_mir_dump_prints_its_phase() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/run/main.prism");
    for counts in ["all", "naive"] {
        let output = prism()
            .env("PRISM_COUNTS", counts)
            .args(["dump-mir", "--counted"])
            .arg(&example)
            .output()
            .expect("failed to execute prism CLI");
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(text.contains("\nphase counted\n"), "{}", text);
    }
    let output = prism()
        .env("PRISM_COUNTS", "-nothing")
        .args(["dump-mir", "--counted"])
        .arg(&example)
        .output()
        .expect("failed to execute prism CLI");
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("PRISM_COUNTS: `-nothing`"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// execution: "A naive library under an optimized program" (`count-optimizer`): with
/// `PRISM_COUNTS_LIBRARY=1` the library is compiled from its sources in the naive mode, and a
/// program adding to and reading from a list of objects prints what the default mode prints.
#[test]
fn a_naive_library_under_an_optimized_program() {
    let temp = create_temp_dir("naive_library");
    let file = temp.join("main.prism");
    fs::write(
        &file,
        "import /prism/collections/mutable_list_of\nimport /prism/core\nclass Child(val id: Int)\nfun main() {\n    val xs = mutableListOf(Child(1))\n    for (i in 2..<6) { xs.add(Child(i)) }\n    var total = 0\n    for (c in xs) { total += c.id }\n    println(total * 100 + xs[3].id)\n}\n",
    )
    .unwrap();
    let run = |counts: &str, library: &str| {
        let output = prism()
            .env("PRISM_CACHE", temp.join("cache"))
            .env("PRISM_COUNTS", counts)
            .env("PRISM_COUNTS_LIBRARY", library)
            .args(["run", "--check-allocations"])
            .arg(&file)
            .output()
            .expect("failed to execute prism CLI");
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stdout).to_string(),
            String::from_utf8_lossy(&output.stderr).to_string(),
        )
    };
    let optimized = run("all", "");
    assert_eq!(optimized, (Some(0), "1504\n".to_string(), String::new()));
    assert_eq!(run("naive", "1"), optimized);
    fs::remove_dir_all(&temp).ok();
}

/// mir: "Dumping a file with type errors".
#[test]
fn test_cli_binary_dump_mir_with_type_errors() {
    let output = dump_mir("dump_mir_type_error", "fun f(): Int = nope + 1\n");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(stderr.contains("error[E4001]"), "{}", stderr);
}

/// Runs `prism <args...> main.prism` on a single-file workspace holding `source`.
fn run_on_source(test_name: &str, args: &[&str], source: &str) -> std::process::Output {
    let temp = create_temp_dir(test_name);
    let file = temp.join("main.prism");
    fs::write(&file, source).unwrap();
    let output = prism()
        .args(args)
        .arg(&file)
        .output()
        .expect("failed to execute prism CLI");
    fs::remove_dir_all(&temp).ok();
    output
}

/// mir: "Dumping elaborated MIR".
#[test]
fn test_cli_binary_dump_elaborated_mir() {
    let take = "fun take(s: Buffer) {} struct Buffer : Clone { val inner: Inner } struct Inner : Clone { val n: Int }\n";
    let passing = format!("{}fun f(s: Buffer) {{ take(s) }}\n", take);
    let output = run_on_source("dump_elaborated", &["dump-mir", "--elaborated"], &passing);
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{}", text);
    assert!(
        text.starts_with("module main\nphase elaborated\n"),
        "{}",
        text
    );
    let f = &text[text.find("fun main::f").unwrap()..];
    assert!(!f.contains("drop"), "{}", text);

    let failing = format!("{}fun g(s: Buffer) {{ take(s); take(s) }}\n", take);
    let output = run_on_source(
        "dump_elaborated_errors",
        &["dump-mir", "--elaborated"],
        &failing,
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(
        output.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        stderr.contains("error[E5001]: use of moved value 's'"),
        "{}",
        stderr
    );

    let output = run_on_source("dump_built_with_borrow_errors", &["dump-mir"], &failing);
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{}", text);
    assert!(text.starts_with("module main\nfun "), "{}", text);
    assert!(text.contains("drop _1"), "{}", text);
}

/// diagnostics: "Rendered related location", through `prism check`.
#[test]
fn test_cli_binary_check_renders_a_use_after_move() {
    let output = run_on_source(
        "check_use_after_move",
        &["check"],
        "fun take(s: Buffer) {} struct Buffer : Clone { val inner: Inner } struct Inner : Clone { val n: Int }\nfun f(s: Buffer) { take(s); take(s) }\n",
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(
        lines[0], "error[E5001]: use of moved value 's'",
        "{}",
        stderr
    );
    assert!(lines[1].ends_with("main.prism:2:34"), "{}", stderr);
    assert!(
        lines[3].ends_with("^ value used here after move"),
        "{}",
        stderr
    );
    assert!(lines[4].ends_with("main.prism:2:25"), "{}", stderr);
    assert!(lines[6].ends_with("^ value moved here"), "{}", stderr);
    assert_eq!(
        lines[7],
        "   = note: 's' has type 'Buffer', which is not 'Copy'"
    );
    assert_eq!(lines[8], "   = help: clone it where it moves: 's.clone()'");
}

/// ownership: "Continue skips a declaration that the condition reads", through `prism check`.
#[test]
fn test_cli_binary_check_renders_an_uninitialized_read() {
    let output = run_on_source(
        "check_uninitialized",
        &["check"],
        "fun next(): Int = 0\nfun f(c: Bool) { do { val s = \"a\"; if (c) continue; val x = next() } while (x > 0) }\n",
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("error[E5002]: use of possibly uninitialized value 'x'\n"),
        "{}",
        stderr
    );
    assert!(stderr.contains("main.prism:2:43\n"), "{}", stderr);
    assert!(
        stderr.contains("^^^^^^^^ the declaration of 'x' is skipped here"),
        "{}",
        stderr
    );
}

/// Whether `line` holds `<label>0x` followed by 64 lowercase hexadecimal digits.
fn has_full_hash(text: &str, label: &str) -> bool {
    text.lines().any(|line| {
        line.split(label).nth(1).is_some_and(|rest| {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
            digits.len() == 64 && digits.chars().all(|c| !c.is_ascii_uppercase())
        })
    })
}

/// compilation-and-abi: "Exported block body without a return type recorded as Unit": `prism
/// abi` prints `: Unit`, with the hash of the file writing it (D1 of `unit-return-inference`).
#[test]
fn exported_block_body_without_a_return_type_recorded_as_unit() {
    let without = "public fun log(x: Int) {\n}\npackage fun Int.show() {\n}\n";
    let with = "public fun log(x: Int): Unit {\n}\npackage fun Int.show(): Unit {\n}\n";
    let first = run_on_source("block_body_unit_without", &["abi"], without);
    let second = run_on_source("block_body_unit_with", &["abi"], with);
    assert!(first.status.success() && second.status.success());
    let stdout = String::from_utf8_lossy(&first.stdout);
    assert!(
        stdout.contains("public fun log(x: Int): Unit"),
        "{}",
        stdout
    );
    assert!(
        stdout.contains("package fun Int.show(): Unit"),
        "{}",
        stdout
    );
    assert_eq!(stdout, String::from_utf8_lossy(&second.stdout));
}

/// compilation-and-abi: "Hashes printed in full".
#[test]
fn hashes_printed_in_full() {
    let source = "public fun f(x: Int): Int = x\n";
    let abi = run_on_source("hashes_in_full_abi", &["abi"], source);
    assert!(abi.status.success());
    let stdout = String::from_utf8_lossy(&abi.stdout);
    assert!(has_full_hash(&stdout, "ABI Hash: 0x"));
    // `prism abi` prints no other hash (D3 of `instance-cache`).
    let hashes = stdout.lines().filter(|line| line.contains("0x")).count();
    assert_eq!(hashes, 1, "{}", stdout);
    let generic = run_on_source(
        "hashes_in_full_generic",
        &["abi"],
        "public fun <T> keep(x: T): T = x\n",
    );
    let stdout = String::from_utf8_lossy(&generic.stdout);
    assert!(!stdout.contains("Interface Hash"), "{}", stdout);
    assert_eq!(stdout.lines().filter(|line| line.contains("0x")).count(), 1);

    let check = run_on_source("hashes_in_full_check", &["check", "--no-cache"], source);
    assert!(check.status.success());
    assert!(has_full_hash(
        &String::from_utf8_lossy(&check.stdout),
        "ABI: 0x"
    ));
}

/// "Relative entry path resolved before root discovery" (`package-resolution`): the entry is
/// made absolute against the current directory, so a package directory can be checked from
/// inside itself, by file or by directory, with imports resolving as for the absolute path.
#[test]
fn test_cli_relative_entry_path_resolved_before_root_discovery() {
    let temp = create_temp_dir("relative_entry");
    let core_dir = temp.join("core");
    let ui_dir = temp.join("app").join("ui");
    fs::create_dir_all(&core_dir).unwrap();
    fs::create_dir_all(&ui_dir).unwrap();
    fs::write(
        core_dir.join("fmt.prism"),
        "package core\npublic fun format_num(x: Int): Int = x\n",
    )
    .unwrap();
    fs::write(
        ui_dir.join("views.prism"),
        "package app.ui\npackage fun view(): Int = 1\n",
    )
    .unwrap();
    fs::write(
        ui_dir.join("main.prism"),
        "package app.ui\nimport /core/fmt\nimport views\nfun main(): Int = format_num(view())\n",
    )
    .unwrap();

    for argument in [
        "main.prism",
        "./main.prism",
        "../ui/main.prism",
        ".",
        "../ui",
    ] {
        let output = prism()
            .current_dir(&ui_dir)
            .arg("check")
            .arg(argument)
            .output()
            .expect("failed to execute prism CLI");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{argument}: {stdout}{stderr}");
        assert!(stdout.contains("✓ Check passed"), "{argument}: {stdout}");
        assert!(stdout.contains("package: app.ui"), "{argument}: {stdout}");
        // Paths inside the current directory are shown relative to it.
        assert!(stdout.contains("  - main.prism ("), "{argument}: {stdout}");
    }

    // A mismatch is still reported from a relative path, with the file as the user can name it.
    fs::write(ui_dir.join("main.prism"), "package app.models\n").unwrap();
    fs::remove_file(ui_dir.join("views.prism")).unwrap();
    let output = prism()
        .current_dir(&ui_dir)
        .arg("check")
        .arg("main.prism")
        .output()
        .expect("failed to execute prism CLI");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E1001]"), "{stderr}");
    assert!(stderr.contains("  --> main.prism:1:1"), "{stderr}");

    fs::remove_dir_all(&temp).ok();
}

/// compilation-and-abi: "A private field type is recorded", through `prism abi`.
#[test]
fn a_private_field_type_is_recorded_by_prism_abi() {
    let temp = create_temp_dir("private_field_type_abi");
    let lib = temp.join("lib");
    fs::create_dir_all(&lib).unwrap();
    fs::write(
        lib.join("a.prism"),
        "package lib\n\
         struct Secret : Copy { val k: Int }\n\
         public struct Outer : Copy { val s: Secret, val n: Int }\n\
         struct Helper { val h: Int }\n",
    )
    .unwrap();
    let output = prism()
        .current_dir(&temp)
        .arg("abi")
        .arg("lib/a.prism")
        .output()
        .expect("failed to execute prism CLI");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{}", stdout);
    let tail: Vec<&str> = stdout.lines().skip(2).collect();
    assert_eq!(
        tail,
        [
            "Exported Symbols (1):",
            "  public struct Outer : Copy { val s: Secret, val n: Int }",
            "Reachable Types (1):",
            "  struct lib/a::Secret : Copy { val k: Int }",
        ],
        "{}",
        stdout
    );
    assert!(!stdout.contains("Helper"), "{}", stdout);
    fs::remove_dir_all(&temp).ok();
}

/// type-system: "Converting a function value through a nullable parameter" (D8 of `closures`):
/// the mismatch suggests a closure that calls the value, and a named function gets no help.
#[test]
fn test_cli_binary_function_value_conversion_help() {
    let output = run_on_source(
        "function_value_conversion_help",
        &["check"],
        "fun show(n: Int?) {}\n\
         fun each(f: (Int) -> Unit) { f(1) }\n\
         fun all(g: ((Int?) -> Unit) -> Unit) {}\n\
         fun main() { val g: (Int?) -> Unit = show; each(g); all(each) }\n",
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(stderr.matches("error[E4004]").count(), 2, "{stderr}");
    assert!(
        stderr.contains("help: wrap it in a closure that calls it: '{ x -> g(x) }'"),
        "{stderr}"
    );
    assert_eq!(
        stderr.matches("closure that calls it").count(),
        1,
        "{stderr}"
    );
}

/// The replacement files of edit scripts (`main.prism.v2`, D16 of `hot-reload`) are no sources:
/// checking a directory that holds them reads only its `.prism` files.
#[test]
fn replacement_files_of_edit_scripts_are_not_sources() {
    let temp = create_temp_dir("replacement_files");
    fs::write(
        temp.join("main.prism"),
        "import /prism/core\nfun main() { println(1) }\n",
    )
    .unwrap();
    fs::write(temp.join("main.prism.v2"), "this is not Prism (\n").unwrap();
    for target in [temp.clone(), temp.join("main.prism")] {
        let output = prism()
            .arg("check")
            .arg(&target)
            .output()
            .expect("failed to execute prism CLI");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("Total units: 1"));
    }
    fs::remove_dir_all(&temp).ok();
}

/// build-cache: "A check report without library lines".
#[test]
fn a_check_report_without_library_lines() {
    let dir = std::env::temp_dir().join(format!(
        "prism_report_without_library_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("main.prism"),
        "import /prism/core\nfun main() { println(1) }\n",
    )
    .unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_prism"))
        .current_dir(&dir)
        .args(["check", "--no-cache", "main.prism"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{}", stdout);
    assert!(stdout.contains("Total units: 1"), "{}", stdout);
    let listed: Vec<&str> = stdout
        .lines()
        .filter(|line| line.starts_with("  - "))
        .collect();
    assert_eq!(listed.len(), 1, "{}", stdout);
    assert!(listed[0].starts_with("  - main.prism"), "{}", stdout);
    assert!(!stdout.contains("prism/"), "{}", stdout);
    std::fs::remove_dir_all(&dir).ok();
}

/// classes: "An inferred property read in its file and from another". The help of `E4043`
/// quotes the declaration with the type its own file infers written in: the line to write.
/// A second run, from the cache, says the same.
#[test]
fn test_cli_binary_unwritten_member_help_quotes_the_line_to_write() {
    let temp = create_temp_dir("unwritten_member_help");
    let app = temp.join("app");
    fs::create_dir_all(&app).unwrap();
    fs::write(
        app.join("model.prism"),
        r#"package app

import /prism/collections/list_of

public class Todo(val id: Int)

public class Model {
    val items = listOf(1, 2)
    var count = 0
    internal var names = listOf("a")
        private set
    val maybe = if (count > 0) Todo(2) else null

    fun total() = items.size + count
    fun pick() =
        items[0]
    fun todo(id: Int) = Todo(id)

    class Inner {
        val made = listOf(true)
    }
}
"#,
    )
    .unwrap();
    let main = app.join("main.prism");
    fs::write(
        &main,
        r#"package app

import /prism/core
import model

fun main() {
    val m = Model()
    println(m.count)
    println(m.items.size)
    println(m.names.size)
    println(m.maybe?.id ?: 0)
    println(m.total())
    println(m.pick())
    println(m.todo(3).id)
    println(Model.Inner().made.size)
}
"#,
    )
    .unwrap();

    for _ in 0..2 {
        let output = prism()
            .arg("check")
            .arg(&main)
            .output()
            .expect("failed to execute prism CLI");
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(stderr.matches("error[E4043]").count(), 7, "{}", stderr);
        assert!(
            stderr.contains("error[E4043]: 'items' of the class 'Model' has no written type, so only its own file, 'app/model', can use it"),
            "{}",
            stderr
        );
        for line in [
            "val items: List<Int> = listOf(1, 2)",
            "internal var names: List<String> = listOf(\"a\")",
            "val maybe: Todo? = if (count > 0) Todo(2) else null",
            "fun total(): Int = items.size + count",
            "fun pick(): Int =",
            "fun todo(id: Int): Todo = Todo(id)",
            "val made: List<Boolean> = listOf(true)",
        ] {
            let help = format!(
                "   = help: write its type where 'app/model' declares it: '{}'\n",
                line
            );
            assert!(stderr.contains(&help), "missing {:?} in\n{}", help, stderr);
        }
        // `count` has its literal's type: it is not reported.
        assert!(!stderr.contains("'count'"), "{}", stderr);
    }

    fs::remove_dir_all(&temp).ok();
}

/// ownership: "A list of objects is still moved, and named as written". The stages after the
/// type checker see a class value as the share of its contents; their diagnostics name the
/// class, and the help for a member that returns a borrow of a property does not speak of a
/// receiver mode the member never wrote.
#[test]
fn test_cli_binary_borrow_errors_name_classes_as_written() {
    let temp = create_temp_dir("classes_as_written");
    let declarations = r#"import /prism/collections/list_of
import /prism/core

class Todo(val id: Int, val title: String)

// A struct holding a class: a list is shared since the flag day of `kotlin-collections`, so the
// moved value is a struct's.
struct Bag(val todo: Todo?)

fun eat(todos: Bag): Int = 1
"#;
    let moved = r#"
fun main() {
    val todos: Bag = Bag(Todo(1, "a"))
    println(eat(todos))
    println(eat(todos))
}
"#;
    let borrowed = r#"
class Keeper(val first: Todo) {
    var onDone: ((Todo) -> Unit)? = null

    inline fun keep(callback: (Todo) -> Unit) {
        onDone = callback
    }

    fun name(): &String = &first.title
}

fun pick(todo: Todo): &String = &todo.title

fun main() {
}
"#;
    let check = |name: &str, body: &str| {
        let file = temp.join(name);
        fs::write(&file, format!("{}{}", declarations, body)).unwrap();
        let output = prism()
            .arg("check")
            .arg(&file)
            .output()
            .expect("failed to execute prism CLI");
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        assert!(!stderr.contains("Rc<"), "{}", stderr);
        assert!(!stderr.contains("consuming"), "{}", stderr);
        stderr
    };
    let stderr = check("moved.prism", moved);
    let note = "   = note: 'todos' has type 'Bag', which is not 'Copy'\n";
    assert!(stderr.contains(note), "{}", stderr);
    let stderr = check("borrowed.prism", borrowed);
    for expected in [
        "   = help: take 'todo' as a reference parameter ('&Todo') so that the result can borrow the caller's value\n",
        "   = help: add 'noinline' to 'callback' so it can be kept or passed as a value: 'noinline callback: ...'\n",
        "   = help: return the value itself instead of a borrow of it: a clone of it, or the object that holds it\n",
    ] {
        assert!(stderr.contains(expected), "missing {:?} in\n{}", expected, stderr);
    }

    fs::remove_dir_all(&temp).ok();
}

/// code-generation: "The symbols of a class". A constructor is named like its class, a
/// member like an extension on it, and each has a slot that a call goes through.
#[test]
fn test_cli_binary_the_symbols_of_a_class() {
    let temp = create_temp_dir("class_symbols");
    let main = temp.join("main.prism");
    fs::write(
        &main,
        r#"import /prism/core

class Counter(val step: Int = 1) {
    var count: Int = 0
    val twice: Int get() = count * 2

    fun inc(by: Int = step) {
        count += by
    }

    class Mark(val at: Int)
}

fun main() {
    val counter = Counter()
    counter.inc()
    println(counter.twice + Counter.Mark(2).at)
}
"#,
    )
    .unwrap();
    let output = prism()
        .arg("dump-clif")
        .arg(&main)
        .output()
        .expect("failed to execute prism CLI");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for symbol in [
        "main::Counter",
        "main::Counter#default(step)",
        "main::main.Counter.twice",
        "main::main.Counter.inc",
        "main::main.Counter.inc#default(by)",
        "main::Counter.Mark",
    ] {
        let function = format!("function {}\n", symbol);
        assert!(
            stdout.contains(&function),
            "no {:?} in\n{}",
            function,
            stdout
        );
        let slot = format!("symbol %\"{}#slot\"", symbol);
        assert!(stdout.contains(&slot), "no {:?} in\n{}", slot, stdout);
    }

    fs::remove_dir_all(&temp).ok();
}

/// code-generation: "The symbols of overloaded members and constructors". Overloads of a
/// member and the constructors of a class with several carry their parameter types; a member
/// whose name is declared once keeps its symbol (D2 of `class-constructors-and-overloads`).
#[test]
fn test_cli_binary_the_symbols_of_overloaded_members_and_constructors() {
    let temp = create_temp_dir("overloaded_member_symbols");
    let main = temp.join("main.prism");
    fs::write(
        &main,
        r#"import /prism/core

class Pen(val w: Int) {
    constructor(s: String) : this(s.length)

    fun draw(n: Int): Int = n

    fun draw(s: String): Int = 0

    fun lift(): Int = 1
}

fun main() {
    val pen = Pen("ab")
    println(pen.draw(pen.w) + pen.draw("x") + pen.lift() + Pen(1).w)
}
"#,
    )
    .unwrap();
    let output = prism()
        .arg("dump-clif")
        .arg(&main)
        .output()
        .expect("failed to execute prism CLI");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for symbol in [
        "main::Pen(Int)",
        "main::Pen(String)",
        "main::Pen#init(Int)",
        "main::Pen#init(String)",
        "main::main.Pen.draw(Int)",
        "main::main.Pen.draw(String)",
        "main::main.Pen.lift",
    ] {
        let function = format!("function {}\n", symbol);
        assert!(
            stdout.contains(&function),
            "no {:?} in\n{}",
            function,
            stdout
        );
        let slot = format!("symbol %\"{}#slot\"", symbol);
        assert!(stdout.contains(&slot), "no {:?} in\n{}", slot, stdout);
    }
    fs::remove_dir_all(&temp).ok();
}

/// collections: "A read-only list has no add", for its elements (D11 of `kotlin-collections`):
/// an element written through a `List`, read through the interface's `get` and unboxed, is
/// `E4003` with help naming `MutableList`, not the string's.
#[test]
fn an_element_of_a_read_only_list_written_names_mutable_list() {
    let case = Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "tests/fixtures/collections/a-read-only-list-has-no-add--an-element-written/main.prism",
    );
    let output = prism().arg("check").arg(&case).output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    let help = "help: a 'List<Int>' is read-only: declare it a 'MutableList', built with \
                'mutableListOf()', to write its elements";
    assert_eq!(stderr.matches(help).count(), 2, "{}", stderr);
    assert!(!stderr.contains("characters of a string"), "{}", stderr);
}

/// standard-library: "No state member is compiled for a program" (`state-objects`,
/// `property-delegation`). The example apps instantiate only the state library's generic
/// factories and delegate extensions once per type argument, and no member of a state or a state
/// list: those are compiled once, in the precompiled library.
#[test]
fn no_state_member_is_compiled_for_a_program() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for app in [
        "examples/apps/counter/main.prism",
        "examples/apps/todo/main.prism",
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_prism"))
            .current_dir(&root)
            .env("PRISM_CACHE", "off")
            .args(["check", "--explain-cache", app])
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.status.success(), "{}", text);
        let state_lines: Vec<&str> = text
            .lines()
            .filter(|line| {
                line.trim_start()
                    .starts_with("instantiate prism/compose/runtime/")
            })
            .collect();
        assert!(!state_lines.is_empty(), "{}", text);
        for line in state_lines {
            let instance = line.trim_start().trim_start_matches("instantiate ");
            assert!(
                instance.starts_with("prism/compose/runtime/state::mutableStateOf")
                    || instance.starts_with("prism/compose/runtime/state::State.getValue<")
                    || instance.starts_with("prism/compose/runtime/state::MutableState.setValue<")
                    || instance.starts_with(
                        "prism/compose/runtime/snapshot_state_list::mutableStateListOf"
                    ),
                "{}: {}",
                app,
                line
            );
        }
    }
}
