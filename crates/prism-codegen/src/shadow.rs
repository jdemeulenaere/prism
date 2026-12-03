//! The plan of a body's shadow frame (D3 to D6 of `error-unwinding`): which locals have a
//! record, of which kind, in which order, and the static table the runtime's walk reads
//! (`prism_runtime::unwind`).
//!
//! A local gets a record when its type has drop glue and it is an owned argument, or a user
//! local, a temporary or the result that crosses a raise site ([`crossing_locals`]): one pass
//! over each straight-line run of blocks (a block and the blocks continued into it, the
//! backend's own Cranelift block), with no dataflow. A record is set when its local is written
//! whole and cleared when the local is moved or dropped: facts each statement states. An access
//! record of the field guard gets a record in a body with a raise site. The table lists the
//! records by descending scope rank, the order a `return` drops the locals (D5).

use crate::error::BackendError;
use crate::glue::Glue;
use crate::unit::UnitContext;
use cranelift_module::{DataDescription, DataId, Linkage, Module};
use prism_mir::{
    BlockId, Body, Callee, LocalId, Operand, Place, Projection, Rvalue, StatementKind,
    TerminatorKind,
};
use prism_runtime::unwind::{ACCESS_RECORD, ADDRESS_RECORD, INLINE_RECORD};
use prism_typed_tree::DeclarationPath;
use prism_typed_tree::TypeTable;

/// How a record holds its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecordKind {
    /// The address of a value in memory.
    Address,
    /// The value itself, a share, a box or a word kept in a register.
    Inline,
    /// The address of an access record of the field guard.
    Access,
}

impl RecordKind {
    fn word(self) -> usize {
        match self {
            RecordKind::Address => ADDRESS_RECORD,
            RecordKind::Inline => INLINE_RECORD,
            RecordKind::Access => ACCESS_RECORD,
        }
    }
}

/// One record of a shadow table: the drop glue of its local's type (none for an access record)
/// and its kind.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TableEntry {
    pub glue: Option<Glue>,
    pub kind: RecordKind,
}

impl<M: Module> UnitContext<'_, M> {
    /// The imported head of the shadow frames.
    pub fn shadow_head(&mut self) -> Result<DataId, BackendError> {
        if let Some(id) = self.shadow_head {
            return Ok(id);
        }
        let id = self.module.declare_data(
            prism_runtime::unwind::SHADOW_HEAD_SYMBOL,
            Linkage::Import,
            true,
            false,
        )?;
        self.shadow_head = Some(id);
        Ok(id)
    }

    /// A new static shadow table, `<unit>#shadow<n>`: the number of records, then each one's
    /// drop glue and kind.
    pub(crate) fn shadow_table(&mut self, entries: &[TableEntry]) -> Result<DataId, BackendError> {
        let name = format!("{}#shadow{}", self.name, self.shadow_tables);
        self.shadow_tables += 1;
        let id = self
            .module
            .declare_data(&name, Linkage::Local, false, false)?;
        let word = self.pointer.bytes() as usize;
        let mut bytes = vec![0u8; word * (1 + 2 * entries.len())];
        bytes[..word].copy_from_slice(&(entries.len() as u64).to_le_bytes()[..word]);
        for (index, entry) in entries.iter().enumerate() {
            let at = word * (2 + 2 * index);
            bytes[at..at + word].copy_from_slice(&(entry.kind.word() as u64).to_le_bytes()[..word]);
        }
        let mut description = DataDescription::new();
        description.define(bytes.into_boxed_slice());
        description.set_align(word as u64);
        for (index, entry) in entries.iter().enumerate() {
            let Some(glue) = entry.glue else { continue };
            let function = match glue {
                Glue::Runtime(name) => self.runtime_function(name)?,
                Glue::Generated(id) => id,
            };
            let reference = self.module.declare_func_in_data(function, &mut description);
            description.write_function_addr((word * (1 + 2 * index)) as u32, reference);
        }
        self.module.define_data(id, &description)?;
        Ok(id)
    }

    /// The drop glue a record of a value of `ty` names, asked once per type and unit: a body
    /// of thousands of temporaries has few types (D3).
    pub(crate) fn record_glue(
        &mut self,
        ty: &prism_typed_tree::Type,
    ) -> Result<Option<Glue>, BackendError> {
        if let Some(glue) = self.record_glue.get(ty) {
            return Ok(*glue);
        }
        let glue = self.glue(crate::glue::GlueKind::Drop, ty)?;
        self.record_glue.insert(ty.clone(), glue);
        Ok(glue)
    }
}

/// The local `place` starts from, when reaching it does not go through a reference: a write or
/// a move of such a place changes what the local's frame holds; one through `Deref` changes
/// another frame's.
pub(crate) fn owned_local(place: &Place) -> Option<LocalId> {
    (!place.projections.contains(&Projection::Deref)).then_some(place.local)
}

/// The places `rvalue` moves out of.
pub(crate) fn moved_places(rvalue: &Rvalue) -> Vec<&Place> {
    let mut operands: Vec<&Operand> = Vec::new();
    match rvalue {
        Rvalue::Use(operand)
        | Rvalue::Unary(_, operand)
        | Rvalue::WrapNullable(operand)
        | Rvalue::Subtype(operand)
        | Rvalue::Box(operand)
        | Rvalue::Unbox(operand)
        | Rvalue::UnboxOrNull(operand)
        | Rvalue::IsType(operand, _)
        | Rvalue::Convert(operand)
        | Rvalue::Keep(operand) => operands.push(operand),
        Rvalue::Binary(_, left, right) | Rvalue::Bits(_, left, right) => {
            operands.push(left);
            operands.push(right);
        }
        Rvalue::Aggregate(_, parts) => operands.extend(parts.iter()),
        Rvalue::Template(_) => operands.extend(rvalue.template_operands()),
        Rvalue::Closure { captures, .. } => {
            for capture in captures {
                if let prism_mir::Capture::Owned(operand) = capture {
                    operands.push(operand);
                }
            }
        }
        Rvalue::Borrow { .. }
        | Rvalue::Discriminant(_)
        | Rvalue::Share(_)
        | Rvalue::WeakMake(_)
        | Rvalue::WeakRead(_)
        | Rvalue::TryResult
        | Rvalue::CaughtError
        | Rvalue::ErrorMatches(..)
        | Rvalue::ErrorIsFatal(_)
        | Rvalue::TakeNullable(_) => {}
    }
    operands
        .into_iter()
        .filter_map(|operand| match operand {
            Operand::Move(place, _) => Some(place),
            _ => None,
        })
        .collect()
}

/// The locals some whole write of which may still hold its value at a raise site (D3): walking
/// each straight-line run of blocks (a block and those continued into it), a local written
/// whole is pending until a whole move or drop of it; a raise site, or the end of the run,
/// while it is pending marks it. Operands an rvalue or a call moves are settled after the
/// evaluation that can raise and before what the callee does, as the lowering clears their
/// records (D4). A local never marked is moved before anything can raise, so it needs no
/// record. `external_raises` says whether an external raises, from the runtime's table.
pub(crate) fn crossing_locals(
    body: &Body,
    types: &TypeTable,
    continued: &[bool],
    counts: &prism_mir::counts::BodyCounts,
    external_raises: &dyn Fn(&DeclarationPath) -> bool,
) -> Vec<bool> {
    let mut crossing = vec![false; body.locals.len()];
    let mut pending = Pending::new(body.locals.len());
    for index in 0..body.blocks.len() {
        if continued[index] {
            continue;
        }
        let mut block = BlockId(index as u32);
        loop {
            let basic = &body.blocks[block];
            for statement in &basic.statements {
                if prism_mir::raise::statement_raises(body, types, statement) {
                    pending.mark(&mut crossing);
                }
                match &statement.kind {
                    StatementKind::Assign(place, rvalue) => {
                        // A share handed on by R3 is lowered as a move: settle the source
                        // local as moved so it is not recorded across later raise sites.
                        if let Rvalue::Share(shared) = &**rvalue {
                            if place
                                .as_local()
                                .is_some_and(|local| counts.is_handed_share(local))
                            {
                                pending.settle(shared);
                            }
                        }
                        for moved in moved_places(rvalue) {
                            pending.settle(moved);
                        }
                        if place.projections.is_empty() {
                            pending.push(place.local);
                        }
                    }
                    StatementKind::Destructure { source, parts, .. } => {
                        pending.remove(*source);
                        for (_, target) in parts {
                            pending.push(*target);
                        }
                    }
                    StatementKind::WriteOut {
                        value: Operand::Move(place, _),
                        ..
                    } => {
                        pending.settle(place);
                    }
                    StatementKind::WriteOut { .. } => {}
                    _ => {}
                }
            }
            let terminator = &basic.terminator;
            // Operands, the callee's place and a built-in's checks raise before anything is
            // moved.
            if prism_mir::raise::terminator_raises(terminator) {
                pending.mark(&mut crossing);
            }
            match &terminator.kind {
                TerminatorKind::Call {
                    callee,
                    arguments,
                    destination,
                    ..
                } => {
                    // The callee owns what the call moves from the call on, but what it is
                    // lent (a Prism parameter or the element of `WordArray.set`/`fill`) or
                    // kept across an internal library call (`MaterializeError`, which keeps
                    // the `RuntimeError` recorded while calling `materializeRuntimeError`):
                    // the caller holds that across the call and releases it after (D4, D6 of
                    // `count-optimizer`).
                    let lends = prism_mir::counts::may_lend_arguments(callee);
                    let keeps_across = matches!(
                        callee,
                        Callee::Builtin(prism_typed_tree::BuiltinFunction::MaterializeError)
                    );
                    for (index, argument) in arguments.iter().enumerate() {
                        if let Operand::Move(place, _) = argument {
                            if !keeps_across
                                && !(lends
                                    && prism_mir::counts::lends_argument(&terminator.kind, index))
                            {
                                pending.settle(place);
                            }
                        }
                    }
                    let raises = match callee {
                        Callee::External(path) => external_raises(path),
                        callee => prism_mir::raise::call_raises(callee),
                    };
                    if raises {
                        pending.mark(&mut crossing);
                    }
                    if lends || keeps_across {
                        for argument in arguments {
                            if let Operand::Move(place, _) = argument {
                                pending.settle(place);
                            }
                        }
                    }
                    if destination.projections.is_empty() {
                        pending.push(destination.local);
                    }
                }
                TerminatorKind::Remembered { destination, .. } => {
                    if destination.projections.is_empty() {
                        pending.push(destination.local);
                    }
                }
                TerminatorKind::Drop { place, .. } => {
                    if !counts.skips_drop(block) {
                        pending.settle(place);
                    }
                }
                // The result is the caller's once the function returns.
                TerminatorKind::Return => pending.remove(LocalId::RETURN),
                _ => {}
            }
            match terminator.kind.successors().as_slice() {
                [next] if continued[next.0 as usize] => block = *next,
                _ => break,
            }
        }
        pending.mark(&mut crossing);
    }
    crossing
}

/// The locals of [`crossing_locals`] written whole and not yet moved or dropped in the current
/// run of blocks, as a list and a flag per local, so that settling one is a constant step
/// rather than a search of the list: a call moving many temporaries settled each by a scan, in
/// time quadratic in its arguments.
struct Pending {
    locals: Vec<LocalId>,
    held: Vec<bool>,
}

impl Pending {
    fn new(count: usize) -> Self {
        Pending {
            locals: Vec::new(),
            held: vec![false; count],
        }
    }

    fn push(&mut self, local: LocalId) {
        if !std::mem::replace(&mut self.held[local.0 as usize], true) {
            self.locals.push(local);
        }
    }

    /// Ends what `local` holds; its entry in the list is skipped when the list is marked.
    fn remove(&mut self, local: LocalId) {
        self.held[local.0 as usize] = false;
    }

    /// Only a move or a drop of the whole local ends what it holds: a part dropped before its
    /// write, or anything reached through it, leaves it holding (the second fault injection
    /// found in the prototype).
    fn settle(&mut self, place: &Place) {
        if place.projections.is_empty() {
            self.remove(place.local);
        }
    }

    /// Marks every local still held as crossing, and empties the list.
    fn mark(&mut self, crossing: &mut [bool]) {
        for local in self.locals.drain(..) {
            if std::mem::replace(&mut self.held[local.0 as usize], false) {
                crossing[local.0 as usize] = true;
            }
        }
    }
}

/// Whether the external `path` raises, as the runtime's table says.
pub fn external_raises(path: &DeclarationPath) -> bool {
    crate::externals::entry_point(&path.name).is_some_and(|entry| entry.raises)
}

/// The locals of `body` that its shadow frame may record, by local index: the owned arguments
/// and the locals that cross a raise site, never a lent one (D7 of `count-optimizer`). What the
/// tests' checker of counted MIR compares the holdings at raise sites with
/// (`prism_mir::counts::verify_counted`); the frame leaves out those without drop glue.
pub fn record_candidates(body: &Body, types: &TypeTable) -> Vec<bool> {
    let counts = prism_mir::counts::BodyCounts::default();
    record_candidates_with_counts(body, types, &counts)
}

/// [`record_candidates`] reading the count pass's decisions in place on a composed body, as
/// `BodyLowering::plan_shadow` does.
pub fn record_candidates_with_counts(
    body: &Body,
    types: &TypeTable,
    counts: &prism_mir::counts::BodyCounts,
) -> Vec<bool> {
    let continued = prism_mir::counts::continued_blocks(body);
    let crossing = crossing_locals(body, types, &continued, counts, &external_raises);
    body.locals
        .iter()
        .map(|(local, declaration)| {
            !(counts.is_lent(local) || body.is_lent(local))
                && match declaration.kind {
                    prism_mir::LocalKind::Argument => true,
                    prism_mir::LocalKind::Return
                    | prism_mir::LocalKind::User
                    | prism_mir::LocalKind::Temporary => crossing[local.0 as usize],
                    _ => false,
                }
        })
        .collect()
}

/// Whether some statement or terminator of `body` can raise, the stack check at its entry
/// left aside.
pub(crate) fn body_raises(
    body: &Body,
    types: &TypeTable,
    external_raises: &dyn Fn(&DeclarationPath) -> bool,
) -> bool {
    body.blocks.iter().any(|(_, block)| {
        block
            .statements
            .iter()
            .any(|statement| prism_mir::raise::statement_raises(body, types, statement))
            || prism_mir::raise::terminator_raises(&block.terminator)
            || match &block.terminator.kind {
                TerminatorKind::Call {
                    callee: Callee::External(path),
                    ..
                } => external_raises(path),
                TerminatorKind::Call { callee, .. } => prism_mir::raise::call_raises(callee),
                _ => false,
            }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner_name(body: &Body) -> String {
        match &body.owner {
            prism_mir::BodyOwner::Function(path) => path.name.clone(),
            _ => String::new(),
        }
    }

    /// The locals of `source`'s body `name` that cross a raise site, by name.
    fn crossing(source: &str, name: &str) -> Vec<String> {
        let file = crate::test_support::lower_source(source);
        let body = file
            .bodies
            .iter()
            .map(|(_, body)| body)
            .find(|body| owner_name(body) == name)
            .expect("the body");
        let continued = prism_mir::counts::continued_blocks(body);
        let counts = prism_mir::counts::BodyCounts::default();
        let crossing = crossing_locals(body, &file.types, &continued, &counts, &|_| false);
        body.locals
            .iter()
            .filter(|(local, _)| crossing[local.0 as usize])
            .map(|(_, declaration)| {
                declaration
                    .name
                    .clone()
                    .unwrap_or_else(|| format!("temporary {}", declaration.ty))
            })
            .collect()
    }

    #[test]
    fn a_value_held_across_a_call_crosses_it() {
        let names = crossing(
            "fun g() {}\nfun f(s: String) { val t = s + \"!\"; g(); println(t) }\n",
            "f",
        );
        assert!(names.contains(&"t".to_string()), "{:?}", names);
    }

    /// A string given to a call is shared and still crosses it (D10 of `strings-as-objects`): a
    /// box is moved.
    #[test]
    fn a_value_moved_into_a_call_does_not_cross_it() {
        let names = crossing(
            "fun take(s: Heap<Int>): Int = 1\nfun f(): Int { val t = Heap(1); return take(t) }\n",
            "f",
        );
        assert!(!names.contains(&"t".to_string()), "{:?}", names);
    }

    #[test]
    fn a_value_beside_a_raising_argument_crosses_it() {
        let names = crossing(
            "fun take(s: String, k: Int): Int = k\nfun f(xs: &List<Int>): Int { val t = \"a\" + \"b\"; return take(t, xs[3]) }\n",
            "f",
        );
        // The argument's temporary holds the string while the element is read.
        assert!(
            names
                .iter()
                .any(|name| name == "t" || name == "temporary String"),
            "{:?}",
            names
        );
    }

    #[test]
    fn a_body_of_arithmetic_on_scalars_does_not_raise_but_division_does() {
        let file = crate::test_support::lower_source(
            "fun half(n: Int): Int = n + 2\nfun third(n: Int): Int = n / 3\n",
        );
        for (_, body) in file.bodies.iter() {
            let raises = body_raises(body, &file.types, &|_| false);
            assert_eq!(raises, owner_name(body) == "third", "{}", owner_name(body));
        }
    }
}
