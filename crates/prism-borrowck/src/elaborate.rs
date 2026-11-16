//! Drop elaboration (D12 of `borrowck-moves`): after a body passes the use check, each drop of
//! its MIR is removed where its value was moved on every path reaching it, kept where the value
//! is present on every path, and otherwise guarded by a drop flag.
//!
//! A drop flag is a `Bool` local of [`LocalKind::DropFlag`], one per local with a guarded drop,
//! without storage markers. It is set at the start of `bb0` (true for an argument or a capture),
//! set after each initialization of its local (for a call's destination, at the start of the
//! call's target, on an edge of its own when the target has other predecessors), and cleared
//! before each move of its local and after each `StorageLive` and `StorageDead` of it: so it is
//! true exactly when the local holds a value. A guarded drop becomes a switch on the flag to a
//! block holding the drop. Drops of a field of a local (the old value of `u.name = v`) and
//! through a dereference (the old referent of `*r = v`) are kept: the use check proved what
//! holds them initialized.

use crate::analyses::{MaybeInitialized, MaybeUninitialized, ReachingUninitializations};
use crate::dataflow::{solve, Analysis, BitSet, Results};
use crate::location::{predecessors, Location};
use crate::move_paths::{Effect, MoveData};
use prism_ast::Span;
use prism_mir::{
    merge_goto_blocks, BasicBlock, BlockId, Body, Constant, LocalDeclaration, LocalId, LocalKind,
    Operand, Place, Rvalue, Statement, StatementKind, Terminator, TerminatorKind,
};
use prism_typed_tree::{ArenaId, Type, TypeTable};
use std::collections::{BTreeMap, HashMap};

/// What elaboration does with one drop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DropAction {
    /// The value is present on every path: the drop always runs.
    Keep,
    /// The value was moved on every path: the drop becomes a jump to its target.
    Remove,
    /// The value is present on some paths: the drop runs when the local's flag is set.
    Guard(LocalId),
}

/// The elaborated copy of `body`, which passed the use check, with the move data and
/// initialization analyses that checked it.
pub(crate) fn elaborate_body(
    body: &Body,
    types: &TypeTable,
    data: &MoveData,
    maybe: &Results<MaybeInitialized>,
    reaching: &Results<ReachingUninitializations>,
) -> Body {
    let actions = classify_drops(body, data, maybe, reaching);
    let mut elaborated = body.clone();
    // The error paths, when errors propagate (D7 and D8 of `error-returns`).
    let errors = prism_mir::error_returns_enabled().then(|| {
        let uninitialized = solve(body, MaybeUninitialized { data });
        crate::cleanup::error_paths(body, types, data, maybe, &uninitialized)
    });
    // One flag per local with a guarded drop or a flagged node on the error paths, in local
    // order.
    let mut flags: BTreeMap<LocalId, LocalId> = BTreeMap::new();
    for action in actions.values() {
        if let DropAction::Guard(local) = action {
            flags.entry(*local).or_insert(LocalId(0));
        }
    }
    if let Some(errors) = &errors {
        for (index, node) in errors.nodes.iter().enumerate() {
            if node.is_some_and(|node| node.flagged) {
                flags.entry(LocalId(index as u32)).or_insert(LocalId(0));
            }
        }
    }
    for (local, flag) in flags.iter_mut() {
        *flag = elaborated.locals.alloc(LocalDeclaration {
            ty: Type::Bool,
            kind: LocalKind::DropFlag,
            mutable: false,
            name: None,
            binding: None,
            parameter_kind: prism_typed_tree::ParameterKind::Plain,
            span: body.locals[*local].span,
            scope_rank: 0,
        });
    }
    // The flag of each guarded local's root path, which is the local's alone.
    let flag_by_path: HashMap<crate::move_paths::MovePathId, LocalId> = flags
        .iter()
        .map(|(local, flag)| (data.root(*local), *flag))
        .collect();
    let flag_of = |path| flag_by_path.get(&path).copied();
    let incoming = predecessors(body);
    // Assignments at the start of each block, and new blocks for split call edges.
    let mut prefixes: Vec<Vec<Statement>> = vec![Vec::new(); body.blocks.len()];
    for (local, flag) in &flags {
        let on_entry = matches!(
            body.locals[*local].kind,
            LocalKind::Argument | LocalKind::Capture
        );
        prefixes[0].push(set_flag(*flag, on_entry, body.span));
    }
    let mut new_blocks: Vec<BasicBlock> = Vec::new();
    // The error blocks come first among the new blocks, so that their numbers are known while
    // the blocks are rebuilt: the entry of each site, by site.
    let mut markers: HashMap<(BlockId, crate::cleanup::SiteKind), BlockId> = HashMap::new();
    if let Some(errors) = &errors {
        let entries = error_blocks(
            body,
            errors,
            &flags,
            body.blocks.len() as u32,
            &mut new_blocks,
        );
        for site in &errors.sites {
            let entry = match site.entry {
                Some(local) => entries[local.index()].expect("a node's block"),
                None => entries[body.locals.len()].expect("the block that returns the error"),
            };
            markers.insert((site.block, site.kind), entry);
        }
    }
    let marker = |block: BlockId, kind: crate::cleanup::SiteKind| markers.get(&(block, kind));
    let mut retargets: HashMap<BlockId, BlockId> = HashMap::new();
    for (block, block_data) in body.blocks.iter() {
        let mut statements = std::mem::take(&mut prefixes[block.index()]);
        // The copy's statements are moved into the rebuilt list, so each is cloned once.
        let copied = std::mem::take(&mut elaborated.blocks[block].statements);
        statements.reserve(copied.len());
        // The error block in effect: an `OnError` is written where it changes.
        let mut in_effect: Option<BlockId> = None;
        let mut mark = |statements: &mut Vec<Statement>, entry: Option<&BlockId>, span| {
            if let Some(entry) = entry {
                if in_effect != Some(*entry) {
                    statements.push(Statement {
                        kind: StatementKind::OnError(*entry),
                        span,
                    });
                    in_effect = Some(*entry);
                }
            }
        };
        // The entry's comes first, before the flags are set: the stack check raises before
        // `bb0` runs (D17 of `error-returns`).
        if block.index() == 0 {
            let mut entry = Vec::new();
            mark(
                &mut entry,
                marker(block, crate::cleanup::SiteKind::Entry),
                body.span,
            );
            statements.splice(0..0, entry);
        }
        for (index, statement) in copied.into_iter().enumerate() {
            let location = Location {
                block,
                statement: index,
            };
            let raises = marker(block, crate::cleanup::SiteKind::Statement(index));
            // A statement that raises leaves what it moves the body's until it has run: the
            // flags of its moves are cleared after it.
            let (before, after) =
                flag_updates(data, location, statement.span, &flag_of, raises.is_some());
            statements.extend(before);
            mark(&mut statements, raises, statement.span);
            statements.push(statement);
            statements.extend(after);
        }
        let terminator = &block_data.terminator;
        let location = Location::terminator(body, block);
        let clears_after = errors.is_some() && crate::cleanup::clears_after(body, block);
        let (before, after) = flag_updates(data, location, terminator.span, &flag_of, clears_after);
        statements.extend(before);
        mark(
            &mut statements,
            marker(block, crate::cleanup::SiteKind::Terminator),
            terminator.span,
        );
        if let Some(error) = marker(block, crate::cleanup::SiteKind::Call) {
            if let TerminatorKind::Call { error: slot, .. } =
                &mut elaborated.blocks[block].terminator.kind
            {
                *slot = Some(*error);
            }
        }
        elaborated.blocks[block].statements = statements;
        if !after.is_empty() {
            // Only a call's destination is initialized by a terminator: its flag is set where
            // the call returns.
            let TerminatorKind::Call {
                target: Some(target),
                ..
            } = terminator.kind
            else {
                panic!("internal error: a terminator without a return initializes a local");
            };
            if incoming[target.index()].len() > 1 {
                let split = BlockId((body.blocks.len() + new_blocks.len()) as u32);
                new_blocks.push(BasicBlock {
                    statements: after,
                    terminator: Terminator {
                        kind: TerminatorKind::Goto(target),
                        span: terminator.span,
                    },
                });
                retargets.insert(block, split);
            } else if target > block {
                // Not rebuilt yet: its prefix is added when it is.
                prefixes[target.index()].extend(after);
            } else {
                elaborated.blocks[target].statements.splice(0..0, after);
            }
        }
    }
    for (block, split) in retargets {
        if let TerminatorKind::Call { target, .. } = &mut elaborated.blocks[block].terminator.kind {
            *target = Some(split);
        }
    }
    for (block, action) in &actions {
        let terminator = elaborated.blocks[*block].terminator.clone();
        let TerminatorKind::Drop { place, target } = &terminator.kind else {
            continue;
        };
        match action {
            DropAction::Keep => {}
            DropAction::Remove => {
                elaborated.blocks[*block].terminator.kind = TerminatorKind::Goto(*target)
            }
            DropAction::Guard(local) => {
                let drop = BlockId((body.blocks.len() + new_blocks.len()) as u32);
                new_blocks.push(BasicBlock {
                    statements: Vec::new(),
                    terminator: Terminator {
                        kind: TerminatorKind::Drop {
                            place: place.clone(),
                            target: *target,
                        },
                        span: terminator.span,
                    },
                });
                elaborated.blocks[*block].terminator.kind = TerminatorKind::SwitchInt {
                    value: Operand::Copy(Place::local(flags[local]), terminator.span),
                    targets: vec![(0, *target)],
                    otherwise: drop,
                };
            }
        }
    }
    for block in new_blocks {
        elaborated.blocks.alloc(block);
    }
    merge_goto_blocks(&mut elaborated);
    elaborated
}

/// The action for each drop of `body`, by block.
fn classify_drops(
    body: &Body,
    data: &MoveData,
    maybe: &Results<MaybeInitialized>,
    reaching: &Results<ReachingUninitializations>,
) -> BTreeMap<BlockId, DropAction> {
    let mut maybe_cursor = maybe.cursor(body);
    let mut reaching_cursor = reaching.cursor(body);
    let mut actions = BTreeMap::new();
    for (block, block_data) in body.blocks.iter() {
        let TerminatorKind::Drop { place, .. } = &block_data.terminator.kind else {
            continue;
        };
        let Some(local) = place.as_local() else {
            actions.insert(block, DropAction::Keep);
            continue;
        };
        let location = Location::terminator(body, block);
        let path = data.root(local);
        let initialized = maybe_cursor.seek(location).contains(path.index());
        let events = reaching
            .analysis
            .reaching(reaching_cursor.seek(location), path);
        if events.iter().any(|event| data.event_path(*event) != path) {
            panic!(
                "internal error: _{} is partly moved where it is dropped in {:?}",
                local.0, body.owner
            );
        }
        let action = if !initialized {
            DropAction::Remove
        } else if events.is_empty() {
            DropAction::Keep
        } else {
            DropAction::Guard(local)
        };
        actions.insert(block, action);
    }
    actions
}

/// Appends the blocks of the error paths of `errors` to `new_blocks`, numbered from `first`
/// plus their count: per node, a drop of its local continuing at its parent's entry, behind a
/// switch on the local's flag when it is flagged, and one block that returns the error. Gives
/// each node's entry block by local, and the returning block's at the index after the locals.
fn error_blocks(
    body: &Body,
    errors: &crate::cleanup::ErrorPaths,
    flags: &BTreeMap<LocalId, LocalId>,
    first: u32,
    new_blocks: &mut Vec<BasicBlock>,
) -> Vec<Option<BlockId>> {
    let count = body.locals.len();
    let mut entries: Vec<Option<BlockId>> = vec![None; count + 1];
    let span = body.span;
    let mut next = first + new_blocks.len() as u32;
    let mut allocate = |block: BasicBlock, new_blocks: &mut Vec<BasicBlock>| {
        new_blocks.push(block);
        let id = BlockId(next);
        next += 1;
        id
    };
    let returning = allocate(
        BasicBlock {
            statements: Vec::new(),
            terminator: Terminator {
                kind: TerminatorKind::ReturnError,
                span,
            },
        },
        new_blocks,
    );
    entries[count] = Some(returning);
    // Parents are older locals, so each parent's entry is made before its children's.
    for (index, node) in errors.nodes.iter().enumerate() {
        let Some(node) = node else {
            continue;
        };
        let local = LocalId(index as u32);
        let parent = match node.parent {
            Some(parent) => entries[parent.index()].expect("a parent's block"),
            None => returning,
        };
        let drop = allocate(
            BasicBlock {
                statements: Vec::new(),
                terminator: Terminator {
                    kind: TerminatorKind::Drop {
                        place: Place::local(local),
                        target: parent,
                    },
                    span: body.locals[local].span,
                },
            },
            new_blocks,
        );
        let entry = if node.flagged {
            let flag = flags[&local];
            allocate(
                BasicBlock {
                    statements: Vec::new(),
                    terminator: Terminator {
                        kind: TerminatorKind::SwitchInt {
                            value: Operand::Copy(Place::local(flag), body.locals[local].span),
                            targets: vec![(0, parent)],
                            otherwise: drop,
                        },
                        span: body.locals[local].span,
                    },
                },
                new_blocks,
            )
        } else {
            drop
        };
        entries[index] = Some(entry);
    }
    entries
}

/// `flag = const value`.
fn set_flag(flag: LocalId, value: bool, span: Span) -> Statement {
    Statement {
        kind: StatementKind::assign(
            Place::local(flag),
            Rvalue::Use(Operand::Constant(Constant::Bool(value))),
        ),
        span,
    }
}

/// The flag assignments before and after `location`: a move clears the moved local's flag
/// before it, or after it when `clear_after` (a raise site that has not consumed what it
/// moves when it raises), an initialization sets it after, and a storage marker clears it
/// after.
fn flag_updates(
    data: &MoveData,
    location: Location,
    span: Span,
    flag_of: &impl Fn(crate::move_paths::MovePathId) -> Option<LocalId>,
    clear_after: bool,
) -> (Vec<Statement>, Vec<Statement>) {
    let (mut before, mut after) = (Vec::new(), Vec::new());
    for effect in data.effects(location) {
        match effect {
            Effect::Use { .. } => {}
            Effect::Move(out) => {
                if let Some(flag) = flag_of(data.moves[*out].path) {
                    if clear_after {
                        after.push(set_flag(flag, false, span));
                    } else {
                        before.push(set_flag(flag, false, span));
                    }
                }
            }
            Effect::Init(init) => {
                if let Some(flag) = flag_of(data.inits[*init].path) {
                    after.push(set_flag(flag, true, span));
                }
            }
            Effect::StorageLive(start) => {
                let local = data.storage_starts[*start].local;
                if let Some(flag) = flag_of(data.root(local)) {
                    after.push(set_flag(flag, false, span));
                }
            }
            Effect::StorageDead(local) => {
                if let Some(flag) = flag_of(data.root(*local)) {
                    after.push(set_flag(flag, false, span));
                }
            }
        }
    }
    (before, after)
}

/// The violations of the drops of an elaborated `body` (D15): see
/// [`crate::verify_elaborated`].
///
/// The check solves, on the elaborated body alone, the states (value of the local's drop flag,
/// what the local holds) that each local may be in at each point. A local holds nothing, a
/// value, or `null`, which owns nothing: a nullable becomes `null` on the edge where a test of
/// its tag finds it so. A drop takes the value, and a switch on a drop flag lets only the
/// states whose flag matches the edge through. Then every drop of a whole local and every use
/// must find something on every path, and no local that needs a drop may lose a value it still
/// holds: by a new assignment, the end of its storage, or, for an argument, the return.
pub(crate) fn verify_body(body: &Body, types: &TypeTable) -> Vec<String> {
    let data = MoveData::gather(body, types);
    // The local each flag guards: a switch on a flag whose `otherwise` target drops the local.
    let mut guards: HashMap<LocalId, LocalId> = HashMap::new();
    let mut guarded_drops: HashMap<BlockId, LocalId> = HashMap::new();
    for (_, block_data) in body.blocks.iter() {
        if let Some((flag, _, otherwise)) = flag_switch(body, &block_data.terminator) {
            if let TerminatorKind::Drop { place, .. } = &body.blocks[otherwise].terminator.kind {
                if let Some(local) = place.as_local() {
                    guards.insert(flag, local);
                    guarded_drops.insert(otherwise, local);
                }
            }
        }
    }
    let analysis = DropStates {
        data: &data,
        body,
        types,
        guards: &guards,
    };
    let results = solve(body, analysis);
    let analysis = &results.analysis;
    let needs_drop = |local: LocalId| prism_mir::needs_drop(&body.locals[local].ty, types);
    let mut cursor = results.cursor(body);
    let mut violations = Vec::new();
    for (block, block_data) in body.blocks.iter() {
        for index in 0..=block_data.statements.len() {
            let location = Location {
                block,
                statement: index,
            };
            let mut state = cursor.seek(location).clone();
            let statement = block_data.statements.get(index);
            let mut check = |state: &BitSet, step: Step| {
                let problem = match step {
                    Step::Use(local)
                        if body.locals[local].kind != LocalKind::DropFlag
                            && may_hold(state, local, Content::Nothing) =>
                    {
                        format!("uses _{}, which may hold no value there", local.0)
                    }
                    Step::Overwrite(local)
                        if needs_drop(local) && may_hold(state, local, Content::Value) =>
                    {
                        format!("assigns _{}, which may still hold a value there", local.0)
                    }
                    Step::StorageDead(local)
                        if needs_drop(local) && may_hold(state, local, Content::Value) =>
                    {
                        format!(
                            "ends the storage of _{}, which may still hold a value there",
                            local.0
                        )
                    }
                    _ => return,
                };
                violations.push(format!("bb{} {}", block.0, problem));
            };
            analysis.apply_location(&mut state, location, statement, &mut check);
            if statement.is_some() {
                continue;
            }
            let state = cursor.seek(location);
            match &block_data.terminator.kind {
                TerminatorKind::Drop { place, .. } => {
                    let Some(local) = place.as_local() else {
                        continue;
                    };
                    // A guarded drop's block is entered only with its flag set.
                    if may_hold(state, local, Content::Nothing) {
                        violations.push(format!(
                            "bb{} drops _{}, which may hold no value there",
                            block.0, local.0
                        ));
                    }
                }
                TerminatorKind::SwitchInt {
                    value: Operand::Copy(place, _),
                    ..
                } => {
                    let Some(local) = place.as_local().and_then(|flag| guards.get(&flag)) else {
                        continue;
                    };
                    let mismatch = state.contains(bit(*local, true, Content::Nothing))
                        || state.contains(bit(*local, false, Content::Value))
                        || state.contains(bit(*local, false, Content::Null));
                    if mismatch {
                        violations.push(format!(
                            "bb{}: the drop flag {} does not mirror whether _{} holds a value",
                            block.0, place.local.0, local.0
                        ));
                    }
                }
                // A call never writes its result over memory that holds a value: a callee that
                // raises leaves it unspecified (D3 of `error-returns`).
                TerminatorKind::Call {
                    destination,
                    error: Some(_),
                    ..
                } => {
                    if let Some(local) = destination.as_local() {
                        if !needs_drop(local)
                            && is_in_memory(&body.locals[local].ty)
                            && may_hold(state, local, Content::Value)
                        {
                            violations.push(format!(
                                "bb{} calls into _{}, which may hold a value there",
                                block.0, local.0
                            ));
                        }
                    }
                }
                TerminatorKind::Return => {
                    for (local, declaration) in body.locals.iter() {
                        if declaration.kind == LocalKind::Argument
                            && needs_drop(local)
                            && may_hold(state, local, Content::Value)
                        {
                            violations.push(format!(
                                "bb{} returns while the argument _{} may still hold a value",
                                block.0, local.0
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    violations.extend(verify_error_paths(body, types, &results));
    violations
}

/// The violations of the error paths of an elaborated `body` (D8 of `error-returns`): every
/// raise site has an error block, every drop on the way finds a value or is under a flag that
/// says so, and where the body returns the error no local that needs a drop may still hold a
/// value. The states where an error arises are those of the normal flow, `results`: before a
/// statement or a terminator that raises, and after a call's moves, without its destination,
/// on its error edge. They are carried through the error blocks to a fixpoint.
fn verify_error_paths(
    body: &Body,
    types: &TypeTable,
    results: &Results<DropStates<'_>>,
) -> Vec<String> {
    let analysis = &results.analysis;
    let has_edges = body.blocks.iter().any(|(_, data)| {
        !data.error_targets().is_empty()
            || matches!(data.terminator.kind, TerminatorKind::ReturnError)
    });
    if !has_edges {
        return Vec::new();
    }
    let mut violations = Vec::new();
    let mut entries: HashMap<BlockId, BitSet> = HashMap::new();
    let join = |entries: &mut HashMap<BlockId, BitSet>, target: BlockId, state: &BitSet| {
        entries
            .entry(target)
            .or_insert_with(|| analysis.bottom())
            .union(state);
    };
    let mut cursor = results.cursor(body);
    // The entry check raises before `bb0` runs, once the drop flags `bb0` sets first hold
    // (D17 of `error-returns`), to the first error block `bb0` names.
    let entry = &body.blocks[BlockId(0)];
    if let Some(target) = entry
        .statements
        .iter()
        .find_map(|statement| match statement.kind {
            StatementKind::OnError(target) => Some(target),
            _ => None,
        })
    {
        // As the backend does: the leading markers, then the flag assignments that follow.
        let is_flag = |statement: &Statement| match &statement.kind {
            StatementKind::Assign(place, _) => place
                .as_local()
                .is_some_and(|local| body.locals[local].kind == LocalKind::DropFlag),
            _ => false,
        };
        let markers = entry
            .statements
            .iter()
            .take_while(|statement| {
                matches!(
                    statement.kind,
                    StatementKind::OnError(_) | StatementKind::StorageLive(_)
                )
            })
            .count();
        let first = markers
            + entry.statements[markers..]
                .iter()
                .take_while(|statement| is_flag(statement))
                .count();
        let state = cursor
            .seek(Location {
                block: BlockId(0),
                statement: first,
            })
            .clone();
        join(&mut entries, target, &state);
    }
    let reached = crate::location::reverse_postorder(body);
    for block in reached {
        let data = &body.blocks[block];
        let mut in_effect: Option<BlockId> = None;
        for (index, statement) in data.statements.iter().enumerate() {
            if let StatementKind::OnError(target) = statement.kind {
                in_effect = Some(target);
                continue;
            }
            if !prism_mir::raise::statement_raises(body, types, statement) {
                continue;
            }
            let location = Location {
                block,
                statement: index,
            };
            match in_effect {
                Some(target) => {
                    let state = cursor.seek(location).clone();
                    join(&mut entries, target, &state);
                }
                None => violations.push(format!(
                    "bb{}[{}] can raise and has no error block",
                    block.0, index
                )),
            }
        }
        let location = Location::terminator(body, block);
        if prism_mir::raise::terminator_raises(&data.terminator) {
            match in_effect {
                Some(target) => {
                    let mut state = cursor.seek(location).clone();
                    // A call with an error edge raises its operands' errors without them.
                    if data.terminator.kind.error_successors().is_some() {
                        apply_moves(analysis, &mut state, location);
                    }
                    join(&mut entries, target, &state);
                }
                None => violations.push(format!(
                    "bb{}[terminator] can raise and has no error block",
                    block.0
                )),
            }
        }
        if let TerminatorKind::Call { callee, error, .. } = &data.terminator.kind {
            match error {
                Some(target) => {
                    let mut state = cursor.seek(location).clone();
                    apply_moves(analysis, &mut state, location);
                    join(&mut entries, *target, &state);
                }
                None if prism_mir::raise::call_has_error_edge(callee) => violations.push(format!(
                    "bb{}: a call that can return an error has no error block",
                    block.0
                )),
                None => {}
            }
        }
    }
    // The error blocks, to a fixpoint: each block's state where it is entered.
    let mut pending: Vec<BlockId> = entries.keys().copied().collect();
    pending.sort_by_key(|block| std::cmp::Reverse(block.0));
    let needs_drop = |local: LocalId| {
        let declaration = &body.locals[local];
        prism_mir::needs_drop(&declaration.ty, types)
            && !matches!(
                declaration.kind,
                LocalKind::Capture | LocalKind::DropFlag | LocalKind::AccessRecord
            )
    };
    let mut reported: std::collections::HashSet<String> = std::collections::HashSet::new();
    while let Some(block) = pending.pop() {
        let data = &body.blocks[block];
        let mut state = entries[&block].clone();
        for index in 0..=data.statements.len() {
            let location = Location {
                block,
                statement: index,
            };
            let statement = data.statements.get(index);
            let mut problems = Vec::new();
            if statement.is_none() {
                match &data.terminator.kind {
                    TerminatorKind::Drop { place, .. } => {
                        if let Some(local) = place.as_local() {
                            if may_hold(&state, local, Content::Nothing) {
                                problems.push(format!(
                                    "bb{} drops _{} on an error path, which may hold no value there",
                                    block.0, local.0
                                ));
                            }
                        }
                    }
                    TerminatorKind::ReturnError => {
                        for (local, _) in body.locals.iter() {
                            if needs_drop(local) && may_hold(&state, local, Content::Value) {
                                problems.push(format!(
                                    "bb{} returns an error while _{} may still hold a value",
                                    block.0, local.0
                                ));
                            }
                        }
                    }
                    _ => {}
                }
            }
            let mut check = |state: &BitSet, step: Step| {
                if let Step::Use(local) = step {
                    if body.locals[local].kind != LocalKind::DropFlag
                        && may_hold(state, local, Content::Nothing)
                    {
                        problems.push(format!(
                            "bb{} uses _{} on an error path, which may hold no value there",
                            block.0, local.0
                        ));
                    }
                }
            };
            analysis.apply_location(&mut state, location, statement, &mut check);
            for problem in problems {
                if reported.insert(problem.clone()) {
                    violations.push(problem);
                }
            }
        }
        for successor in data.terminator.kind.successors() {
            let mut edge = state.clone();
            analysis.apply_edge(&mut edge, block, successor);
            let entry = entries
                .entry(successor)
                .or_insert_with(|| analysis.bottom());
            if entry.union(&edge) {
                pending.push(successor);
            }
        }
    }
    violations
}

/// Whether values of `ty` live in memory in generated code, so that a call writes its result
/// through an address (D10 of `codegen-aggregates`).
fn is_in_memory(ty: &Type) -> bool {
    match ty {
        Type::Struct { .. }
        | Type::Enum { .. }
        | Type::Fn { .. }
        | Type::String
        | Type::List(_) => true,
        Type::Nullable(inner) => !matches!(
            inner.as_ref(),
            Type::Reference { .. } | Type::Heap(_) | Type::Rc(_) | Type::Any
        ),
        _ => false,
    }
}

/// Applies the moves of `location` alone to `state`: what a call's error edge sees, the
/// operands gone and the destination not written.
fn apply_moves(analysis: &DropStates<'_>, state: &mut BitSet, location: Location) {
    for effect in analysis.data.effects(location) {
        if let Effect::Move(out) = effect {
            let local = analysis.local_of(analysis.data.moves[*out].path);
            analysis.update(state, local, |flag, _| (flag, Content::Nothing));
        }
    }
}

/// The flag, the target for a cleared flag and the `otherwise` target of `terminator`, when it
/// is a switch on a drop flag.
fn flag_switch(body: &Body, terminator: &Terminator) -> Option<(LocalId, BlockId, BlockId)> {
    let (flag, unset, otherwise) = zero_switch(terminator)?;
    (body.locals[flag].kind == LocalKind::DropFlag).then_some((flag, unset, otherwise))
}

/// The local, the target for `0` and the `otherwise` target of `terminator`, when it is a
/// switch of a local between `0` and anything else.
fn zero_switch(terminator: &Terminator) -> Option<(LocalId, BlockId, BlockId)> {
    let TerminatorKind::SwitchInt {
        value: Operand::Copy(value, _) | Operand::Move(value, _),
        targets,
        otherwise,
    } = &terminator.kind
    else {
        return None;
    };
    match targets.as_slice() {
        [(0, zero)] if zero != otherwise => Some((value.as_local()?, *zero, *otherwise)),
        _ => None,
    }
}

/// What a local may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Content {
    Nothing,
    Value,
    /// `null`, which owns nothing to drop.
    Null,
}

const CONTENTS: [Content; 3] = [Content::Nothing, Content::Value, Content::Null];

/// The bit of the state (flag value, content) of `local`.
fn bit(local: LocalId, flag: bool, content: Content) -> usize {
    local.index() * 6 + usize::from(flag) * 3 + content as usize
}

/// Whether `local` may hold `content`, whatever its flag.
fn may_hold(state: &BitSet, local: LocalId, content: Content) -> bool {
    [false, true]
        .iter()
        .any(|flag| state.contains(bit(local, *flag, content)))
}

/// One step of a location that the verification checks, before it applies.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// A use of a path of the local.
    Use(LocalId),
    /// A write of a whole new value to the local.
    Overwrite(LocalId),
    StorageDead(LocalId),
}

/// For each local, the states (value of its drop flag, what it holds) that may hold at a point;
/// a local without a flag keeps its flag component false.
struct DropStates<'a> {
    data: &'a MoveData,
    body: &'a Body,
    types: &'a TypeTable,
    /// The local each flag guards.
    guards: &'a HashMap<LocalId, LocalId>,
}

impl DropStates<'_> {
    /// Maps each possible state of `local` through `update`.
    fn update(
        &self,
        state: &mut BitSet,
        local: LocalId,
        update: impl Fn(bool, Content) -> (bool, Content),
    ) {
        let mut next = Vec::new();
        for flag in [false, true] {
            for content in CONTENTS {
                if state.remove(bit(local, flag, content)) {
                    next.push(update(flag, content));
                }
            }
        }
        for (flag, content) in next {
            state.insert(bit(local, flag, content));
        }
    }

    /// The local whose root path or a path below it is `path`.
    fn local_of(&self, path: crate::move_paths::MovePathId) -> LocalId {
        self.data.paths[path].place.local
    }

    /// Applies the effects of `location` (the statement `statement`, or the block's terminator
    /// when it is `None`) in evaluation order, calling `check` with the state before each step
    /// it verifies.
    fn apply_location(
        &self,
        state: &mut BitSet,
        location: Location,
        statement: Option<&Statement>,
        check: &mut impl FnMut(&BitSet, Step),
    ) {
        if let Some(Statement {
            kind: StatementKind::Assign(place, rvalue),
            ..
        }) = statement
        {
            if let (Some(flag), Rvalue::Use(Operand::Constant(Constant::Bool(value)))) =
                (place.as_local(), rvalue.as_ref())
            {
                if let Some(local) = self.guards.get(&flag) {
                    let value = *value;
                    self.update(state, *local, |_, content| (value, content));
                    return;
                }
            }
        }
        for effect in self.data.effects(location) {
            match effect {
                Effect::Use { path, .. } => check(state, Step::Use(self.local_of(*path))),
                Effect::Move(out) => {
                    let local = self.local_of(self.data.moves[*out].path);
                    self.update(state, local, |flag, _| (flag, Content::Nothing));
                }
                Effect::Init(init) => {
                    let path = self.data.inits[*init].path;
                    if self.data.paths[path].parent.is_none() {
                        let local = self.local_of(path);
                        check(state, Step::Overwrite(local));
                        self.update(state, local, |flag, _| (flag, Content::Value));
                    }
                }
                Effect::StorageLive(start) => {
                    let local = self.data.storage_starts[*start].local;
                    self.update(state, local, |flag, _| (flag, Content::Nothing));
                }
                Effect::StorageDead(local) => {
                    check(state, Step::StorageDead(*local));
                    self.update(state, *local, |flag, _| (flag, Content::Nothing));
                }
            }
        }
        if statement.is_none() {
            let terminator = &self.body.blocks[location.block].terminator;
            if let TerminatorKind::Drop { place, .. } = &terminator.kind {
                if let Some(local) = place.as_local() {
                    self.update(state, local, |flag, _| (flag, Content::Nothing));
                }
            }
        }
    }

    /// The nullable local whose tag `block` switches on, as `_t = discriminant _l` followed by a
    /// switch of `_t` between `0` and anything else: the local and the target where it is `null`.
    fn tag_switch(&self, block: BlockId) -> Option<(LocalId, BlockId)> {
        let data = &self.body.blocks[block];
        let (tag, null, _) = zero_switch(&data.terminator)?;
        let StatementKind::Assign(place, rvalue) = &data.statements.last()?.kind else {
            return None;
        };
        let Rvalue::Discriminant(tested) = rvalue.as_ref() else {
            return None;
        };
        let local = tested.as_local()?;
        let nullable = matches!(self.body.locals[local].ty, Type::Nullable(_));
        (place.as_local() == Some(tag) && nullable).then_some((local, null))
    }
}

impl Analysis for DropStates<'_> {
    type Domain = BitSet;

    fn bottom(&self) -> BitSet {
        BitSet::new(self.body.locals.len() * 6)
    }

    fn initialize_boundary(&self, state: &mut BitSet) {
        for (local, declaration) in self.body.locals.iter() {
            let initialized = matches!(declaration.kind, LocalKind::Argument | LocalKind::Capture);
            let content = if initialized {
                Content::Value
            } else {
                Content::Nothing
            };
            state.insert(bit(local, false, content));
        }
    }

    fn apply_statement(&self, state: &mut BitSet, statement: &Statement, location: Location) {
        self.apply_location(state, location, Some(statement), &mut |_, _| {});
    }

    fn apply_terminator(&self, state: &mut BitSet, _: &Terminator, location: Location) {
        self.apply_location(state, location, None, &mut |_, _| {});
    }

    fn has_edge_effects(&self) -> bool {
        true
    }

    /// A switch on a guarding flag lets only the states whose flag matches the edge through,
    /// and a nullable whose tag is `0` holds `null`.
    fn apply_edge(&self, state: &mut BitSet, from: BlockId, to: BlockId) {
        let terminator = &self.body.blocks[from].terminator;
        if let Some((flag, _, otherwise)) = flag_switch(self.body, terminator) {
            if let Some(local) = self.guards.get(&flag) {
                let set = to == otherwise;
                for content in CONTENTS {
                    state.remove(bit(*local, !set, content));
                }
            }
        }
        if let Some((local, null)) = self.tag_switch(from) {
            if to == null && prism_mir::needs_drop(&self.body.locals[local].ty, self.types) {
                self.update(state, local, |flag, content| match content {
                    Content::Value => (flag, Content::Null),
                    other => (flag, other),
                });
            }
        }
    }
}
