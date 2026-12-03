//! Which locals held in Cranelift variables share one (D20 of `collections`, a fix of the
//! lowering's compile time).
//!
//! Cranelift's SSA builder keeps, for every variable, a map indexed by block, which grows to the
//! highest block the variable is defined or looked up in. A body with one variable per loop
//! counter, call result or user local therefore costs the number of variables times the number
//! of blocks: thousands of loops in one body lowered in quadratic time. Locals whose live blocks
//! never meet hold no value at the same time, so they can share a variable: on every path from
//! a definition of one to its uses, no other local of the variable is written, and Cranelift's
//! SSA construction gives each use its own local's definition.
//!
//! A local's blocks are those that mention it and those it is live into, found by walking back
//! from each block where it is read before being written, up to the blocks that write it.
//! Only locals live in a few blocks share variables (loop counters, call results, the locals
//! of one statement or loop); a local live longer keeps its own, as before, and so costs
//! nothing to find. Locals are given variables in order, each one of the few variables of its machine type last
//! given a local, when no local holding it occupies any of its blocks, and a new one otherwise.
//! The walk costs each local's live blocks, and the assignment a constant number of lookups per
//! live block, so the whole is linear in the sum of the locals' live blocks.

use cranelift_codegen::ir::Type as MachineType;
use prism_mir::{
    Body, Callee, Capture, LocalId, Operand, Place, Rvalue, StatementKind, TerminatorKind,
};
use rustc_hash::{FxHashMap, FxHashSet};

/// How many of the variables last given a local of one type a local may share.
const REUSE_CANDIDATES: usize = 16;

/// How many blocks a local may be live in and still share a variable: enough for the locals
/// of a loop over a collection, whose two forms (D6 of `kotlin-collections`) span about twenty
/// blocks, so that a body of many such loops does not give each loop's cursor, count and test
/// a variable of its own (`compile_timing`'s `list-loops`: its `lower` stage grew x6.4 per x4
/// at 16, x4.6 at 32, the same at 64).
const SHARED_LIVE_BLOCKS: usize = 32;

/// What [`shared_variables`] decides for the candidates: the variable each shares, by index
/// into `types`.
pub(crate) struct Variables {
    pub classes: Vec<Option<usize>>,
    pub types: Vec<MachineType>,
}

/// The variable each candidate local shares, by index into the returned machine types: one
/// entry per local, `None` for a local that is not a candidate. A candidate is a local held in
/// a variable of the machine type `candidates` gives it. A long-lived candidate that
/// `in_memory_when_long_lived` names gets no variable (`None`): the caller keeps it in a stack
/// slot, as it does a counted reference live over many branches, whose release at the end of
/// its scope would make Cranelift's SSA construction walk every merge since its definition,
/// once per such local.
pub(crate) fn shared_variables(
    body: &Body,
    candidates: &[Option<MachineType>],
    in_memory_when_long_lived: &[bool],
    skipped_drops: &[bool],
) -> Variables {
    let count = body.blocks.len();
    // For each block, the candidates it mentions, each with whether it is read before it is
    // wholly written there (live into the block).
    let mut mentions: Vec<Vec<(LocalId, bool)>> = vec![Vec::new(); count];
    let mut predecessors: Vec<Vec<usize>> = vec![Vec::new(); count];
    // The block each candidate was last noted in, plus one: a local's first mention in a block
    // decides whether it is read first there, with no map per block.
    let mut noted_in: Vec<u32> = vec![0; candidates.len()];
    for (block, data) in body.blocks.iter() {
        let index = block.0 as usize;
        let stamp = block.0 + 1;
        let mut order = Vec::new();
        let mut note = |local: LocalId, written: bool| {
            let noted = &mut noted_in[local.0 as usize];
            if candidates[local.0 as usize].is_none() || *noted == stamp {
                return;
            }
            *noted = stamp;
            order.push((local, !written));
        };
        for statement in &data.statements {
            match &statement.kind {
                StatementKind::Assign(place, rvalue) => {
                    rvalue_reads(rvalue, &mut |local| note(local, false));
                    write(place, &mut note);
                }
                StatementKind::Read(place)
                | StatementKind::KeepShare(place)
                | StatementKind::CheckInitialized { place, .. } => {
                    place_reads(place, &mut |local| note(local, false))
                }
                StatementKind::Destructure { source, parts, .. } => {
                    note(*source, false);
                    for (_, target) in parts {
                        note(*target, true);
                    }
                }
                StatementKind::StorageLive(_)
                | StatementKind::StorageDead(_)
                | StatementKind::GroupStart(_)
                | StatementKind::GroupEnd(_) => {}
                StatementKind::BeginAccess { place, record, .. } => {
                    place_reads(place, &mut |local| note(local, false));
                    note(*record, true);
                }
                StatementKind::AccessDepth { record, .. } => note(*record, true),
                StatementKind::EndAccesses { start, end, .. } => {
                    note(*start, false);
                    if let Some(end) = end {
                        note(*end, false);
                    }
                }
                StatementKind::WriteOut { value, .. } => {
                    operand_reads(value, &mut |local| note(local, false))
                }
            }
        }
        match &data.terminator.kind {
            TerminatorKind::SwitchInt { value, .. } => {
                operand_reads(value, &mut |local| note(local, false))
            }
            TerminatorKind::Call {
                callee,
                arguments,
                destination,
                ..
            } => {
                if let Callee::Value(place, _) = callee {
                    place_reads(place, &mut |local| note(local, false));
                }
                for argument in arguments {
                    operand_reads(argument, &mut |local| note(local, false));
                }
                write(destination, &mut note);
            }
            TerminatorKind::ProtectedCall {
                captures,
                result_slot,
                return_slot,
                ..
            } => {
                for capture in captures {
                    place_reads(capture, &mut |local| note(local, false));
                }
                if let Some(slot) = result_slot {
                    note(*slot, true);
                }
                if let Some(slot) = return_slot {
                    note(*slot, true);
                }
            }
            TerminatorKind::Drop { place, .. } => {
                if !skipped_drops.get(index).copied().unwrap_or(false) {
                    place_reads(place, &mut |local| note(local, false));
                }
            }
            TerminatorKind::Remembered {
                composer,
                destination,
                ..
            } => {
                operand_reads(composer, &mut |local| note(local, false));
                write(destination, &mut note);
            }
            TerminatorKind::Goto(_) | TerminatorKind::Return | TerminatorKind::Unreachable => {}
        }
        mentions[index] = order;
        for successor in data.terminator.kind.successors() {
            predecessors[successor.0 as usize].push(index);
        }
    }
    // Each candidate's blocks, without repeats: its mentions (each block notes a local once),
    // then the blocks it is live into or through. Sets as short vectors: a local with more than
    // [`SHARED_LIVE_BLOCKS`] blocks is long-lived and is not walked, so that every set a walk
    // searches holds at most about twice that many blocks.
    let mut blocks: Vec<Vec<usize>> = vec![Vec::new(); candidates.len()];
    let mut writes: Vec<Vec<usize>> = vec![Vec::new(); candidates.len()];
    let mut exposed: Vec<Vec<usize>> = vec![Vec::new(); candidates.len()];
    for (block, mentioned) in mentions.iter().enumerate() {
        for (local, read_first) in mentioned {
            let local = local.0 as usize;
            blocks[local].push(block);
            if *read_first {
                exposed[local].push(block);
            } else {
                writes[local].push(block);
            }
        }
    }
    // A local live over more blocks than [`SHARED_LIVE_BLOCKS`] keeps a variable of its own:
    // finding the blocks of every long-lived local would cost their total, quadratic in a body
    // of many locals live to its end, which its own variable does not.
    let mut long_lived = vec![false; candidates.len()];
    for local in 0..candidates.len() {
        if blocks[local].len() > SHARED_LIVE_BLOCKS {
            long_lived[local] = true;
            continue;
        }
        let mut pending = std::mem::take(&mut exposed[local]);
        let mut visited: Vec<usize> = pending.clone();
        'walk: while let Some(block) = pending.pop() {
            for &predecessor in &predecessors[block] {
                if !blocks[local].contains(&predecessor) {
                    blocks[local].push(predecessor);
                }
                if blocks[local].len() > SHARED_LIVE_BLOCKS {
                    long_lived[local] = true;
                    break 'walk;
                }
                // A block that writes the local first ends its live range going back.
                if !writes[local].contains(&predecessor) && !visited.contains(&predecessor) {
                    visited.push(predecessor);
                    pending.push(predecessor);
                }
            }
        }
    }
    // A variable of the local's type that no local given one occupies in its blocks, among the
    // few last given one; otherwise a new variable. Looking at only those keeps the assignment
    // linear when many locals live at once, and finds the variables of the loop or statement
    // just before, whose blocks are behind.
    let mut occupied: Vec<FxHashSet<usize>> = vec![FxHashSet::default(); count];
    let mut types: Vec<MachineType> = Vec::new();
    let mut recent: FxHashMap<MachineType, Vec<usize>> = FxHashMap::default();
    let mut classes = vec![None; candidates.len()];
    for (local, machine) in candidates.iter().enumerate() {
        let Some(machine) = machine else {
            continue;
        };
        if long_lived[local] {
            if in_memory_when_long_lived[local] {
                continue;
            }
            types.push(*machine);
            classes[local] = Some(types.len() - 1);
            continue;
        }
        let recent = recent.entry(*machine).or_default();
        let free = recent
            .iter()
            .rev()
            .take(REUSE_CANDIDATES)
            .position(|class| {
                blocks[local]
                    .iter()
                    .all(|block| !occupied[*block].contains(class))
            });
        let class = match free {
            Some(position) => recent.remove(recent.len() - 1 - position),
            None => {
                types.push(*machine);
                types.len() - 1
            }
        };
        recent.push(class);
        for block in &blocks[local] {
            occupied[*block].insert(class);
        }
        classes[local] = Some(class);
    }
    Variables { classes, types }
}

/// Notes a write of `place`: a definition of a whole local, or a read of the local whose part
/// it writes, and of the locals its indices read.
fn write(place: &Place, note: &mut impl FnMut(LocalId, bool)) {
    if place.projections.is_empty() {
        note(place.local, true);
    } else {
        place_reads(place, &mut |local| note(local, false));
    }
}

/// Calls `read` with the local `place` reads.
fn place_reads(place: &Place, read: &mut impl FnMut(LocalId)) {
    read(place.local);
}

fn operand_reads(operand: &Operand, read: &mut impl FnMut(LocalId)) {
    if let Some(place) = operand.place() {
        place_reads(place, read);
    }
}

fn rvalue_reads(rvalue: &Rvalue, read: &mut impl FnMut(LocalId)) {
    match rvalue {
        Rvalue::Use(operand)
        | Rvalue::Unary(_, operand)
        | Rvalue::Convert(operand)
        | Rvalue::Box(operand)
        | Rvalue::Unbox(operand)
        | Rvalue::UnboxOrNull(operand)
        | Rvalue::IsType(operand, _)
        | Rvalue::WrapNullable(operand)
        | Rvalue::Subtype(operand)
        | Rvalue::Keep(operand) => operand_reads(operand, read),
        Rvalue::Binary(_, left, right) | Rvalue::Bits(_, left, right) => {
            operand_reads(left, read);
            operand_reads(right, read);
        }
        Rvalue::Aggregate(_, operands) => {
            for operand in operands {
                operand_reads(operand, read);
            }
        }
        Rvalue::Borrow { place, .. }
        | Rvalue::Discriminant(place)
        | Rvalue::Share(place)
        | Rvalue::WeakMake(place)
        | Rvalue::WeakRead(place)
        | Rvalue::ErrorMatches(place, _)
        | Rvalue::ErrorIsFatal(place)
        | Rvalue::TakeNullable(place) => place_reads(place, read),
        Rvalue::TryResult | Rvalue::CaughtError => {}
        Rvalue::Closure { captures, .. } => {
            for place in captures.iter().filter_map(Capture::place) {
                place_reads(place, read);
            }
        }
        Rvalue::Template(_) => {
            for operand in rvalue.template_operands() {
                operand_reads(operand, read);
            }
        }
    }
}
