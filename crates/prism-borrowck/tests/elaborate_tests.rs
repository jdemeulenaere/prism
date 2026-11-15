//! Drop elaboration on small files lowered from source, checked through the dump of the
//! elaborated MIR, the validator and `verify_elaborated`.

use prism_borrowck::{check_file, verify_elaborated};
use prism_mir::{LocalId, MirFile, MirPhase, Place, Statement, StatementKind, TerminatorKind};

/// The MIR of `source`, a file `main` that must typecheck.
fn lower(source: &str) -> MirFile {
    let file = prism_parser::parse_source(source).expect("the source parses");
    let mut checker = prism_typechecker::TypeChecker::new(None, "main").with_library_imports();
    let tree = checker.check_module(&file);
    assert!(
        checker.errors.is_empty(),
        "type errors: {:?}",
        checker.errors
    );
    prism_mir::lower_file(&tree)
}

/// The elaborated MIR of `source`, after checking it is well formed and its drops verify.
fn elaborate(source: &str) -> MirFile {
    let file = match check_file(&lower(source)) {
        Ok(file) => file,
        Err(errors) => panic!("borrow errors: {:?}", errors),
    };
    assert_eq!(file.phase, MirPhase::Elaborated);
    let violations = file.validate();
    assert!(
        violations.is_empty(),
        "{}\n{}",
        violations.join("\n"),
        file.dump()
    );
    let violations = verify_elaborated(&file);
    assert!(
        violations.is_empty(),
        "{}\n{}",
        violations.join("\n"),
        file.dump()
    );
    file
}

/// The dump of function `name` in the dump of `file`: its header line up to the next body.
fn body_dump(file: &MirFile, name: &str) -> String {
    let dump = file.dump();
    let header = format!("fun main::{}(", name);
    let start = dump
        .find(&header)
        .unwrap_or_else(|| panic!("no {} in\n{}", name, dump));
    let rest = &dump[start..];
    let end = rest[1..]
        .find("\nfun ")
        .map(|end| end + 2)
        .unwrap_or(rest.len());
    rest[..end].to_string()
}

const TAKE: &str = "fun take(s: String) {}\n";

/// mir: "A moved value is not dropped".
#[test]
fn a_moved_value_is_not_dropped() {
    // Its dump is the one without error paths (D19 of `error-returns`).
    if prism_mir::error_returns_enabled() {
        return;
    }
    let file = elaborate(&format!("{}fun f(s: String) {{ take(s) }}\n", TAKE));
    let f = body_dump(&file, "f");
    assert!(f.contains("call main::take(move _2)"), "{}", f);
    assert!(f.contains("_2 = move _1"), "{}", f);
    assert!(!f.contains("drop"), "{}", f);
    assert!(!f.contains("drop flag"), "{}", f);
    assert!(file.dump().starts_with("module main\nphase elaborated\n"));
}

/// mir: "A conditionally moved value is dropped under a flag".
#[test]
fn a_conditionally_moved_value_is_dropped_under_a_flag() {
    // Its dump is the one without error paths (D19 of `error-returns`).
    if prism_mir::error_returns_enabled() {
        return;
    }
    let file = elaborate(&format!(
        "{}fun f(c: Bool, s: String) {{ if (c) take(s) }}\n",
        TAKE
    ));
    let f = body_dump(&file, "f");
    assert!(f.contains("local _5: Boolean (drop flag)"), "{}", f);
    assert!(f.contains("bb0:\n    _5 = const true"), "{}", f);
    assert!(
        f.contains("_5 = const false @2:41\n    _3 = move _2"),
        "{}",
        f
    );
    assert!(
        f.contains("switch copy _5 [0 -> bb5, otherwise -> bb6]"),
        "{}",
        f
    );
    assert!(f.contains("bb6:\n    drop _2 -> bb5"), "{}", f);
    assert_eq!(f.matches("drop _2").count(), 1, "{}", f);
}

/// mir: "Assigning over a possibly moved variable".
#[test]
fn assigning_over_a_possibly_moved_variable() {
    // Its dump is the one without error paths (D19 of `error-returns`).
    if prism_mir::error_returns_enabled() {
        return;
    }
    let file = elaborate(&format!(
        "{}fun f(c: Bool) {{ var s = \"a\"; if (c) take(s); s = \"b\" }}\n",
        TAKE
    ));
    let f = body_dump(&file, "f");
    // The drop of the old value runs under the flag, the drop at the end of the block without.
    assert!(
        f.contains("switch copy _5 [0 -> bb5, otherwise -> bb7] @2:47"),
        "{}",
        f
    );
    assert!(f.contains("bb7:\n    drop _2 -> bb5 @2:47"), "{}", f);
    assert!(
        f.contains("_2 = const \"b\" @2:47\n    _5 = const true @2:47"),
        "{}",
        f
    );
    // At the closing brace of the body.
    assert!(f.contains("    drop _2 -> bb6 @2:55\n  bb6:"), "{}", f);
    assert_eq!(f.matches("switch copy _5").count(), 1, "{}", f);
}

/// mir: "Reinitialization after a move drops nothing".
#[test]
fn reinitialization_after_a_move_drops_nothing() {
    let file = elaborate(&format!(
        "{}fun f() {{ var s = \"a\"; take(s); s = \"b\" }}\n",
        TAKE
    ));
    let f = body_dump(&file, "f");
    assert!(!f.contains("drop flag"), "{}", f);
    assert_eq!(f.matches("drop _1").count(), 1, "{}", f);
    // The only drop is at the end of the block, after `"b"` is written.
    let write = f.find("_1 = const \"b\"").unwrap();
    assert!(f.find("drop _1").unwrap() > write, "{}", f);
}

/// mir: "Deterministic scope exit cleanup".
#[test]
fn deterministic_scope_exit_cleanup() {
    let file =
        elaborate("fun g() {}\nfun f(c: Bool) { val a = \"a\"; if (c) { val b = \"b\" }; g() }\n");
    let f = body_dump(&file, "f");
    assert!(!f.contains("drop flag"), "{}", f);
    let drop_b = f.find("drop _3").expect("b is dropped");
    let call_g = f.find("call main::g()").unwrap();
    let drop_a = f.find("drop _2").expect("a is dropped");
    assert!(drop_b < call_g && call_g < drop_a, "{}", f);
}

/// mir: "Drop of a declaration that a continue skipped".
#[test]
fn drop_of_a_declaration_that_a_continue_skipped() {
    let file = elaborate(
        "fun f(c: Bool, d: Bool) { do { val s = \"a\"; if (c) continue; val t = \"b\" } while (d) }\n",
    );
    let f = body_dump(&file, "f");
    assert!(f.contains("local _5: Boolean (drop flag)"), "{}", f);
    // `s` is dropped without a flag on both edges of the condition, `t` under its flag on both.
    assert_eq!(f.matches("drop _3").count(), 2, "{}", f);
    assert_eq!(f.matches("switch copy _5").count(), 2, "{}", f);
    assert_eq!(f.matches("drop _4").count(), 2, "{}", f);
    // The `continue` path marks `t` live and clears its flag without setting it.
    assert!(
        f.contains("storage_live _4 @1:52\n    _5 = const false @1:52\n    goto"),
        "{}",
        f
    );
}

#[test]
fn a_call_destination_sets_its_flag_where_the_call_returns() {
    let file = elaborate(&format!(
        "{}fun make(): String = \"a\"\nfun f(c: Bool) {{ var s = make(); if (c) take(s) }}\n",
        TAKE
    ));
    let f = body_dump(&file, "f");
    assert!(f.contains("_2 = call main::make() -> bb1"), "{}", f);
    assert!(f.contains("bb1:\n    _5 = const true"), "{}", f);
}

#[test]
fn verify_reports_a_drop_of_a_moved_local() {
    // The MIR as lowered still drops the moved `s`: marked elaborated, it fails verification.
    let mut file = lower(&format!("{}fun f(s: String) {{ take(s) }}\n", TAKE));
    file.phase = MirPhase::Elaborated;
    let violations = verify_elaborated(&file).join("\n");
    assert!(
        violations.contains("main::f: bb1 drops _1, which may hold no value there"),
        "{}",
        violations
    );
}

#[test]
fn verify_reports_a_flag_that_is_not_cleared_by_a_move() {
    let mut file = elaborate(&format!(
        "{}fun f(c: Bool, s: String) {{ if (c) take(s) }}\n",
        TAKE
    ));
    let body = file
        .bodies
        .ids()
        .find(|id| file.body_name(*id) == "main::f")
        .unwrap();
    let body = &mut file.bodies[body];
    for (_, block) in body.blocks.iter_mut() {
        block.statements.retain(|statement| {
            !matches!(
                &statement.kind,
                StatementKind::Assign(place, rvalue)
                    if place.local.0 == 5
                        && **rvalue
                            == prism_mir::Rvalue::Use(prism_mir::Operand::Constant(
                                prism_mir::Constant::Bool(false)
                            ))
            )
        });
    }
    let violations = verify_elaborated(&file).join("\n");
    assert!(
        violations.contains("the drop flag 5 does not mirror whether _2 holds a value"),
        "{}",
        violations
    );
}

/// The body of function `name` in `file`.
fn body_mut<'a>(file: &'a mut MirFile, name: &str) -> &'a mut prism_mir::Body {
    let id = file
        .bodies
        .ids()
        .find(|id| file.body_name(*id) == format!("main::{}", name))
        .unwrap();
    &mut file.bodies[id]
}

/// The violations of `file` after replacing the first drop of `f` by a jump to its target.
fn violations_without_first_drop(mut file: MirFile) -> String {
    let body = body_mut(&mut file, "f");
    let block = body
        .blocks
        .iter_mut()
        .find(|(_, block)| matches!(block.terminator.kind, TerminatorKind::Drop { .. }))
        .map(|(_, block)| block)
        .unwrap();
    let TerminatorKind::Drop { target, .. } = block.terminator.kind else {
        unreachable!()
    };
    block.terminator.kind = TerminatorKind::Goto(target);
    verify_elaborated(&file).join("\n")
}

#[test]
fn verify_reports_a_use_after_a_drop() {
    // `s = s` read `s` after dropping its old value before the lowering moved it first.
    let mut file = elaborate("fun f() { var s = \"a\"; s = \"b\" }\n");
    let body = body_mut(&mut file, "f");
    let (_, after_drop) = body.blocks.iter_mut().nth(1).unwrap();
    let span = after_drop.statements[0].span;
    after_drop.statements.insert(
        0,
        Statement {
            kind: StatementKind::Read(Place::local(LocalId(1))),
            span,
        },
    );
    let violations = verify_elaborated(&file).join("\n");
    assert!(
        violations.contains("main::f: bb1 uses _1, which may hold no value there"),
        "{}",
        violations
    );
}

#[test]
fn verify_reports_leaked_values() {
    let returned = violations_without_first_drop(elaborate("fun f(s: String) {}\n"));
    assert!(
        returned.contains("main::f: bb1 returns while the argument _1 may still hold a value"),
        "{}",
        returned
    );
    let ended = violations_without_first_drop(elaborate("fun f() { val s = \"a\" }\n"));
    assert!(
        ended.contains("main::f: bb1 ends the storage of _1, which may still hold a value there"),
        "{}",
        ended
    );
    let overwritten =
        violations_without_first_drop(elaborate("fun f() { var s = \"a\"; s = \"b\" }\n"));
    assert!(
        overwritten.contains("main::f: bb1 assigns _1, which may still hold a value there"),
        "{}",
        overwritten
    );
}

#[test]
fn verify_accepts_a_null_nullable_that_is_not_dropped() {
    // The temporary holding `n` is moved out on the non-null path and owns nothing on the other.
    elaborate("fun f(n: String?): String = n ?: \"anon\"\n");
}

#[test]
fn a_conditional_take_apart_drops_its_subject_under_a_flag() {
    let file = elaborate(
        "enum Msg { Text(String), Empty }\nfun f(c: Bool, m: Msg) { if (c) { when (m) { Msg.Text(val s) -> {}; Msg.Empty -> {} } } }\n",
    );
    let dump = body_dump(&file, "f");
    assert!(dump.contains("(drop flag)"), "{}", dump);
    assert!(dump.contains("destructure move _2 as Text"), "{}", dump);
    // The flag is cleared where `m` is taken apart, and guards its drop at the return.
    let clear = dump.find("= const false").expect("the flag is cleared");
    let destructure = dump.find("destructure move _2").unwrap();
    assert!(clear < destructure, "{}", dump);
    assert!(dump.contains("drop _2"), "{}", dump);
}

// Error paths (D7 and D8 of `error-returns`), with the error word on.

/// The block an error of the call in block `block` of `name` continues at, and the drops its
/// chain makes down to the block that returns, as `(local, flagged)`.
fn chain(file: &MirFile, name: &str, start: prism_mir::BlockId) -> Vec<(u32, bool)> {
    let (_, body) = file
        .bodies
        .iter()
        .find(|(_, body)| {
            matches!(&body.owner, prism_mir::BodyOwner::Function(path) if path.name == name)
        })
        .expect("the body");
    let mut drops = Vec::new();
    let mut block = start;
    loop {
        match &body.blocks[block].terminator.kind {
            TerminatorKind::Drop { place, target } => {
                drops.push((place.local.0, false));
                block = *target;
            }
            TerminatorKind::SwitchInt {
                targets, otherwise, ..
            } => {
                let TerminatorKind::Drop { place, .. } = &body.blocks[*otherwise].terminator.kind
                else {
                    panic!("a switch on an error path that guards no drop");
                };
                drops.push((place.local.0, true));
                block = targets[0].1;
            }
            TerminatorKind::ReturnError => return drops,
            other => panic!("{:?} on an error path", other),
        }
    }
}

/// The error blocks of the calls of `callee` in `name`, in block order.
fn call_errors(file: &MirFile, name: &str, callee: &str) -> Vec<prism_mir::BlockId> {
    let (_, body) = file
        .bodies
        .iter()
        .find(|(_, body)| {
            matches!(&body.owner, prism_mir::BodyOwner::Function(path) if path.name == name)
        })
        .expect("the body");
    body.blocks
        .iter()
        .filter_map(|(_, data)| match &data.terminator.kind {
            TerminatorKind::Call {
                callee: prism_mir::Callee::Function(path),
                error,
                ..
            } if path.name == callee => Some(error.expect("an error block")),
            _ => None,
        })
        .collect()
}

/// The local named `name` of the body of `function`.
fn local_named(file: &MirFile, function: &str, name: &str) -> u32 {
    let (_, body) = file
        .bodies
        .iter()
        .find(|(_, body)| {
            matches!(&body.owner, prism_mir::BodyOwner::Function(path) if path.name == function)
        })
        .expect("the body");
    body.locals
        .iter()
        .find(|(_, local)| local.name.as_deref() == Some(name))
        .map(|(id, _)| id.0)
        .expect("the local")
}

#[test]
fn a_value_moved_before_a_later_call() {
    if !prism_mir::error_returns_enabled() {
        return;
    }
    let file = elaborate(&format!(
        "{}fun g() {{}}\nfun f() {{ val a = \"a\"; val b = \"b\"; take(a); g() }}\n",
        TAKE
    ));
    let b = local_named(&file, "f", "b");
    for error in call_errors(&file, "f", "take")
        .into_iter()
        .chain(call_errors(&file, "f", "g"))
    {
        assert_eq!(chain(&file, "f", error), [(b, false)], "{}", file.dump());
    }
}

#[test]
fn a_conditionally_moved_value() {
    if !prism_mir::error_returns_enabled() {
        return;
    }
    let file = elaborate(&format!(
        "{}fun g() {{}}\nfun f(c: Bool) {{ val s = \"s\"; if (c) take(s); g() }}\n",
        TAKE
    ));
    let s = local_named(&file, "f", "s");
    let take = call_errors(&file, "f", "take");
    assert_eq!(chain(&file, "f", take[0]), [], "{}", file.dump());
    let g = call_errors(&file, "f", "g");
    assert_eq!(chain(&file, "f", g[0]), [(s, true)], "{}", file.dump());
}

#[test]
fn calls_share_their_error_blocks() {
    if !prism_mir::error_returns_enabled() {
        return;
    }
    let file = elaborate("fun g() {}\nfun f() { val a = \"a\"; g(); val b = \"b\"; g(); g() }\n");
    let (a, b) = (local_named(&file, "f", "a"), local_named(&file, "f", "b"));
    let errors = call_errors(&file, "f", "g");
    assert_eq!(chain(&file, "f", errors[0]), [(a, false)]);
    assert_eq!(errors[1], errors[2], "{}", file.dump());
    assert_eq!(chain(&file, "f", errors[1]), [(b, false), (a, false)]);
}

#[test]
fn a_hole_gets_a_flag_not_a_second_chain() {
    if !prism_mir::error_returns_enabled() {
        return;
    }
    let file = elaborate(&format!(
        "{}fun g() {{}}\nfun f() {{ val a = \"a\"; val b = \"b\"; g(); take(a); g() }}\n",
        TAKE
    ));
    let (a, b) = (local_named(&file, "f", "a"), local_named(&file, "f", "b"));
    let errors: Vec<_> = call_errors(&file, "f", "g")
        .into_iter()
        .chain(call_errors(&file, "f", "take"))
        .collect();
    assert!(
        errors.iter().all(|error| *error == errors[0]),
        "{}",
        file.dump()
    );
    assert_eq!(chain(&file, "f", errors[0]), [(b, false), (a, true)]);
}

#[test]
fn nothing_raises_after_the_return_place_is_assigned() {
    if !prism_mir::error_returns_enabled() {
        return;
    }
    let file = elaborate(
        "struct Noisy { val name: String }\noperator mut fun Noisy.drop() { println(name) }\n\
         fun make(): Noisy { val n = Noisy(\"n\"); return Noisy(\"r\") }\n",
    );
    let dump = body_dump(&file, "make");
    assert!(!dump.contains("drop _0"), "{}", dump);
}

#[test]
fn a_var_moved_and_reassigned_in_a_loop_around_a_raising_call() {
    if !prism_mir::error_returns_enabled() {
        return;
    }
    elaborate(&format!(
        "{}fun g() {{}}\nfun f(n: Int) {{ var s = \"a\"; var i = 0; while (i < n) {{ take(s); g(); s = \"b\"; g(); i += 1 }} }}\n",
        TAKE
    ));
}

#[test]
fn a_chain_that_loses_a_value_is_reported() {
    if !prism_mir::error_returns_enabled() {
        return;
    }
    let mut file = elaborate(&format!(
        "{}fun g() {{}}\nfun f() {{ val a = \"a\"; g() }}\n",
        TAKE
    ));
    let id = file
        .bodies
        .iter()
        .find(|(_, body)| {
            matches!(&body.owner, prism_mir::BodyOwner::Function(path) if path.name == "f")
        })
        .map(|(id, _)| id)
        .unwrap();
    let error = call_errors(&file, "f", "g")[0];
    let body = &mut file.bodies[id];
    let TerminatorKind::Drop { target, .. } = body.blocks[error].terminator.kind else {
        panic!("the error block drops a");
    };
    body.blocks[error].terminator.kind = TerminatorKind::Goto(target);
    let violations = verify_elaborated(&file);
    assert!(
        violations
            .iter()
            .any(|violation| violation.contains("returns an error while")),
        "{:?}",
        violations
    );
}
