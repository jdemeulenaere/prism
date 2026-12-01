//! The checker of counted MIR proved by planted faults (task 1.5 of `count-optimizer`): real
//! source through the real front end, one count deleted, moved or lent by hand, and the checker
//! must report each, naming the body and the statement.

use crate::test_support::lower_source;
use prism_mir::counts::{count_file, verify_counted, Decisions, Mode};
use prism_mir::{
    BlockId, BodyId, BodyOwner, MirFile, Operand, Rvalue, StatementKind, Terminator, TerminatorKind,
};

const HOLDER: &str = "class Child(val id: Int)\n\
class Holder(var child: Child)\n\
fun f(h: Holder): Int = h.child.id\n\
fun g() {}\n\
fun crossing(s: String) { val t = s + \"!\"; g(); println(t) }\n";

fn counted(source: &str) -> MirFile {
    count_file(&lower_source(source), &Mode::naive(), &Decisions::default())
}

fn body_id(file: &MirFile, name: &str) -> BodyId {
    file.bodies
        .iter()
        .find(|(_, body)| matches!(&body.owner, BodyOwner::Function(path) if path.name == name))
        .map(|(id, _)| id)
        .expect("the body")
}

/// The checker's report on body `name` of `file`, with the records the frame would hold.
fn check(file: &MirFile, name: &str) -> String {
    let id = body_id(file, name);
    let recorded = crate::record_candidates(&file.bodies[id], &file.types);
    verify_counted(file, id, Some(&recorded), &crate::external_raises).join("\n")
}

/// Where `f` shares `h.child` into a temporary: its block, its statement and the temporary.
fn the_share(file: &MirFile) -> (BodyId, BlockId, usize, prism_mir::LocalId) {
    let id = body_id(file, "f");
    for (block, data) in file.bodies[id].blocks.iter() {
        for (index, statement) in data.statements.iter().enumerate() {
            if let StatementKind::Assign(place, rvalue) = &statement.kind {
                if matches!(**rvalue, Rvalue::Share(_)) {
                    return (id, block, index, place.local);
                }
            }
        }
    }
    panic!("no share in f:\n{}", file.dump());
}

#[test]
fn the_unchanged_bodies_are_balanced() {
    let file = counted(HOLDER);
    for name in ["f", "crossing", "main"] {
        if file
            .bodies
            .iter()
            .any(|(_, body)| matches!(&body.owner, BodyOwner::Function(path) if path.name == name))
        {
            assert_eq!(check(&file, name), "", "{}", file.dump());
        }
    }
}

#[test]
fn a_removed_retain_is_reported_with_the_body_and_the_statement() {
    let mut file = counted(HOLDER);
    let (id, block, index, temporary) = the_share(&file);
    file.bodies[id].blocks[block].statements.remove(index);
    let report = check(&file, "f");
    assert!(report.contains("main::f: "), "{}", report);
    assert!(
        report.contains(&format!(
            "`_0 = copy (*_{}).id` at 3:25: uses _{}, which may hold no reference there",
            temporary.0, temporary.0
        )),
        "{}",
        report
    );
    assert!(
        report.contains(&format!(
            "`drop _{} -> bb1` at 3:25: releases _{}, which may hold no reference there (released twice",
            temporary.0, temporary.0
        )),
        "{}",
        report
    );
}

#[test]
fn a_retain_lent_without_removing_its_release_is_reported() {
    let mut file = counted(HOLDER);
    let (id, block, index, temporary) = the_share(&file);
    let body = &mut file.bodies[id];
    let StatementKind::Assign(_, rvalue) = &mut body.blocks[block].statements[index].kind else {
        unreachable!()
    };
    let Rvalue::Share(place) = &**rvalue else {
        unreachable!()
    };
    **rvalue = Rvalue::Use(Operand::Copy(place.clone(), prism_ast::Span::default()));
    body.lent_locals = vec![false; body.locals.len()];
    body.lent_locals[temporary.0 as usize] = true;
    let report = check(&file, "f");
    assert!(
        report.contains(&format!("main::f: bb0 releases the lent _{}", temporary.0)),
        "{}",
        report
    );
    assert!(
        file.validate()
            .join("\n")
            .contains(&format!("releases the lent _{}", temporary.0)),
        "{}",
        file.validate().join("\n")
    );
}

#[test]
fn a_removed_release_is_reported_with_the_body_and_the_statement() {
    let mut file = counted(HOLDER);
    let (id, block, _, temporary) = the_share(&file);
    let terminator = &mut file.bodies[id].blocks[block].terminator;
    let TerminatorKind::Drop { target, .. } = terminator.kind else {
        panic!(
            "f's share is not released at the end of its block:\n{}",
            file.dump()
        );
    };
    terminator.kind = TerminatorKind::Goto(target);
    let report = check(&file, "f");
    assert!(
        report.contains(&format!(
            "main::f: bb1[0] `storage_dead _{}` at 3:25: ends the storage of _{}, which may still hold a reference (leaked)",
            temporary.0, temporary.0
        )),
        "{}",
        report
    );
}

#[test]
fn a_release_swapped_with_the_use_before_it_is_reported() {
    let mut file = counted(HOLDER);
    let (id, block, _, temporary) = the_share(&file);
    let body = &mut file.bodies[id];
    // The read of `id` through the temporary moves after its release.
    let TerminatorKind::Drop { target, .. } = body.blocks[block].terminator.kind else {
        unreachable!()
    };
    let read = body.blocks[block]
        .statements
        .iter()
        .position(|statement| {
            matches!(&statement.kind, StatementKind::Assign(place, _) if place.local.0 == 0)
        })
        .expect("the read of id");
    let statement = body.blocks[block].statements.remove(read);
    body.blocks[target].statements.insert(0, statement);
    let report = check(&file, "f");
    assert!(
        report.contains(&format!(
            "main::f: bb1[0] `_0 = copy (*_{}).id` at 3:25: uses _{}, which may hold no reference there (used after its release",
            temporary.0, temporary.0
        )),
        "{}",
        report
    );
}

#[test]
fn a_value_held_across_a_call_without_a_record_is_reported() {
    let file = counted(HOLDER);
    let id = body_id(&file, "crossing");
    let mut recorded = crate::record_candidates(&file.bodies[id], &file.types);
    let t = file.bodies[id]
        .locals
        .iter()
        .find(|(_, local)| local.name.as_deref() == Some("t"))
        .map(|(local, _)| local)
        .expect("t");
    assert!(recorded[t.0 as usize], "t crosses the call of g");
    recorded[t.0 as usize] = false;
    let report = verify_counted(&file, id, Some(&recorded), &crate::external_raises).join("\n");
    assert!(
        report.contains("main::crossing: ")
            && report.contains("call main::g()")
            && report.contains(&format!(
                "may raise while _{} (t) holds a reference it has no record of",
                t.0
            )),
        "{}",
        report
    );
}

/// The terminator is what the checker names for a release: kept apart so that a change of the
/// dump's form shows here first.
#[test]
fn a_release_is_printed_as_the_dump_prints_it() {
    let file = counted(HOLDER);
    let (id, block, _, temporary) = the_share(&file);
    let Terminator { kind, .. } = &file.bodies[id].blocks[block].terminator;
    assert_eq!(
        file.render_terminator(&file.bodies[id], kind),
        format!("drop _{} -> bb1", temporary.0)
    );
}

const BORROWED: &str = "class Holder(var name: String)\n\
fun show(s: &String, n: Int): Int = s.length * 10 + n\n\
fun change(h: Holder): Int { h.name = \"x\" + \"y\"; return 1 }\n\
fun read(h: Holder): Int = h.name.length\n\
fun main() { val h = Holder(\"ab\" + \"c\"); println(show(h.name, change(h)) + read(h)) }\n";

/// The fusion rule fuses `h.name.length` and keeps the count of `h.name` lent to `show`
/// across the call of `change`; a debug build whose fusion ignores calls fuses that one too,
/// and the checker's second implementation reports it (task 3.4 of `count-optimizer`).
#[test]
fn a_fusion_across_a_call_is_reported_by_the_checker() {
    let composed = lower_source(BORROWED);
    let decisions = Decisions::default();
    let sound = count_file(&composed, &Mode::all(), &decisions);
    let read = body_id(&sound, "read");
    assert!(
        sound.bodies[read].lent_locals.contains(&true),
        "{}",
        sound.dump()
    );
    // `main` lends `h` to `change` and `read` from its own local (R1), and no string: the
    // read of the `var` property `name` keeps its count across the call of `change`.
    let main = &sound.bodies[body_id(&sound, "main")];
    assert!(
        !main
            .locals
            .iter()
            .any(|(local, declaration)| main.is_lent(local)
                && declaration.ty == prism_typed_tree::Type::String),
        "{}",
        sound.dump()
    );
    for name in ["read", "main"] {
        assert_eq!(check(&sound, name), "", "{}", sound.dump());
    }
    if !cfg!(debug_assertions) {
        return;
    }
    let faulty_mode = Mode::parse(None, None, Some("fusion-ignores-calls")).unwrap();
    let faulty = count_file(&composed, &faulty_mode, &decisions);
    let report = check(&faulty, "main");
    assert!(
        report.contains("main::main: ")
            && report.contains("runs code (")
            && report.contains("call main::change("),
        "{}",
        report
    );
}

/// Task 4.1 of `count-optimizer` (D3): what a constructor, an initializer and a member own of
/// their parameters is written on each body and on each call of it, from the declaration's
/// kind, and the pass lends the rest.
#[test]
fn owned_parameters_follow_the_declaration_kind() {
    use prism_mir::OwnedParameters;
    let file = lower_source(
        "class Child(val id: Int)\n\
         open class Base(val child: Child)\n\
         class Derived(child: Child, val other: Child) : Base(child) {\n    fun take(c: Child): Int = c.id\n}\n\
         fun make(c: Child): Derived = Derived(c, c)\n",
    );
    let owned = |name: &str| file.bodies[body_id(&file, name)].owned_arguments;
    assert_eq!(owned("Base"), OwnedParameters::All);
    assert_eq!(owned("Base#init"), OwnedParameters::AllButLast);
    assert_eq!(owned("Derived"), OwnedParameters::All);
    assert_eq!(owned("take"), OwnedParameters::None);
    assert_eq!(owned("make"), OwnedParameters::None);
    // The calls of `name`: what each says its callee owns.
    let calls = |name: &str| -> Vec<OwnedParameters> {
        file.bodies
            .iter()
            .flat_map(|(_, body)| body.blocks.iter())
            .filter_map(|(_, block)| match &block.terminator.kind {
                TerminatorKind::Call {
                    callee: prism_mir::Callee::Function(path),
                    owned_parameters,
                    ..
                } if path.name == name => Some(*owned_parameters),
                _ => None,
            })
            .collect()
    };
    assert_eq!(calls("Derived"), [OwnedParameters::All]);
    assert!(!calls("Base#init").is_empty());
    assert!(calls("Base#init")
        .iter()
        .all(|owned| *owned == OwnedParameters::AllButLast));
    // The pass lends every counted argument a body does not own: the object an initializer
    // is given, a member's receiver and parameter, a function's parameter.
    let counted = count_file(&file, &Mode::naive(), &Decisions::default());
    let lent = |name: &str| -> Vec<bool> {
        let body = &counted.bodies[body_id(&counted, name)];
        (1..=body.argument_count)
            .map(|index| body.is_lent(prism_mir::LocalId(index as u32)))
            .collect()
    };
    assert_eq!(lent("Base#init"), [false, true]);
    assert_eq!(lent("take"), [true, true]);
    assert_eq!(lent("make"), [true]);
    assert!(lent("Derived").iter().all(|lent| !lent));
    for (id, _) in counted.bodies.iter() {
        let recorded = crate::record_candidates(&counted.bodies[id], &counted.types);
        let report = verify_counted(&counted, id, Some(&recorded), &crate::external_raises);
        assert!(report.is_empty(), "{}", report.join("\n"));
    }
}

/// Task 5.1 of `count-optimizer` (D5, R1): which reads are lent without a count, by root and
/// by projection, accepted and rejected. Each function's name says what its body tests; the
/// number is how many of its locals, arguments aside, the pass makes lent.
#[test]
fn stable_places_are_lent_and_others_retained() {
    let file = lower_source(
        "class Child(val id: Int)\n\
         class Holder(var child: Child, val fixed: Child)\n\
         class Outer(val holder: Holder, var other: Holder)\n\
         struct Pair { val first: Child, var second: Child }\n\
         fun use(c: Child): Int = c.id\n\
         fun aValOfAParameter(h: Holder): Int = use(h.fixed)\n\
         fun aVarOfAParameter(h: Holder): Int = use(h.child)\n\
         fun aValPathOfTwoObjects(o: Outer): Int = use(o.holder.fixed)\n\
         fun aValBehindAVar(o: Outer): Int = use(o.other.fixed)\n\
         fun theParameterItself(c: Child): Int = use(c)\n\
         fun aLocal(): Int { val c = Child(1); return use(c) }\n\
         fun aValOfALocal(): Int { val h = Holder(Child(1), Child(2)); return use(h.fixed) }\n\
         fun aVarOfALocal(): Int { val h = Holder(Child(1), Child(2)); return use(h.child) }\n\
         fun aValFieldOfAStruct(p: &Pair): Int { val q = Pair(Child(1), Child(2)); return use(q.first) }\n\
         fun aVarFieldOfAStruct(): Int { val q = Pair(Child(1), Child(2)); return use(q.second) }\n\
         fun aBindingOfAVal(h: Holder): Int { val c = h.fixed; return c.id + use(c) }\n\
         fun aBindingOfAVar(h: Holder): Int { val c = h.child; return c.id + use(c) }\n\
         fun aBindingReturned(h: Holder): Child { val c = h.fixed; return c }\n\
         fun anOwnedResult(): Int = use(Child(3))\n",
    );
    let counted = count_file(&file, &Mode::all(), &Decisions::default());
    let lent = |name: &str| -> usize {
        let body = &counted.bodies[body_id(&counted, name)];
        body.locals
            .iter()
            .filter(|(local, _)| local.0 as usize > body.argument_count && body.is_lent(*local))
            .count()
    };
    for (name, expected) in [
        // Root (a), a lent parameter, and its `val` paths.
        ("theParameterItself", 1),
        ("aValOfAParameter", 1),
        ("aValPathOfTwoObjects", 1),
        // A `var` on the path is retained: read from the `var`, the value holds its count.
        ("aVarOfAParameter", 0),
        // What is read through a `val` of that retained value is lent from the temporary
        // that holds it for the call.
        ("aValBehindAVar", 1),
        // Root (c), a local of the body, unchanged from the read to the call.
        ("aLocal", 1),
        ("aValOfALocal", 1),
        ("aVarOfALocal", 0),
        ("aValFieldOfAStruct", 1),
        ("aVarFieldOfAStruct", 0),
        // R1(b): a binding of a stable place of a parameter is lent for its whole scope, and
        // so is what is read from it; one of a `var` holds its count, and lends from it.
        ("aBindingOfAVal", 2),
        ("aBindingOfAVar", 1),
        ("aBindingReturned", 1),
        // An owned result is the caller's to release: nothing to lend.
        ("anOwnedResult", 0),
    ] {
        assert_eq!(lent(name), expected, "{} in\n{}", name, counted.dump());
    }
    for (id, _) in counted.bodies.iter() {
        let recorded = crate::record_candidates(&counted.bodies[id], &counted.types);
        let report = verify_counted(&counted, id, Some(&recorded), &crate::external_raises);
        assert!(report.is_empty(), "{}", report.join("\n"));
    }
}

/// Task 7.8 of `count-optimizer`: reading R3's last-use moves in place agrees with `count_body`
/// on decisions, shadow frame records and generated CLIF, including with raise sites before and
/// after the move and with a local whose first drop is handed on while a later drop still runs.
#[test]
fn in_place_last_use_moves_agree_with_count_body() {
    use prism_mir::counts::{body_counts_in, continued_blocks};

    let source = "class Child(val id: Int)\n\
        class Box(val child: Child)\n\
        class Pair(val a: Child, val b: Child)\n\
        fun simple(): Box { val l = Child(1); return Box(l) }\n\
        fun raiseBetween(n: Int): Pair {\n\
            val l = Child(1)\n\
            return Pair(l, Child(100 / n))\n\
        }\n\
        fun raiseBeforeAndAfter(n: Int): Pair {\n\
            val l = Child(1)\n\
            val k = 100 / n\n\
            return Pair(l, Child(k))\n\
        }\n\
        fun earlyReturnBranch(flag: Boolean): Box {\n\
            val l = Child(1)\n\
            if (flag) { return Box(l) }\n\
            return Box(Child(2))\n\
        }\n\
        fun looped(n: Int): Box {\n\
            var kept = Box(Child(0))\n\
            var i = 0\n\
            while (i < n) {\n\
                val l = Child(i)\n\
                kept = Box(l)\n\
                i += 1\n\
            }\n\
            return kept\n\
        }\n\
        fun usedAfter(): Int {\n\
            val l = Child(1)\n\
            val b = Box(l)\n\
            return b.child.id + l.id\n\
        }\n\
        fun inBranchJoined(flag: Boolean): Box {\n\
            val l = Child(1)\n\
            var kept = Box(Child(0))\n\
            if (flag) { kept = Box(l) }\n\
            return kept\n\
        }\n";
    let composed = lower_source(source);

    // Every mode makes the same decisions in `body_counts_in` and `count_file`, and the shadow
    // plan agrees on every original local.
    let modes = [
        Mode::all(),
        Mode::naive(),
        Mode::parse(Some("-fusion,-immediates,-last-use"), None, None).unwrap(),
        Mode::parse(Some("-lent,-fusion,-immediates"), None, None).unwrap(),
        Mode::parse(None, Some("2"), None).unwrap(),
    ];
    for mode in &modes {
        let in_place_decisions = Decisions::default();
        let counted_decisions = Decisions::default();
        let counted = count_file(&composed, mode, &counted_decisions);
        for (id, body) in composed.bodies.iter() {
            if !body.type_parameters.is_empty() {
                continue;
            }
            let continued = continued_blocks(body);
            let counts = body_counts_in(&composed, id, &continued, mode, &in_place_decisions);
            let counted_body = &counted.bodies[id];
            for (local, _) in body.locals.iter() {
                assert_eq!(
                    counts.is_lent(local),
                    counted_body.is_lent(local),
                    "lent mismatch for _{} in {} under {:?}",
                    local.0,
                    composed.body_name(id),
                    mode
                );
            }
            let in_place_recorded =
                crate::shadow::record_candidates_with_counts(body, &composed.types, &counts);
            let counted_recorded = crate::record_candidates(counted_body, &counted.types);
            assert_eq!(
                in_place_recorded,
                counted_recorded[..body.locals.len()],
                "shadow records mismatch in {} under {:?}\n{}",
                composed.body_name(id),
                mode,
                counted.dump()
            );
            let report = verify_counted(
                &counted,
                id,
                Some(&counted_recorded),
                &crate::external_raises,
            );
            assert!(
                report.is_empty(),
                "verify_counted failed under {:?}:\n{}",
                mode,
                report.join("\n")
            );
        }
        assert_eq!(
            in_place_decisions.made(),
            counted_decisions.made(),
            "decision count mismatch under {:?}",
            mode
        );
    }

    // Confirm R3 actually fired on the expected functions and did not fire on the counter-cases.
    let counts_of = |name: &str| {
        let id = body_id(&composed, name);
        let body = &composed.bodies[id];
        let continued = continued_blocks(body);
        body_counts_in(
            &composed,
            id,
            &continued,
            &Mode::all(),
            &Decisions::default(),
        )
    };
    for name in [
        "simple",
        "raiseBetween",
        "raiseBeforeAndAfter",
        "earlyReturnBranch",
        "looped",
    ] {
        let counts = counts_of(name);
        assert!(
            counts.handed_shares.contains(&true) && counts.skipped_drops.contains(&true),
            "expected R3 hand-on in {}:\n{}",
            name,
            composed.dump()
        );
    }
    for name in ["usedAfter", "inBranchJoined"] {
        let counts = counts_of(name);
        assert!(
            counts.handed_shares.is_empty() && counts.skipped_drops.is_empty(),
            "expected no R3 hand-on in {}",
            name
        );
    }
    // In `earlyReturnBranch`, `l` has two whole drops (one on the early return, one on the
    // fall-through): only the early return's drop is skipped; the fall-through's drop runs.
    let branch_id = body_id(&composed, "earlyReturnBranch");
    let branch_body = &composed.bodies[branch_id];
    let branch_l = branch_body
        .locals
        .iter()
        .find(|(_, decl)| decl.name.as_deref() == Some("l"))
        .map(|(local, _)| local)
        .expect("l");
    let l_drops: Vec<BlockId> = branch_body
        .blocks
        .iter()
        .filter_map(|(block, data)| match &data.terminator.kind {
            TerminatorKind::Drop { place, .. } if place.as_local() == Some(branch_l) => Some(block),
            _ => None,
        })
        .collect();
    assert_eq!(
        l_drops.len(),
        2,
        "expected two drops of l in earlyReturnBranch"
    );
    let branch_counts = counts_of("earlyReturnBranch");
    assert_eq!(
        l_drops
            .iter()
            .filter(|block| branch_counts.skips_drop(**block))
            .count(),
        1,
        "only the early return's drop of l should be skipped"
    );

    // In `raiseBetween`, `l` is moved before `100 / n`, so it is not recorded across the raise.
    let between_id = body_id(&composed, "raiseBetween");
    let between_body = &composed.bodies[between_id];
    let between_l = between_body
        .locals
        .iter()
        .find(|(_, decl)| decl.name.as_deref() == Some("l"))
        .map(|(local, _)| local)
        .expect("l");
    let between_counts = counts_of("raiseBetween");
    let between_recorded = crate::shadow::record_candidates_with_counts(
        between_body,
        &composed.types,
        &between_counts,
    );
    assert!(
        !between_recorded[between_l.0 as usize],
        "l is moved before 100 / n and should not be recorded"
    );

    // Lowering composed MIR in place produces byte-for-byte identical CLIF to lowering the
    // `count_file` output (this program has no lent-call rewrites, so `count_file` only applies
    // R3 and lent conventions).
    let counted = count_file(&composed, &Mode::all(), &Decisions::default());
    let in_place_clif = crate::dump_file(&composed).expect("in-place CLIF");
    let counted_clif = crate::dump_file(&counted).expect("counted CLIF");
    assert_eq!(in_place_clif, counted_clif);
}

/// Task 6.2 of `count-optimizer`: `WordArray.set` and `WordArray.fill` take their element lent
/// and retain it after their checks, so `ArrayList.add(element: E)` lends `element` to
/// `storage.set`, holds no owned value across the bounds check, and links no shadow frame.
#[test]
fn array_list_add_lends_element_and_links_no_shadow_frame() {
    use prism_mir::counts::{body_counts_in, continued_blocks};

    let files = crate::test_support::lower_files(&crate::test_support::bundled(&[
        "prism/collections/array_list",
    ]));
    let array_list = files
        .iter()
        .find(|file| file.module == "prism/collections/array_list")
        .expect("array_list module");

    for mode in [Mode::naive(), Mode::all()] {
        let counted = count_file(array_list, &mode, &Decisions::default());
        for (id, body) in counted.bodies.iter() {
            if !body.type_parameters.is_empty() {
                continue;
            }
            let recorded = crate::record_candidates(body, &counted.types);
            let report = verify_counted(&counted, id, Some(&recorded), &crate::external_raises);
            assert!(
                report.is_empty(),
                "{} under {:?}:\n{}\n{}",
                counted.body_name(id),
                mode,
                report.join("\n"),
                counted.dump()
            );
            let composed_body = &array_list.bodies[id];
            let continued = continued_blocks(composed_body);
            let counts = body_counts_in(array_list, id, &continued, &mode, &Decisions::default());
            let in_place_recorded =
                crate::record_candidates_with_counts(composed_body, &array_list.types, &counts);
            assert_eq!(
                in_place_recorded,
                recorded[..composed_body.locals.len()],
                "shadow records mismatch in {} under {:?}",
                array_list.body_name(id),
                mode
            );
        }
    }

    // Find `ArrayList.add(element: E): Boolean` (the 2-argument overload: receiver + element).
    let counted = count_file(array_list, &Mode::all(), &Decisions::default());
    let (add_id, add_body) = counted
        .bodies
        .iter()
        .find(|(_, body)| {
            matches!(&body.owner, BodyOwner::Function(path)
                if path.name == "add" && body.argument_count == 2)
        })
        .expect("ArrayList.add(element)");
    let recorded = crate::record_candidates(add_body, &counted.types);
    let owned_recorded: Vec<usize> = recorded
        .iter()
        .enumerate()
        .filter(|(i, r)| {
            **r && crate::glue::owns_storage(
                &add_body.locals[prism_mir::LocalId(*i as u32)].ty,
                &counted.types,
            )
        })
        .map(|(i, _)| i)
        .collect();
    assert!(
        owned_recorded.is_empty(),
        "ArrayList.add should record no storage-owning locals, found {:?}\n{}",
        owned_recorded,
        counted.dump()
    );
    let clif = crate::dump_file(array_list).expect("array_list CLIF");
    let counted_clif = crate::dump_file(&counted).expect("counted array_list CLIF");
    let strip_block_numbers = |text: &str| {
        let mut out = String::with_capacity(text.len());
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i..].starts_with(b"block") && bytes.get(i + 5).is_some_and(u8::is_ascii_digit)
            {
                out.push_str("blockN");
                i += 5;
                while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1;
                }
            } else {
                out.push(bytes[i] as char);
                i += 1;
            }
        }
        out
    };
    assert_eq!(
        strip_block_numbers(&clif),
        strip_block_numbers(&counted_clif),
        "in-place lowering of array_list must match count_file"
    );
    // Locate `add`'s function body in the CLIF dump and confirm it does not touch the shadow head.
    let add_symbol = crate::symbols::symbols_of(array_list)[add_id.0 as usize].clone();
    let header = format!("function {}", add_symbol);
    let start = clif
        .find(&header)
        .unwrap_or_else(|| panic!("missing {} in CLIF", header));
    let rest = &clif[start + header.len()..];
    let end = rest.find("\nfunction ").unwrap_or(rest.len());
    let add_clif = &rest[..end];
    assert!(
        !add_clif.contains(prism_runtime::unwind::SHADOW_HEAD_SYMBOL),
        "ArrayList.add should not link a shadow frame:\n{}",
        add_clif
    );
}

/// Regression for Finding 1: `verify_counted` catches a faulty R3 move while an alias (copied
/// borrow, branch-merged borrow, closure capturing a borrow, or borrow returned by a call) is
/// still used later, and `count_file` never performs R3 on any of those four shapes.
#[test]
fn verify_counted_catches_r3_move_while_borrow_aliased() {
    let source = "
        class Inner(val value: Int)
        class Outer(val inner: Inner)
        class Dropper(owner: Outer) {
            val tag: Int = owner.inner.value + 1
        }
        fun peek(o: &Outer): &Inner = &o.inner

        fun caseA(): Int {
            val l = Outer(Inner(42))
            val r: &Inner = &l.inner
            val r2: &Inner = r
            val d = Dropper(l)
            return r2.value + d.tag
        }

        fun caseB(flag: Boolean): Int {
            val l1 = Outer(Inner(17))
            val l2 = Outer(Inner(29))
            val r: &Inner = if (flag) &l1.inner else &l2.inner
            val d = Dropper(l1)
            return r.value + d.tag
        }

        inline fun combine(f: () -> Int, d: Dropper): Int = f() + d.tag

        fun caseC(): Int {
            val l = Outer(Inner(53))
            val r: &Inner = &l.inner
            return combine({ r.value }, Dropper(l))
        }

        fun caseD(): Int {
            val l = Outer(Inner(64))
            val r = peek(&l)
            val d = Dropper(l)
            return r.value + d.tag
        }
    ";
    let mir = lower_source(source);
    let counted = count_file(&mir, &Mode::all(), &Decisions::default());
    for name in ["caseA", "caseB", "caseC", "caseD"] {
        let (id, body) = counted
            .bodies
            .iter()
            .find(|(_, body)| matches!(&body.owner, BodyOwner::Function(path) if path.name == name))
            .unwrap_or_else(|| panic!("missing {}", name));
        let recorded = crate::record_candidates(body, &counted.types);
        let violations = verify_counted(&counted, id, Some(&recorded), &crate::external_raises);
        assert!(
            violations.is_empty(),
            "{} should be balanced:\n{}\n{}",
            name,
            violations.join("\n"),
            counted.dump()
        );

        // Plant the broken R3 rewrite (`_t = share _l` -> `_t = move _l`, `drop _l` -> `goto`)
        // for the first `Outer` user local (`l` or `l1`) and assert `verify_counted` rejects it.
        let mut faulty = counted.clone();
        let body = &mut faulty.bodies[id];
        let owner = body
            .locals
            .iter()
            .find_map(|(local, declaration)| {
                (declaration.kind == prism_mir::LocalKind::User
                    && matches!(declaration.name.as_deref(), Some("l" | "l1")))
                .then_some(local)
            })
            .expect("owner local");
        let mut rewrote_share = false;
        let mut removed_drop = false;
        for (_, block) in body.blocks.iter_mut() {
            for statement in &mut block.statements {
                if let StatementKind::Assign(_, rvalue) = &mut statement.kind {
                    if let Rvalue::Share(place) = &**rvalue {
                        if place.as_local() == Some(owner) {
                            **rvalue = Rvalue::Use(Operand::Move(place.clone(), statement.span));
                            rewrote_share = true;
                        }
                    }
                }
            }
            if let TerminatorKind::Drop { place, target } = &block.terminator.kind {
                if place.as_local() == Some(owner) {
                    block.terminator.kind = TerminatorKind::Goto(*target);
                    removed_drop = true;
                }
            }
        }
        assert!(
            rewrote_share && removed_drop,
            "{}: expected R3 not to have rewritten owner already:\n{}",
            name,
            counted.dump()
        );
        let report = verify_counted(&faulty, id, None, &crate::external_raises).join("\n");
        assert!(
            report.contains("moved or released while aliased"),
            "{}: verify_counted should report dangling alias:\n{}\n{}",
            name,
            report,
            faulty.dump()
        );
    }
}

/// Regression for Finding 2: boxing a moved 32-bit scalar temporary (`xs.add(n + 1)` and
/// `takeAny(n + 2)`) is still lent by `Rule::Immediates`, emits no release of the boxed word,
/// and links no shadow frame.
#[test]
fn boxed_computed_immediates_are_lent_and_link_no_shadow_frame() {
    let source = "
        import /prism/collections/array_list
        fun takeAny(x: Any): Int = 1
        fun callTakeAny(n: Int): Int = takeAny(n + 2)
        fun pushPlusOne(xs: ArrayList<Int>, n: Int): Boolean = xs.add(n + 1)
    ";
    let mut sources = crate::test_support::bundled(&["prism/collections/array_list"]);
    sources.push(("main", source));
    let files = crate::test_support::lower_files(&sources);
    let main_file = files
        .iter()
        .find(|file| file.module == "main")
        .expect("main file");
    let counted = count_file(main_file, &Mode::all(), &Decisions::default());
    let clif = crate::dump_file(main_file).expect("main CLIF");

    for name in ["callTakeAny", "pushPlusOne"] {
        let (id, body) = counted
            .bodies
            .iter()
            .find(|(_, body)| matches!(&body.owner, BodyOwner::Function(path) if path.name == name))
            .unwrap_or_else(|| panic!("missing {}", name));
        let recorded = crate::record_candidates(body, &counted.types);
        let violations = verify_counted(&counted, id, Some(&recorded), &crate::external_raises);
        assert!(
            violations.is_empty(),
            "{}: {}\n{}",
            name,
            violations.join("\n"),
            counted.dump()
        );
        let any_box_lent = body.blocks.iter().any(|(_, data)| {
            data.statements.iter().any(|statement| {
                matches!(
                    &statement.kind,
                    StatementKind::Assign(place, rvalue)
                        if matches!(**rvalue, Rvalue::Box(_))
                            && place.as_local().is_some_and(|local| body.is_lent(local))
                )
            })
        });
        assert!(
            any_box_lent,
            "{} should lend its boxed computed immediate:\n{}",
            name,
            counted.dump()
        );

        let symbol = crate::symbols::symbols_of(main_file)[id.0 as usize].clone();
        let header = format!("function {}", symbol);
        let start = clif
            .find(&header)
            .unwrap_or_else(|| panic!("missing {} in CLIF", header));
        let rest = &clif[start + header.len()..];
        let end = rest.find("\nfunction ").unwrap_or(rest.len());
        let fn_clif = &rest[..end];
        assert!(
            !fn_clif.contains(prism_runtime::unwind::SHADOW_HEAD_SYMBOL),
            "{} should not link a shadow frame:\n{}",
            name,
            fn_clif
        );
        assert!(
            !fn_clif.contains("prism_rt_object_release"),
            "{} should not release a boxed immediate:\n{}",
            name,
            fn_clif
        );
    }
}

/// Regression for Finding 3 and Nitpick 1: under `PRISM_COUNTS=-lent`, R3 must not treat a lent
/// argument after a constant (`take(1, l)`) or a counted value boxed into a lent `Any` parameter
/// (`takeAny(l)`) as consumed.
#[test]
fn r3_does_not_move_lent_arguments_after_constants_or_boxes() {
    let source = "
        class Child(val id: Int)
        fun take(n: Int, c: Child): Int = n + c.id
        fun takeAny(x: Any): Int = 1

        fun afterConstant(): Int {
            val l = Child(7)
            return take(1, l)
        }

        fun boxedToLent(): Int {
            val l = Child(9)
            return takeAny(l)
        }
    ";
    let mir = lower_source(source);
    let no_lent = Mode::parse(Some("-lent"), None, None).unwrap();
    let counted = count_file(&mir, &no_lent, &Decisions::default());
    for name in ["afterConstant", "boxedToLent"] {
        let (id, body) = counted
            .bodies
            .iter()
            .find(|(_, body)| matches!(&body.owner, BodyOwner::Function(path) if path.name == name))
            .unwrap_or_else(|| panic!("missing {}", name));
        let recorded = crate::record_candidates(body, &counted.types);
        let violations = verify_counted(&counted, id, Some(&recorded), &crate::external_raises);
        assert!(
            violations.is_empty(),
            "{}: {}\n{}",
            name,
            violations.join("\n"),
            counted.dump()
        );
        let local_l = body
            .locals
            .iter()
            .find_map(|(local, declaration)| {
                (declaration.name.as_deref() == Some("l")).then_some(local)
            })
            .expect("local l");
        let kept_drop = body.blocks.iter().any(|(_, data)| {
            matches!(
                &data.terminator.kind,
                TerminatorKind::Drop { place, .. } if place.as_local() == Some(local_l)
            )
        });
        assert!(
            kept_drop,
            "{} under -lent must not hand l on at a lent call:\n{}",
            name,
            counted.dump()
        );
    }
}

/// Regression for stale `shared_by` in R3 `hand_on()`: when a run shares a local `l` twice
/// (`_t1 = share l` consumed into `Pair`'s owned parameter, then `_t2 = share l` NOT consumed —
/// e.g. `(l as Any) is Sub` in default mode, or `side(l)` under `-lent`), consuming `_t1` must
/// not mark `_t2`'s newer pending hand-on as consumed.
#[test]
fn r3_does_not_mark_second_unconsumed_share_via_stale_shared_by() {
    let source = "
        open class Base(val id: Int)
        class Sub(id: Int) : Base(id)
        class Pair(val a: Base, val flag: Boolean)
        class PairInt(val a: Base, val n: Int)
        fun side(x: Base): Int = x.id + 1

        fun withTypeTest(): Int {
            val l = Sub(42)
            val p = Pair(l, (l as Any) is Sub)
            return if (p.flag) p.a.id else -1
        }

        fun withLentSideCall(): Int {
            val l = Sub(42)
            val p = PairInt(l, side(l))
            return p.a.id + p.n
        }
    ";
    let mir = lower_source(source);
    let cases = [
        ("withTypeTest", Mode::all()),
        (
            "withLentSideCall",
            Mode::parse(Some("-lent"), None, None).unwrap(),
        ),
    ];
    for (name, mode) in cases {
        let counted = count_file(&mir, &mode, &Decisions::default());
        let (id, body) = counted
            .bodies
            .iter()
            .find(|(_, body)| matches!(&body.owner, BodyOwner::Function(path) if path.name == name))
            .unwrap_or_else(|| panic!("missing {}", name));
        let recorded = crate::record_candidates(body, &counted.types);
        let violations = verify_counted(&counted, id, Some(&recorded), &crate::external_raises);
        assert!(
            violations.is_empty(),
            "{}: {}\n{}",
            name,
            violations.join("\n"),
            counted.dump()
        );

        // Verify in-place `body_counts_in` agrees and makes zero handed-share decisions for `l`.
        let composed_body = &mir.bodies[id];
        let continued = prism_mir::counts::continued_blocks(composed_body);
        let in_place =
            prism_mir::counts::body_counts_in(&mir, id, &continued, &mode, &Decisions::default());
        let local_l = body
            .locals
            .iter()
            .find_map(|(local, declaration)| {
                (declaration.name.as_deref() == Some("l")).then_some(local)
            })
            .expect("local l");
        let kept_drop = body.blocks.iter().any(|(_, data)| {
            matches!(
                &data.terminator.kind,
                TerminatorKind::Drop { place, .. } if place.as_local() == Some(local_l)
            )
        });
        assert!(
            kept_drop,
            "{} must keep drop of l (must not move non-consuming second share):\n{}",
            name,
            counted.dump()
        );
        // Every non-lent share of `l` must stay a share, not become a handed-on move.
        for (_, data) in composed_body.blocks.iter() {
            for statement in &data.statements {
                if let StatementKind::Assign(place, rvalue) = &statement.kind {
                    if let (Some(target), Rvalue::Share(of)) = (place.as_local(), &**rvalue) {
                        if of.as_local() == Some(local_l) {
                            assert!(
                                !in_place.is_handed_share(target),
                                "{} must not hand {} = share l on:\n{}",
                                name,
                                target.0,
                                counted.dump()
                            );
                        }
                    }
                }
            }
        }
    }
}

/// `shared-function-values` `mir` spec scenarios (task 2.4):
/// - `Holder({ a + 1 })`: closure local is `(lent)`, constructor receives `share`, no drop.
/// - `run(g)` where `g = { a + 1 }`: `g` is `(lent)`, no `share`, no drop, passed by `copy`.
#[test]
fn frame_closure_counted_mir_spec_scenarios() {
    let source = "
        class Holder(val f: () -> Int)
        inline fun run(f: () -> Int): Int = f()
        fun runEscaping(f: () -> Int): Int = f()
        fun make(a: Int): Holder = Holder({ a + 1 })
        fun directBorrowing(a: Int): Int = run({ a + 1 })
        fun onceEscaping(a: Int): Int {
            val g = { a + 1 }
            return runEscaping(g)
        }
    ";
    let mir = lower_source(source);
    let counted = count_file(&mir, &Mode::all(), &Decisions::default());
    let dump = counted.dump();

    // Verify all bodies are balanced and validate cleanly.
    for name in ["make", "directBorrowing", "onceEscaping"] {
        let violations = check(&counted, name);
        assert!(violations.is_empty(), "{}: {}\n{}", name, violations, dump);
    }
    assert!(
        counted.validate().is_empty(),
        "counted MIR should validate: {:?}\n{}",
        counted.validate(),
        dump
    );

    // 1. `make`: closure local is `(lent)`, constructor receives a `share` of it, nothing dropped.
    let make_id = body_id(&counted, "make");
    let make = &counted.bodies[make_id];
    let closure_local = make
        .blocks
        .iter()
        .find_map(|(_, data)| {
            data.statements.iter().find_map(|s| match &s.kind {
                StatementKind::Assign(place, rvalue)
                    if matches!(&**rvalue, Rvalue::Closure { .. }) =>
                {
                    place.as_local()
                }
                _ => None,
            })
        })
        .expect("closure local in make");
    assert!(
        make.is_lent(closure_local),
        "make's closure local _{} must be lent:\n{}",
        closure_local.0,
        dump
    );
    let has_share_of_closure = make.blocks.iter().any(|(_, data)| {
        data.statements.iter().any(|s| {
            matches!(
                &s.kind,
                StatementKind::Assign(_, rvalue)
                    if matches!(&**rvalue, Rvalue::Share(of) if of.as_local() == Some(closure_local))
            )
        })
    });
    assert!(
        has_share_of_closure,
        "make must share its closure local _{}:\n{}",
        closure_local.0, dump
    );
    let drops_closure = make.blocks.iter().any(|(_, data)| {
        matches!(
            &data.terminator.kind,
            TerminatorKind::Drop { place, .. } if place.as_local() == Some(closure_local)
        )
    });
    assert!(
        !drops_closure,
        "make must not drop its lent closure local _{}:\n{}",
        closure_local.0, dump
    );

    // 2. `directBorrowing` and `onceEscaping`: closure local is `(lent)`, has no `share` anywhere
    // in the body, no `drop`, and is passed as an uncounted `copy` (directly or through a lent
    // argument temporary).
    for name in ["directBorrowing", "onceEscaping"] {
        let id = body_id(&counted, name);
        let body = &counted.bodies[id];
        let closure_local = body
            .blocks
            .iter()
            .find_map(|(_, data)| {
                data.statements.iter().find_map(|s| match &s.kind {
                    StatementKind::Assign(place, rvalue)
                        if matches!(&**rvalue, Rvalue::Closure { .. }) =>
                    {
                        place.as_local()
                    }
                    _ => None,
                })
            })
            .expect("closure local");
        assert!(
            body.is_lent(closure_local),
            "{}'s closure local _{} must be lent:\n{}",
            name,
            closure_local.0,
            dump
        );
        let any_share = body.blocks.iter().any(|(_, data)| {
            data.statements.iter().any(|s| {
                matches!(
                    &s.kind,
                    StatementKind::Assign(_, rvalue) if matches!(&**rvalue, Rvalue::Share(_))
                )
            })
        });
        assert!(!any_share, "{} must have no share:\n{}", name, dump);
        let any_drop = body
            .blocks
            .iter()
            .any(|(_, data)| matches!(&data.terminator.kind, TerminatorKind::Drop { .. }));
        assert!(!any_drop, "{} must have no drop:\n{}", name, dump);
        let copies_arg = body.blocks.iter().any(|(_, data)| {
            matches!(
                &data.terminator.kind,
                TerminatorKind::Call { arguments, .. }
                    if arguments.iter().any(|arg| matches!(
                        arg,
                        Operand::Copy(place, _) if body.is_lent(place.local)
                    ))
            )
        });
        assert!(
            copies_arg,
            "{} must pass a lent uncounted copy:\n{}",
            name, dump
        );
    }
}

/// Promoting the SAME frame closure local via TWO `Rvalue::Share` statements — both for a
/// `DescribedUnowning` closure (`Int` capture) and a `DescribedOwning` closure (`String` capture)
/// — creates two independent heap closures, retains the captured `String` cleanly for each share,
/// discards the frame closure cleanly, and leaves zero live allocations under the allocation check.
#[test]
fn two_promoting_shares_of_same_frame_closure_run_and_free_cleanly() {
    let source = "
        class Pair(val a: () -> Int, val b: () -> Int)
        fun twoUnowning(n: Int): Int {
            val f = { n * 3 + 1 }
            val p = Pair(f, f)
            return p.a() + p.b()
        }
        fun twoOwning(n: Int): Int {
            val s = n.toString()
            val f = { s.length + n }
            val p = Pair(f, f)
            return p.a() + p.b()
        }
    ";
    let mir = lower_source(source);
    let counted = count_file(&mir, &Mode::all(), &Decisions::default());

    for name in ["twoUnowning", "twoOwning"] {
        let id = body_id(&counted, name);
        let body = &counted.bodies[id];
        let local_f = body
            .locals
            .iter()
            .find_map(|(local, decl)| (decl.name.as_deref() == Some("f")).then_some(local))
            .expect("local f");
        let shares = body
            .blocks
            .iter()
            .flat_map(|(_, data)| data.statements.iter())
            .filter(|statement| {
                matches!(
                    &statement.kind,
                    StatementKind::Assign(_, rvalue)
                        if matches!(&**rvalue, Rvalue::Share(of) if of.as_local() == Some(local_f))
                )
            })
            .count();
        assert_eq!(shares, 2, "{} should have two shares of f", name);
        let recorded = crate::record_candidates(&counted.bodies[id], &counted.types);
        let violations = verify_counted(&counted, id, Some(&recorded), &crate::external_raises);
        assert!(
            violations.is_empty(),
            "{}: {}\n{}",
            name,
            violations.join("\n"),
            counted.dump()
        );
    }
    assert!(counted.validate().is_empty(), "{:?}", counted.validate());

    let mut files = crate::test_support::lower_files(&crate::test_support::bundled(&[]));
    files.push(counted);
    let program = crate::Program::compile(&files).expect("compile");
    prism_runtime::unwind::hold_role_on_this_thread();
    let two_unowning: extern "C" fn(i32) -> i32 = unsafe {
        std::mem::transmute_copy(
            &program
                .function_address("main::twoUnowning")
                .expect("twoUnowning symbol"),
        )
    };
    let two_owning: extern "C" fn(i32) -> i32 = unsafe {
        std::mem::transmute_copy(
            &program
                .function_address("main::twoOwning")
                .expect("twoOwning symbol"),
        )
    };

    // Execute both under the runtime allocation check (zero leaks, balanced counts).
    // `twoUnowning`: Pair(1) + 2 promoted closures(2) = 3 objects.
    // `twoOwning`: 1 string(1) + Pair(1) + 2 promoted closures(2) = 4 objects.
    let run_checked = |call: &dyn Fn() -> i32| -> (i32, u64) {
        let _lock = prism_runtime::test_lock();
        prism_runtime::start(Vec::new(), true);
        let result = call();
        let statistics = prism_runtime::allocation_statistics();
        assert_eq!(prism_runtime::finish(), 0);
        prism_runtime::start(Vec::new(), false);
        assert_eq!(
            statistics.live_allocations, 0,
            "leaked allocations: {:?}",
            statistics
        );
        (result, statistics.allocations_made)
    };

    let (res_unowning, allocs_unowning) = run_checked(&|| two_unowning(10));
    assert_eq!(res_unowning, 62);
    assert_eq!(allocs_unowning, 3);

    let (res_owning, allocs_owning) = run_checked(&|| two_owning(100));
    assert_eq!(res_owning, 206);
    assert_eq!(allocs_owning, 4);
}

/// Regression for passing a borrowing closure to a constructor's or `#init`'s plain
/// (non-`escaping`) function parameter: `Runner { x += 1 }`, `Sub { x += 10 }`, and a
/// secondary constructor forwarding a borrowing closure through `super({ ... })`.
#[test]
fn borrowing_closure_passed_to_plain_constructor_and_super_init_is_balanced() {
    let source = "
        class Runner(f: () -> Unit) {
            init {
                f()
            }
        }
        open class OpenBase(f: () -> Unit) {
            init {
                f()
            }
        }
        class Sub(f: () -> Unit) : OpenBase(f)
        class Box(var value: Int)
        class SubSuper(b: &Box) : OpenBase({ b.value += 100 })
        fun forward(f: () -> Unit) {
            val r = Runner(f)
        }
        fun runAll(): Int {
            var x = 0
            val r = Runner { x += 1 }
            val s = Sub { x += 10 }
            forward { x += 1000 }
            val b = Box(0)
            val k = SubSuper(&b)
            return x + b.value
        }
    ";
    let mir = lower_source(source);
    for mode in [Mode::all(), Mode::naive()] {
        let counted = count_file(&mir, &mode, &Decisions::default());
        let validation = counted.validate();
        assert!(
            validation.is_empty(),
            "mode {:?}: counted.validate() failed: {:?}\n{}",
            mode,
            validation,
            counted.dump()
        );
        for (id, body) in counted.bodies.iter() {
            let recorded = crate::record_candidates(body, &counted.types);
            let violations = verify_counted(&counted, id, Some(&recorded), &crate::external_raises);
            assert!(
                violations.is_empty(),
                "mode {:?}, {:?}: {}\n{}",
                mode,
                body.owner,
                violations.join("\n"),
                counted.dump()
            );
        }
    }

    let counted = count_file(&mir, &Mode::all(), &Decisions::default());
    let mut files = crate::test_support::lower_files(&crate::test_support::bundled(&[]));
    files.push(counted);
    let program = crate::Program::compile(&files).expect("compile");
    prism_runtime::unwind::hold_role_on_this_thread();
    let run_all: extern "C" fn() -> i32 = unsafe {
        std::mem::transmute_copy(
            &program
                .function_address("main::runAll")
                .expect("runAll symbol"),
        )
    };
    let _lock = prism_runtime::test_lock();
    prism_runtime::start(Vec::new(), true);
    let result = run_all();
    let statistics = prism_runtime::allocation_statistics();
    assert_eq!(prism_runtime::finish(), 0);
    prism_runtime::start(Vec::new(), false);
    assert_eq!(result, 1111);
    assert_eq!(
        statistics.live_allocations, 0,
        "leaked allocations: {:?}",
        statistics
    );
}

#[test]
fn lent_indirect_callee_elides_stable_val_field_share_and_keeps_var_field_share() {
    let source = r#"
class Fixed(val f: () -> Int)
class Mutable(var f: () -> Int)

fun callFixed(h: Fixed): Int = h.f()
fun callMutable(h: Mutable): Int = h.f()
"#;
    let mir = lower_source(source);
    let counted = count_file(&mir, &Mode::all(), &Decisions::default());

    let fixed_id = body_id(&counted, "callFixed");
    let fixed_shares = counted.bodies[fixed_id]
        .blocks
        .iter()
        .flat_map(|(_, data)| data.statements.iter())
        .filter(|statement| {
            matches!(
                &statement.kind,
                StatementKind::Assign(_, rvalue) if matches!(&**rvalue, Rvalue::Share(_))
            )
        })
        .count();
    assert_eq!(
        fixed_shares,
        0,
        "val property call should lend callee without sharing:\n{}",
        counted.dump()
    );

    let mutable_id = body_id(&counted, "callMutable");
    let mutable_shares = counted.bodies[mutable_id]
        .blocks
        .iter()
        .flat_map(|(_, data)| data.statements.iter())
        .filter(|statement| {
            matches!(
                &statement.kind,
                StatementKind::Assign(_, rvalue) if matches!(&**rvalue, Rvalue::Share(_))
            )
        })
        .count();
    assert_eq!(
        mutable_shares,
        1,
        "var property call must retain a temporary share across the call:\n{}",
        counted.dump()
    );

    for id in [fixed_id, mutable_id] {
        let recorded = crate::record_candidates(&counted.bodies[id], &counted.types);
        let violations = verify_counted(&counted, id, Some(&recorded), &crate::external_raises);
        assert!(violations.is_empty(), "{:?}", violations);
    }
}

/// Regression test (`shared-function-values` Group 3 re-review finding 2): lowering a
/// `MirPhase::Counted` file must recompute `counts.callee_hold_locals` so calling a function
/// through a `var` property or borrowed enum payload retains heap closures without promoting
/// borrowing or frame closures in both `Mode::all()` and `Mode::naive()`.
#[test]
fn counted_mir_callee_hold_does_not_promote_borrowing_closure() {
    let source = r#"
class Holder(var f: () -> Int)
enum Action { Run(() -> Int) }

inline fun apply(f: () -> Int): Int = f()

fun callRef(a: &Action): Int = when (a) { Action.Run(val f) -> f() }

fun callHolder(h: Holder): Int = h.f()

fun runAll(): Int {
    var acc = 10
    val a = apply {
        acc = acc + 5
        acc
    }
    val owned = { acc }
    val action = Action.Run(owned)
    val _d = callRef(&action)

    val h = Holder({ 0 })
    val s = "heap" + "!"
    h.f = {
        h.f = { 99 }
        s.length
    }
    val b = callHolder(h)
    val c = callHolder(h)
    return a * 1000 + b * 100 + c
}
"#;
    let mir = lower_source(source);
    let base_files = crate::test_support::lower_files(&crate::test_support::bundled(&[]));
    for mode in [Mode::all(), Mode::naive()] {
        let counted = count_file(&mir, &mode, &Decisions::default());
        let run_all_body = &counted.bodies[body_id(&counted, "runAll")];
        let closure_locals = prism_mir::counts::classify_closure_locals(&counted, run_all_body);
        let borrowing =
            prism_mir::counts::borrowing_function_locals(&counted, run_all_body, &closure_locals);
        assert!(
            borrowing.iter().any(|&flag| flag),
            "expected a genuine borrowing closure local in runAll:\n{}",
            counted.dump()
        );
        let call_ref_body = &counted.bodies[body_id(&counted, "callRef")];
        assert!(
            prism_mir::counts::callee_hold_function_locals(call_ref_body)
                .iter()
                .any(|&flag| flag),
            "expected a callee-hold temporary in callRef:\n{}",
            counted.dump()
        );
        for (id, body) in counted.bodies.iter() {
            let recorded = crate::record_candidates(body, &counted.types);
            let violations = verify_counted(&counted, id, Some(&recorded), &crate::external_raises);
            assert!(
                violations.is_empty(),
                "mode {:?}, {:?}: {}\n{}",
                mode,
                body.owner,
                violations.join("\n"),
                counted.dump()
            );
        }
        let mut files = base_files.clone();
        files.push(counted);
        let program = crate::Program::compile(&files).expect("compile");
        prism_runtime::unwind::hold_role_on_this_thread();
        let run_all: extern "C" fn() -> i32 = unsafe {
            std::mem::transmute_copy(
                &program
                    .function_address("main::runAll")
                    .expect("runAll symbol"),
            )
        };
        let _lock = prism_runtime::test_lock();
        prism_runtime::start(Vec::new(), true);
        let result = run_all();
        let statistics = prism_runtime::allocation_statistics();
        assert_eq!(prism_runtime::finish(), 0);
        prism_runtime::start(Vec::new(), false);
        assert_eq!(result, 15599, "mode {:?}", mode);
        assert_eq!(
            statistics.live_allocations, 0,
            "mode {:?} leaked allocations: {:?}",
            mode, statistics
        );
    }
}
