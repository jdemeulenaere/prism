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
