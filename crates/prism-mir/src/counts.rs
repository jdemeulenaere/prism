//! The count pass (`count-optimizer`): composed MIR to counted MIR, one body at a time, as the
//! backend lowers it (D1). The pass owns every retain and release of a *counted* reference
//! ([`is_counted`]); single-owner values keep what drop elaboration decided.
//!
//! Naive insertion is the reference (D4): with every rule off ([`Mode::naive`]) the pass
//! changes nothing, and each rule it applies is a numbered *removal decision*
//! ([`Decisions`]), so that `PRISM_COUNTS_LIMIT` can apply only the first ones and the fixture
//! harness can bisect a difference down to one decision (D9). [`verify_counted`] is the
//! tests' checker of counted MIR: every owned counted local is released or moved exactly once
//! after each write on every path, every one held across a raise site has a record, and every
//! lent local meets its rule's precondition, re-derived by a second, deliberately simple
//! implementation.

use crate::mir::*;
use crate::raise;
use prism_typed_tree::{BuiltinFunction, DeclarationPath, Type, TypeTable};
use std::borrow::Cow;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// Whether a value of `ty` is one reference the pass counts (D1): a class value or a user's
/// share (`Rc<_>`), a string, an array, a word (`Any`, an interface value, a class's type
/// parameter, a function's bounded one), or the nullable of one. Every other type that needs a
/// drop is single-owner, and the pass never touches its drops.
pub fn is_counted(ty: &Type) -> bool {
    match ty {
        Type::Rc(_) => true,
        Type::Nullable(inner) if matches!(**inner, Type::Rc(_)) => true,
        other => other.is_counted_reference(),
    }
}

/// A removal rule of the pass (D6), by the name `PRISM_COUNTS` gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Rule {
    /// R1: lent arguments and lent locals read from stable places.
    Lent,
    /// R2: a share fused with its release when no code runs between them.
    Fusion,
    /// R2's known immediates: a word made from a small scalar or `null` owns nothing.
    Immediates,
    /// R3: a last use that hands a local on moves it.
    LastUse,
}

impl Rule {
    pub const ALL: [Rule; 4] = [Rule::Lent, Rule::Fusion, Rule::Immediates, Rule::LastUse];

    pub fn name(self) -> &'static str {
        match self {
            Rule::Lent => "lent",
            Rule::Fusion => "fusion",
            Rule::Immediates => "immediates",
            Rule::LastUse => "last-use",
        }
    }

    fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// A fault a debug build can plant in a rule, so that the harness's naming of a wrong removal
/// is itself tested (task 3.4); a release build ignores it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// Fusion ignores calls in its window.
    FusionIgnoresCalls,
}

impl Fault {
    pub fn name(self) -> &'static str {
        match self {
            Fault::FusionIgnoresCalls => "fusion-ignores-calls",
        }
    }
}

/// The counting mode of a run (D9): the rules applied, the number of removal decisions applied
/// before the rest are skipped, and a planted fault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mode {
    rules: u8,
    limit: Option<u64>,
    fault: Option<Fault>,
}

impl Default for Mode {
    fn default() -> Self {
        Mode::all()
    }
}

impl Mode {
    /// Every rule: the default.
    pub fn all() -> Self {
        Mode {
            rules: Rule::ALL.iter().fold(0, |rules, rule| rules | rule.bit()),
            limit: None,
            fault: None,
        }
    }

    /// No rule: naive insertion, the reference (D4).
    pub fn naive() -> Self {
        Mode {
            rules: 0,
            limit: None,
            fault: None,
        }
    }

    /// The mode `PRISM_COUNTS`, `PRISM_COUNTS_LIMIT` and `PRISM_COUNTS_FAULT` select: `all` (or
    /// unset), `naive`, or a comma list of rules removed from `all` (`-fusion,-lent`); a limit
    /// is a number of decisions. A fault is honoured by debug builds only.
    pub fn parse(
        counts: Option<&str>,
        limit: Option<&str>,
        fault: Option<&str>,
    ) -> Result<Mode, String> {
        let mut mode = match counts.map(str::trim) {
            None | Some("") | Some("all") => Mode::all(),
            Some("naive") => Mode::naive(),
            Some(list) => {
                let mut mode = Mode::all();
                for item in list.split(',').map(str::trim) {
                    let rule = item
                        .strip_prefix('-')
                        .and_then(|name| Rule::ALL.into_iter().find(|rule| rule.name() == name))
                        .ok_or_else(|| {
                            format!(
                                "PRISM_COUNTS: `{}` is not `all`, `naive` or a rule to remove (-lent, -fusion, -immediates, -last-use)",
                                item
                            )
                        })?;
                    mode.rules &= !rule.bit();
                }
                mode
            }
        };
        if let Some(limit) = limit.map(str::trim).filter(|limit| !limit.is_empty()) {
            mode.limit = Some(limit.parse::<u64>().map_err(|_| {
                format!(
                    "PRISM_COUNTS_LIMIT: `{}` is not a number of decisions",
                    limit
                )
            })?);
        }
        if let Some(fault) = fault.map(str::trim).filter(|fault| !fault.is_empty()) {
            if fault != Fault::FusionIgnoresCalls.name() {
                return Err(format!(
                    "PRISM_COUNTS_FAULT: `{}` is not a known fault",
                    fault
                ));
            }
            if cfg!(debug_assertions) {
                mode.fault = Some(Fault::FusionIgnoresCalls);
            }
        }
        Ok(mode)
    }

    pub fn enables(&self, rule: Rule) -> bool {
        self.rules & rule.bit() != 0
    }

    pub fn is_naive(&self) -> bool {
        self.rules == 0 || self.limit == Some(0)
    }

    pub fn limit(&self) -> Option<u64> {
        self.limit
    }

    pub fn fault(&self) -> Option<Fault> {
        self.fault
    }

    /// The mode as the build cache's keys hold it: two modes that may give different code
    /// never share a key (the `execution` scenario "A mode does not reuse another mode's code").
    pub fn key(&self) -> String {
        let rules: Vec<&str> = Rule::ALL
            .iter()
            .filter(|rule| self.enables(**rule))
            .map(|rule| rule.name())
            .collect();
        format!(
            "counts[{}]{}{}",
            rules.join(","),
            self.limit
                .map_or_else(String::new, |limit| format!(" limit {}", limit)),
            self.fault
                .map_or_else(String::new, |fault| format!(" fault {}", fault.name()))
        )
    }
}

/// The removal decisions of a run, numbered from 1 in the order the backend lowers units,
/// bodies and statements (D9), and the log `PRISM_COUNTS_LOG` names, one line per decision.
#[derive(Debug, Default)]
pub struct Decisions {
    made: AtomicU64,
    log: Option<Mutex<std::fs::File>>,
}

impl Decisions {
    /// Decisions logged to `log`, appended, when given.
    pub fn new(log: Option<&Path>) -> Self {
        let log = log.and_then(|path| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .ok()
                .map(Mutex::new)
        });
        Decisions {
            made: AtomicU64::new(0),
            log,
        }
    }

    /// The number of decisions made so far.
    pub fn made(&self) -> u64 {
        self.made.load(Ordering::Relaxed)
    }

    /// Numbers the next decision, of `rule`, and says whether `mode` applies it: only while
    /// its number is within the limit. `describe` names the body, the location and the
    /// statement, for the log.
    pub fn decide(&self, mode: &Mode, rule: Rule, describe: impl FnOnce() -> String) -> bool {
        let number = self.made.fetch_add(1, Ordering::Relaxed) + 1;
        let applied = mode.limit.is_none_or(|limit| number <= limit);
        if let Some(log) = &self.log {
            if let Ok(mut file) = log.lock() {
                let _ = writeln!(
                    file,
                    "counts: removal {} ({}) {}",
                    number,
                    rule.name(),
                    describe()
                );
            }
        }
        applied
    }
}

/// The counting mode and decisions of this process, which `prism` sets once from its
/// environment before it compiles anything; [`Mode::all`] when nothing set them (the library's
/// build script, the in-process tests).
struct RunSettings {
    mode: Mode,
    decisions: Decisions,
}

static RUN_SETTINGS: OnceLock<RunSettings> = OnceLock::new();

/// Sets the process's counting mode, and the file its decisions are logged to. Only the first
/// call counts: a run has one mode.
pub fn set_run_mode(mode: Mode, log: Option<PathBuf>) {
    let _ = RUN_SETTINGS.set(RunSettings {
        mode,
        decisions: Decisions::new(log.as_deref()),
    });
}

fn run_settings() -> &'static RunSettings {
    RUN_SETTINGS.get_or_init(|| RunSettings {
        mode: Mode::all(),
        decisions: Decisions::default(),
    })
}

/// The process's counting mode.
pub fn run_mode() -> &'static Mode {
    &run_settings().mode
}

/// The process's removal decisions.
pub fn run_decisions() -> &'static Decisions {
    &run_settings().decisions
}

/// What a built-in does between reading its operands and returning, for the windows of the
/// rules (D6): the classification is a `match` without a wildcard arm, so a new built-in does
/// not compile until it is classified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinEffect {
    /// Runs no code of the program's and releases nothing: not a code point.
    RunsNoCode,
    /// Reads its operands, then may release a reference (and run what that release runs): a
    /// code point, which may still be a fused temporary's last use.
    ReadsThenReleases,
    /// Runs code while its operands are in use, or calls the program: a code point that no
    /// lent operand may reach.
    RunsCode,
}

pub fn builtin_effect(builtin: BuiltinFunction) -> BuiltinEffect {
    use BuiltinEffect::*;
    match builtin {
        // Writes text of a scalar or a borrowed string.
        BuiltinFunction::Print | BuiltinFunction::PrintLine => RunsNoCode,
        BuiltinFunction::RangeContains
        | BuiltinFunction::ConvertNumber
        | BuiltinFunction::ShiftLeft
        | BuiltinFunction::ShiftRight
        | BuiltinFunction::UnsignedShiftRight
        | BuiltinFunction::BitAnd
        | BuiltinFunction::BitOr
        | BuiltinFunction::BitXor
        | BuiltinFunction::BitInvert
        | BuiltinFunction::StringLength
        | BuiltinFunction::StringCharacter => RunsNoCode,
        // Allocations, and moves into or out of a box: nothing is released.
        BuiltinFunction::HeapAllocate
        | BuiltinFunction::RcAllocate
        | BuiltinFunction::Unbox
        | BuiltinFunction::VarargList
        | BuiltinFunction::ObjectAllocate { .. }
        | BuiltinFunction::ArrayNew => RunsNoCode,
        // The built-in list's members that move elements in or out, or only read.
        BuiltinFunction::ListSize
        | BuiltinFunction::ListAdd
        | BuiltinFunction::ListInsert
        | BuiltinFunction::ListRemoveAt
        | BuiltinFunction::ListRemoveLast
        | BuiltinFunction::ListReverse => RunsNoCode,
        // Equality of elements may call an `equals`; `clear` drops every element while it
        // walks the list.
        BuiltinFunction::ListContains
        | BuiltinFunction::ListIndexOf
        | BuiltinFunction::ListClear => RunsCode,
        // Clone glue may run clone hooks; structural equality may call `equals`.
        BuiltinFunction::Clone | BuiltinFunction::StructurallyEqual => RunsCode,
        // The composition's: the compose transform calls the calculation and the content.
        BuiltinFunction::Remember
        | BuiltinFunction::Key
        | BuiltinFunction::KeepForReaders
        | BuiltinFunction::CurrentComposer => RunsCode,
        // An array's `size` and `get` (which retains the element it gives) read; `copyOf`
        // retains what it copies.
        BuiltinFunction::ArraySize | BuiltinFunction::ArrayGet | BuiltinFunction::ArrayCopyOf => {
            RunsNoCode
        }
        // `set` stores the element it consumes, then releases the old word.
        BuiltinFunction::ArraySet => ReadsThenReleases,
        // Release each old element while they still write the array.
        BuiltinFunction::ArrayCopyInto | BuiltinFunction::ArrayFill => RunsCode,
        BuiltinFunction::ArrayListTest
        | BuiltinFunction::ArrayListModifications
        | BuiltinFunction::ArrayListLength
        | BuiltinFunction::ArrayListNext => RunsNoCode,
        BuiltinFunction::EnumName
        | BuiltinFunction::EnumOrdinal
        | BuiltinFunction::EnumHash
        | BuiltinFunction::EnumCompare
        | BuiltinFunction::EnumValueOf => RunsNoCode,
    }
}

/// What a call of `callee` does, as [`builtin_effect`] says for a built-in: every other call
/// (a function, an external, a function value, a default generator, a dispatched member, a
/// composer operation) runs code.
pub fn callee_effect(callee: &Callee) -> BuiltinEffect {
    match callee {
        Callee::Builtin(builtin) => builtin_effect(*builtin),
        Callee::Function(_)
        | Callee::External(_)
        | Callee::Value(..)
        | Callee::Default { .. }
        | Callee::Composer(_)
        | Callee::Dispatched(_) => BuiltinEffect::RunsCode,
    }
}

/// Whether `rvalue` releases a reference: an unbox to a nullable of a moved word, which
/// releases the word when it does not hold the type. No other rvalue releases or calls.
pub fn rvalue_releases(rvalue: &Rvalue) -> bool {
    matches!(rvalue, Rvalue::UnboxOrNull(Operand::Move(..)))
}

/// Whether `terminator` is a code point (D6): a drop, a call of anything but a built-in that
/// runs no code, or a composition's `Remembered` test.
pub fn is_code_point(terminator: &TerminatorKind) -> bool {
    match terminator {
        TerminatorKind::Drop { .. } | TerminatorKind::Remembered { .. } => true,
        TerminatorKind::Call { callee, .. } => callee_effect(callee) != BuiltinEffect::RunsNoCode,
        TerminatorKind::Goto(_)
        | TerminatorKind::SwitchInt { .. }
        | TerminatorKind::Return
        | TerminatorKind::Unreachable => false,
    }
}

/// The blocks of `body` reached from `bb0` that are the only successor of their only
/// predecessor, through a `Goto`, a `Call` that returns or a `Drop`: those the lowering continues
/// into from their predecessor's Cranelift block, and the pass's and the shadow frame's *runs*
/// (a block and the blocks continued into it). Each continued block's chain starts at a block
/// that is not continued, since a cycle of them would be unreachable.
pub fn continued_blocks(body: &Body) -> Vec<bool> {
    let count = body.blocks.len();
    // Every block's predecessors, reached or not, once per edge (D9 of `error-returns`).
    let mut predecessors: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (block, data) in body.blocks.iter() {
        for successor in data.terminator.kind.successors() {
            predecessors[successor.0 as usize].push(block.0 as usize);
        }
    }
    let mut reached = vec![false; count];
    let mut stack = if count == 0 { Vec::new() } else { vec![0usize] };
    while let Some(block) = stack.pop() {
        if reached[block] {
            continue;
        }
        reached[block] = true;
        for successor in body.blocks[BlockId(block as u32)]
            .terminator
            .kind
            .successors()
        {
            stack.push(successor.0 as usize);
        }
    }
    (0..count)
        .map(|block| {
            let [predecessor] = predecessors[block][..] else {
                return false;
            };
            let only_exit = match &body.blocks[BlockId(predecessor as u32)].terminator.kind {
                TerminatorKind::Goto(target)
                | TerminatorKind::Drop { target, .. }
                | TerminatorKind::Call {
                    target: Some(target),
                    ..
                } => target.0 as usize == block,
                _ => false,
            };
            block != 0 && predecessor != block && reached[block] && only_exit
        })
        .collect()
}

/// The runs of `body`: each a block that is not continued, then the blocks continued into it,
/// in order.
pub fn runs(body: &Body) -> Vec<Vec<BlockId>> {
    let continued = continued_blocks(body);
    let mut runs = Vec::new();
    for index in 0..body.blocks.len() {
        if continued[index] {
            continue;
        }
        let mut run = vec![BlockId(index as u32)];
        let mut block = BlockId(index as u32);
        while let [next] = body.blocks[block].terminator.kind.successors().as_slice() {
            if !continued[next.0 as usize] {
                break;
            }
            block = *next;
            run.push(block);
        }
        runs.push(run);
    }
    runs
}

/// Body `id` of `file` through the count pass in `mode`, its removal decisions numbered by
/// `decisions` (D1): the body itself when the pass changes nothing.
pub fn count_body<'a>(
    file: &'a MirFile,
    id: BodyId,
    mode: &Mode,
    decisions: &Decisions,
) -> Cow<'a, Body> {
    let body = &file.bodies[id];
    if mode.is_naive() {
        return Cow::Borrowed(body);
    }
    let _ = decisions;
    Cow::Borrowed(body)
}

/// Every compiled body of `file` (those without type parameters) through the count pass, as a
/// file of counted MIR: what `prism dump-mir --counted` prints and the tests check.
pub fn count_file(file: &MirFile, mode: &Mode, decisions: &Decisions) -> MirFile {
    let mut bodies = file.bodies.clone();
    for (id, body) in file.bodies.iter() {
        if !body.type_parameters.is_empty() {
            continue;
        }
        if let Cow::Owned(counted) = count_body(file, id, mode, decisions) {
            bodies[id] = counted;
        }
    }
    MirFile {
        module: file.module.clone(),
        phase: MirPhase::Counted,
        types: file.types.clone(),
        bodies,
        externals: file.externals.clone(),
    }
}

// The checker of counted MIR (D9), for the tests.

/// What a tracked local may hold at a point: a set of (drop flag value, content) pairs, one
/// bit each, so that a drop guarded by a flag sees only the contents its flag allows. The
/// contents are nothing, a reference, and `null`, which owns nothing to release.
type Holding = u8;
const EMPTY: u8 = 0;
const HELD: u8 = 1;
const NULL: u8 = 2;

const fn content_bit(set: bool, content: u8) -> Holding {
    1 << ((set as u8) * 3 + content)
}

const MAY_BE_EMPTY: Holding = content_bit(false, EMPTY) | content_bit(true, EMPTY);
const MAY_BE_HELD: Holding = content_bit(false, HELD) | content_bit(true, HELD);
const FLAG_UNSET: Holding = 0b000_111;
const FLAG_SET: Holding = 0b111_000;

/// `holding` with every content replaced by `content`, each flag value kept.
fn with_content(holding: Holding, content: u8) -> Holding {
    (if holding & FLAG_UNSET != 0 {
        content_bit(false, content)
    } else {
        0
    }) | (if holding & FLAG_SET != 0 {
        content_bit(true, content)
    } else {
        0
    })
}

fn emptied(holding: Holding) -> Holding {
    with_content(holding, EMPTY)
}

fn filled(holding: Holding) -> Holding {
    with_content(holding, HELD)
}

/// `holding` with its flag set to `set`, each content kept.
fn with_flag(holding: Holding, set: bool) -> Holding {
    let contents = (holding | (holding >> 3)) & 0b111;
    if set {
        contents << 3
    } else {
        contents
    }
}

/// `holding` where the local is known to be `null`: a reference becomes `null`.
fn nulled(holding: Holding) -> Holding {
    let mut result = holding & !MAY_BE_HELD;
    if holding & content_bit(false, HELD) != 0 {
        result |= content_bit(false, NULL);
    }
    if holding & content_bit(true, HELD) != 0 {
        result |= content_bit(true, NULL);
    }
    result
}

/// The checker's view of a body: which locals it tracks, and which drop flag guards which.
struct Checker<'a> {
    file: &'a MirFile,
    body: &'a Body,
    types: &'a TypeTable,
    /// Owned counted locals: the result, arguments, user locals and temporaries of a counted
    /// type that are not lent.
    tracked: Vec<bool>,
    /// The local each drop flag guards.
    guards: Vec<Option<LocalId>>,
    recorded: Option<&'a [bool]>,
    external_raises: &'a dyn Fn(&DeclarationPath) -> bool,
}

/// One way a statement or a terminator touches a local.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Touch {
    /// Read, shared, borrowed, or reached through.
    Use,
    /// Moved out whole.
    Move,
    /// Written whole.
    Write,
    /// Written whole with `null`, which owns nothing.
    WriteNull,
}

fn touch_place(place: &Place, touches: &mut Vec<(LocalId, Touch)>) {
    touches.push((place.local, Touch::Use));
}

fn touch_operand(operand: &Operand, touches: &mut Vec<(LocalId, Touch)>) {
    match operand {
        Operand::Copy(place, _) => touch_place(place, touches),
        // A move through a reference moves nothing of the local's own.
        Operand::Move(place, _) if place.projections.contains(&Projection::Deref) => {
            touch_place(place, touches)
        }
        Operand::Move(place, _) => touches.push((place.local, Touch::Move)),
        Operand::Constant(_) => {}
    }
}

fn touch_rvalue(rvalue: &Rvalue, touches: &mut Vec<(LocalId, Touch)>) {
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
        | Rvalue::Keep(operand) => touch_operand(operand, touches),
        Rvalue::Binary(_, left, right) | Rvalue::Bits(_, left, right) => {
            touch_operand(left, touches);
            touch_operand(right, touches);
        }
        Rvalue::Aggregate(_, parts) => {
            for part in parts {
                touch_operand(part, touches);
            }
        }
        Rvalue::Template(_) => {
            for operand in rvalue.template_operands() {
                touch_operand(operand, touches);
            }
        }
        Rvalue::Closure { captures, .. } => {
            for capture in captures {
                match capture {
                    Capture::Owned(operand) => touch_operand(operand, touches),
                    Capture::Borrowed(place) | Capture::Pointer(place) => {
                        touch_place(place, touches)
                    }
                }
            }
        }
        Rvalue::Borrow { place, .. } | Rvalue::Discriminant(place) | Rvalue::Share(place) => {
            touch_place(place, touches)
        }
    }
}

/// The written place of an assignment or a call: a whole write of a local, or a use of the
/// local the place is reached through.
fn touch_destination(place: &Place, touches: &mut Vec<(LocalId, Touch)>) {
    if place.projections.is_empty() {
        touches.push((place.local, Touch::Write));
    } else {
        touch_place(place, touches);
    }
}

/// How `statement` touches locals, in order: what it reads and moves, then what it writes.
fn statement_touches(statement: &Statement) -> Vec<(LocalId, Touch)> {
    let mut touches = Vec::new();
    match &statement.kind {
        StatementKind::Assign(place, rvalue) => {
            touch_rvalue(rvalue, &mut touches);
            match &**rvalue {
                Rvalue::Use(Operand::Constant(Constant::Null(_)))
                    if place.projections.is_empty() =>
                {
                    touches.push((place.local, Touch::WriteNull))
                }
                _ => touch_destination(place, &mut touches),
            }
        }
        StatementKind::Read(place)
        | StatementKind::KeepShare(place)
        | StatementKind::CheckInitialized { place, .. }
        | StatementKind::BeginAccess { place, .. } => touch_place(place, &mut touches),
        StatementKind::Destructure { source, parts, .. } => {
            touches.push((*source, Touch::Move));
            for (_, part) in parts {
                touches.push((*part, Touch::Write));
            }
        }
        StatementKind::StorageLive(_)
        | StatementKind::StorageDead(_)
        | StatementKind::GroupStart(_)
        | StatementKind::GroupEnd(_)
        | StatementKind::AccessDepth { .. }
        | StatementKind::EndAccesses { .. } => {}
    }
    touches
}

/// How `terminator` touches locals before it transfers control (a drop's release is apart).
fn terminator_touches(terminator: &TerminatorKind) -> Vec<(LocalId, Touch)> {
    let mut touches = Vec::new();
    match terminator {
        TerminatorKind::SwitchInt { value, .. } => touch_operand(value, &mut touches),
        TerminatorKind::Call {
            callee,
            arguments,
            destination,
            ..
        } => {
            if let Callee::Value(place, _) = callee {
                touch_place(place, &mut touches);
            }
            for argument in arguments {
                touch_operand(argument, &mut touches);
            }
            touch_destination(destination, &mut touches);
        }
        TerminatorKind::Remembered {
            composer,
            destination,
            ..
        } => {
            touch_operand(composer, &mut touches);
            touch_destination(destination, &mut touches);
        }
        TerminatorKind::Drop { place, .. } if !place.projections.is_empty() => {
            touch_place(place, &mut touches)
        }
        TerminatorKind::Drop { .. }
        | TerminatorKind::Goto(_)
        | TerminatorKind::Return
        | TerminatorKind::Unreachable => {}
    }
    touches
}

impl Checker<'_> {
    fn name(&self, local: LocalId) -> String {
        match &self.body.locals[local].name {
            Some(name) => format!("_{} ({})", local.0, name),
            None => format!("_{}", local.0),
        }
    }

    fn at_statement(&self, block: BlockId, index: usize, statement: &Statement) -> String {
        format!(
            "bb{}[{}] `{}` at {}:{}",
            block.0,
            index,
            self.file.render_statement(self.body, statement),
            statement.span.line,
            statement.span.column
        )
    }

    fn at_terminator(&self, block: BlockId) -> String {
        let terminator = &self.body.blocks[block].terminator;
        format!(
            "bb{} `{}` at {}:{}",
            block.0,
            self.file.render_terminator(self.body, &terminator.kind),
            terminator.span.line,
            terminator.span.column
        )
    }

    fn initial(&self) -> Vec<Holding> {
        self.body
            .locals
            .iter()
            .map(|(local, declaration)| {
                if !self.tracked[local.0 as usize] {
                    0
                } else if declaration.kind == LocalKind::Argument {
                    MAY_BE_HELD
                } else {
                    MAY_BE_EMPTY
                }
            })
            .collect()
    }

    /// Applies `touches`, reporting a use of a local that may hold nothing, and a whole write
    /// of one that may still hold a reference.
    fn apply(
        &self,
        state: &mut [Holding],
        touches: &[(LocalId, Touch)],
        at: &dyn Fn() -> String,
        report: &mut Option<&mut Vec<String>>,
    ) {
        for (local, touch) in touches {
            let index = local.0 as usize;
            if !self.tracked[index] {
                continue;
            }
            let holding = state[index];
            match touch {
                Touch::Use | Touch::Move => {
                    if holding & MAY_BE_EMPTY != 0 {
                        if let Some(report) = report {
                            report.push(format!(
                                "{}: uses {}, which may hold no reference there (used after its release, or never written)",
                                at(),
                                self.name(*local)
                            ));
                        }
                    }
                    if *touch == Touch::Move {
                        state[index] = emptied(holding);
                    }
                }
                Touch::Write | Touch::WriteNull => {
                    if holding & MAY_BE_HELD != 0 {
                        if let Some(report) = report {
                            report.push(format!(
                                "{}: writes {}, which may still hold a reference there (leaked)",
                                at(),
                                self.name(*local)
                            ));
                        }
                    }
                    state[index] = if *touch == Touch::WriteNull {
                        with_content(holding, NULL)
                    } else {
                        filled(holding)
                    };
                }
            }
        }
    }

    /// Reports every tracked local that may hold a reference at a raise site and has no
    /// record: an error raised there would leak it.
    fn check_raise(&self, state: &[Holding], at: &dyn Fn() -> String, report: &mut Vec<String>) {
        let Some(recorded) = self.recorded else {
            return;
        };
        for (index, holding) in state.iter().enumerate() {
            if self.tracked[index]
                && holding & MAY_BE_HELD != 0
                && !recorded.get(index).copied().unwrap_or(false)
            {
                report.push(format!(
                    "{}: may raise while {} holds a reference it has no record of (leaked by the error)",
                    at(),
                    self.name(LocalId(index as u32))
                ));
            }
        }
    }

    /// The state at the end of `block` from `state` at its start, reporting what goes wrong
    /// inside it when `report` is given.
    fn transfer(
        &self,
        block: BlockId,
        state: &mut [Holding],
        mut report: Option<&mut Vec<String>>,
    ) {
        let data = &self.body.blocks[block];
        for (index, statement) in data.statements.iter().enumerate() {
            let at = || self.at_statement(block, index, statement);
            if let Some(report) = report.as_deref_mut() {
                if raise::statement_raises(self.body, self.types, statement) {
                    self.check_raise(state, &at, report);
                }
            }
            match &statement.kind {
                // A drop flag's constant sets the flag of the local it guards.
                StatementKind::Assign(place, rvalue)
                    if place.projections.is_empty()
                        && self.body.locals[place.local].kind == LocalKind::DropFlag =>
                {
                    if let (Some(guarded), Rvalue::Use(Operand::Constant(constant))) =
                        (self.guards[place.local.0 as usize], &**rvalue)
                    {
                        let set = !matches!(constant, Constant::Bool(false));
                        let index = guarded.0 as usize;
                        state[index] = with_flag(state[index], set);
                    }
                }
                StatementKind::StorageDead(local) | StatementKind::StorageLive(local)
                    if self.tracked[local.0 as usize] =>
                {
                    let index = local.0 as usize;
                    let dead = matches!(statement.kind, StatementKind::StorageDead(_));
                    if dead && state[index] & MAY_BE_HELD != 0 {
                        if let Some(report) = report.as_deref_mut() {
                            report.push(format!(
                                "{}: ends the storage of {}, which may still hold a reference (leaked)",
                                at(),
                                self.name(*local)
                            ));
                        }
                    }
                    state[index] = emptied(state[index]);
                }
                _ => {
                    let touches = statement_touches(statement);
                    self.apply(state, &touches, &at, &mut report);
                }
            }
        }
        let terminator = &data.terminator;
        let at = || self.at_terminator(block);
        if let Some(report) = report.as_deref_mut() {
            if raise::terminator_raises(terminator) {
                self.check_raise(state, &at, report);
            }
        }
        match &terminator.kind {
            TerminatorKind::Drop { place, .. } if place.projections.is_empty() => {
                let index = place.local.0 as usize;
                if self.tracked[index] {
                    if state[index] & MAY_BE_EMPTY != 0 {
                        if let Some(report) = report.as_deref_mut() {
                            report.push(format!(
                                "{}: releases {}, which may hold no reference there (released twice, or never written)",
                                at(),
                                self.name(place.local)
                            ));
                        }
                    }
                    state[index] = emptied(state[index]);
                }
            }
            TerminatorKind::Call {
                callee,
                destination,
                ..
            } => {
                // The arguments are read and moved, the callee runs, then the result is
                // written.
                let touches = terminator_touches(&terminator.kind);
                let (before, write): (Vec<_>, Vec<_>) = touches
                    .into_iter()
                    .partition(|(_, touch)| *touch != Touch::Write);
                self.apply(state, &before, &at, &mut report);
                let raises = match callee {
                    Callee::External(path) => (self.external_raises)(path),
                    callee => raise::call_raises(callee),
                };
                if raises {
                    if let Some(report) = report.as_deref_mut() {
                        self.check_raise(state, &at, report);
                    }
                }
                let _ = destination;
                self.apply(state, &write, &at, &mut report);
            }
            TerminatorKind::Return => {
                if let Some(report) = report.as_deref_mut() {
                    for (index, holding) in state.iter().enumerate() {
                        if index != 0 && self.tracked[index] && holding & MAY_BE_HELD != 0 {
                            report.push(format!(
                                "{}: returns while {} may still hold a reference (leaked)",
                                at(),
                                self.name(LocalId(index as u32))
                            ));
                        }
                    }
                }
            }
            kind => {
                let touches = terminator_touches(kind);
                self.apply(state, &touches, &at, &mut report);
            }
        }
    }

    /// The state along the edge from `block` to `successor`: a switch on a drop flag keeps,
    /// on each edge, only what the flag's value there allows of the local it guards.
    fn edge(&self, block: BlockId, successor: BlockId, state: &mut [Holding]) {
        if let Some((local, null)) = self.tag_switch(block) {
            if null == successor && self.tracked[local.0 as usize] {
                state[local.0 as usize] = nulled(state[local.0 as usize]);
            }
        }
        let TerminatorKind::SwitchInt {
            value: Operand::Copy(flag, _) | Operand::Move(flag, _),
            targets,
            otherwise,
        } = &self.body.blocks[block].terminator.kind
        else {
            return;
        };
        let Some(guarded) = flag
            .as_local()
            .and_then(|flag| self.guards.get(flag.0 as usize).copied().flatten())
        else {
            return;
        };
        let index = guarded.0 as usize;
        let unset = targets
            .iter()
            .any(|(value, target)| *value == 0 && *target == successor);
        let set = *otherwise == successor
            || targets
                .iter()
                .any(|(value, target)| *value != 0 && *target == successor);
        if unset && !set {
            state[index] &= FLAG_UNSET;
        } else if set && !unset {
            state[index] &= FLAG_SET;
        }
    }

    /// A nullable local whose tag `block` switches on, as `_t = discriminant _l` followed by a
    /// switch of `_t` between `0` and anything else: the local and the target where it is
    /// `null`, as drop elaboration reads it.
    fn tag_switch(&self, block: BlockId) -> Option<(LocalId, BlockId)> {
        let data = &self.body.blocks[block];
        let TerminatorKind::SwitchInt {
            value: Operand::Copy(tag, _) | Operand::Move(tag, _),
            targets,
            otherwise,
        } = &data.terminator.kind
        else {
            return None;
        };
        let [(0, null)] = targets.as_slice() else {
            return None;
        };
        if null == otherwise {
            return None;
        }
        let StatementKind::Assign(place, rvalue) = &data.statements.last()?.kind else {
            return None;
        };
        let Rvalue::Discriminant(tested) = rvalue.as_ref() else {
            return None;
        };
        let local = tested.as_local()?;
        (place.as_local() == tag.as_local()
            && matches!(self.body.locals[local].ty, Type::Nullable(_)))
        .then_some((local, *null))
    }
}

/// Checks body `id` of the counted file `file` (D9): on every path each owned counted local
/// (not lent) is released or moved exactly once after each write, never used after its release,
/// never overwritten or left at a return while it holds a reference; each one that may hold a
/// reference at a raise site has a record in `recorded` (by local index, when given); no lent
/// local is released, moved or recorded; and each lent local meets its rule's precondition,
/// checked by [`check_lent`]. Returns one line per violation, each naming the body, the
/// statement and its position.
pub fn verify_counted(
    file: &MirFile,
    id: BodyId,
    recorded: Option<&[bool]>,
    external_raises: &dyn Fn(&DeclarationPath) -> bool,
) -> Vec<String> {
    let body = &file.bodies[id];
    let types = &file.types;
    let tracked: Vec<bool> = body
        .locals
        .iter()
        .map(|(local, declaration)| {
            matches!(
                declaration.kind,
                LocalKind::Return | LocalKind::Argument | LocalKind::User | LocalKind::Temporary
            ) && !body.is_lent(local)
                && is_counted(&declaration.ty)
        })
        .collect();
    let mut guards = vec![None; body.locals.len()];
    for (_, data) in body.blocks.iter() {
        let TerminatorKind::SwitchInt {
            value: Operand::Copy(flag, _) | Operand::Move(flag, _),
            targets,
            otherwise,
        } = &data.terminator.kind
        else {
            continue;
        };
        let Some(flag) = flag.as_local() else {
            continue;
        };
        if body.locals[flag].kind != LocalKind::DropFlag {
            continue;
        }
        if let [(0, _)] = targets.as_slice() {
            if let TerminatorKind::Drop { place, .. } = &body.blocks[*otherwise].terminator.kind {
                if let Some(local) = place.as_local() {
                    guards[flag.0 as usize] = Some(local);
                }
            }
        }
    }
    let checker = Checker {
        file,
        body,
        types,
        tracked,
        guards,
        recorded,
        external_raises,
    };
    let count = body.blocks.len();
    let mut entry: Vec<Option<Vec<Holding>>> = vec![None; count];
    if count > 0 {
        entry[0] = Some(checker.initial());
    }
    // A forward solve to the fixed point; its cost does not matter (tests only).
    let mut work: Vec<BlockId> = vec![BlockId(0)];
    while let Some(block) = work.pop() {
        let Some(mut state) = entry[block.0 as usize].clone() else {
            continue;
        };
        checker.transfer(block, &mut state, None);
        for successor in body.blocks[block].terminator.kind.successors() {
            let mut along = state.clone();
            checker.edge(block, successor, &mut along);
            let slot = &mut entry[successor.0 as usize];
            let changed = match slot {
                None => {
                    *slot = Some(along);
                    true
                }
                Some(existing) => {
                    let mut changed = false;
                    for (old, new) in existing.iter_mut().zip(along) {
                        if *old | new != *old {
                            *old |= new;
                            changed = true;
                        }
                    }
                    changed
                }
            };
            if changed {
                work.push(successor);
            }
        }
    }
    let mut violations = Vec::new();
    for (block, _) in body.blocks.iter() {
        if let Some(mut state) = entry[block.0 as usize].clone() {
            checker.transfer(block, &mut state, Some(&mut violations));
        }
    }
    violations.extend(check_lent(file, body, recorded));
    let name = file.body_name(id);
    violations
        .into_iter()
        .map(|violation| format!("{}: {}", name, violation))
        .collect()
}

/// Every mention of `local` in `body`, in block order, as (block, statement index or the
/// terminator's, whether it moves it whole, whether it writes it whole).
fn mentions(body: &Body, local: LocalId) -> Vec<(BlockId, usize, Touch)> {
    let mut found = Vec::new();
    for (block, data) in body.blocks.iter() {
        for (index, statement) in data.statements.iter().enumerate() {
            for (touched, touch) in statement_touches(statement) {
                if touched == local {
                    found.push((block, index, touch));
                }
            }
        }
        let terminator = &data.terminator.kind;
        let index = data.statements.len();
        if let TerminatorKind::Drop { place, .. } = terminator {
            if place.local == local {
                found.push((block, index, Touch::Move));
            }
        }
        for (touched, touch) in terminator_touches(terminator) {
            if touched == local {
                found.push((block, index, touch));
            }
        }
    }
    found
}

/// The lent locals' rules re-checked by a second, simple implementation (quadratic, for the
/// tests): a lent local is never released, moved or recorded; it is written once, by a copy of
/// a counted place (a fused share, R2); and every mention of it lies in the run of that write,
/// after it, with no code point between the write and its last mention, which alone may be
/// the operand of a built-in that reads its operands before it releases (D6).
fn check_lent(file: &MirFile, body: &Body, recorded: Option<&[bool]>) -> Vec<String> {
    let mut violations = Vec::new();
    let runs = runs(body);
    // The run of each block and its position there.
    let mut run_of = vec![(usize::MAX, 0usize); body.blocks.len()];
    for (run_index, run) in runs.iter().enumerate() {
        for (position, block) in run.iter().enumerate() {
            run_of[block.0 as usize] = (run_index, position);
        }
    }
    for (local, declaration) in body.locals.iter() {
        if !body.is_lent(local) {
            continue;
        }
        let name = match &declaration.name {
            Some(name) => format!("_{} ({})", local.0, name),
            None => format!("_{}", local.0),
        };
        if recorded.is_some_and(|recorded| recorded.get(local.0 as usize).copied().unwrap_or(false))
        {
            violations.push(format!("the lent {} has a record", name));
        }
        if !is_counted(&declaration.ty) {
            violations.push(format!("the lent {} is not of a counted type", name));
        }
        for (block, data) in body.blocks.iter() {
            if let TerminatorKind::Drop { place, .. } = &data.terminator.kind {
                if place.local == local && !place.projections.contains(&Projection::Deref) {
                    violations.push(format!("bb{} releases the lent {}", block.0, name));
                }
            }
        }
        let found = mentions(body, local);
        let writes: Vec<_> = found
            .iter()
            .filter(|(_, _, t)| *t == Touch::Write)
            .collect();
        for (block, index, touch) in &found {
            let is_drop = *index == body.blocks[*block].statements.len()
                && matches!(
                    body.blocks[*block].terminator.kind,
                    TerminatorKind::Drop { .. }
                );
            if *touch == Touch::Move && !is_drop {
                violations.push(format!(
                    "bb{}[{}] moves the lent {} into an owned position",
                    block.0, index, name
                ));
            }
        }
        let [(write_block, write_index, _)] = writes.as_slice() else {
            violations.push(format!(
                "the lent {} is written {} times, not once",
                name,
                writes.len()
            ));
            continue;
        };
        let write = &body.blocks[*write_block].statements[*write_index];
        if !matches!(&write.kind, StatementKind::Assign(_, rvalue)
            if matches!(**rvalue, Rvalue::Use(Operand::Copy(..))))
        {
            violations.push(format!(
                "bb{}[{}] writes the lent {} other than by an uncounted copy",
                write_block.0, write_index, name
            ));
            continue;
        }
        // Each mention in the write's run, after the write.
        let (run_index, write_position) = run_of[write_block.0 as usize];
        let order = |block: BlockId, index: usize| {
            let (run, position) = run_of[block.0 as usize];
            (run, position, index)
        };
        let start = (run_index, write_position, *write_index);
        let mut last = start;
        for (block, index, touch) in &found {
            if *touch == Touch::Write {
                continue;
            }
            let at = order(*block, *index);
            if at.0 != run_index || at <= start {
                violations.push(format!(
                    "bb{}[{}] uses the lent {} outside the run after its copy",
                    block.0, index, name
                ));
            } else if at > last {
                last = at;
            }
        }
        // No code point between the copy and the last use; the last use itself may be the
        // operand of a built-in that reads first.
        let run = &runs[run_index];
        for (position, block) in run.iter().enumerate().skip(write_position) {
            let data = &body.blocks[*block];
            let terminator_at = (run_index, position, data.statements.len());
            if terminator_at >= last {
                if terminator_at == last {
                    if let TerminatorKind::Call { callee, .. } = &data.terminator.kind {
                        if callee_effect(callee) == BuiltinEffect::RunsCode {
                            violations.push(format!(
                                "bb{} lends the lent {} to a call that runs code ({})",
                                block.0,
                                name,
                                file.render_terminator(body, &data.terminator.kind)
                            ));
                        }
                    }
                }
                break;
            }
            for (index, statement) in data.statements.iter().enumerate() {
                let at = (run_index, position, index);
                if at > start && at < last {
                    if let StatementKind::Assign(_, rvalue) = &statement.kind {
                        if rvalue_releases(rvalue) {
                            violations.push(format!(
                                "bb{}[{}] releases while the lent {} is in use",
                                block.0, index, name
                            ));
                        }
                    }
                }
            }
            if is_code_point(&data.terminator.kind) {
                violations.push(format!(
                    "bb{} runs code ({}) while the lent {} is in use",
                    block.0,
                    file.render_terminator(body, &data.terminator.kind),
                    name
                ));
            }
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_parse_and_key_apart() {
        let all = Mode::parse(None, None, None).unwrap();
        assert_eq!(all, Mode::all());
        assert_eq!(
            Mode::parse(Some("naive"), None, None).unwrap(),
            Mode::naive()
        );
        let some = Mode::parse(Some("-fusion, -lent"), None, None).unwrap();
        assert!(!some.enables(Rule::Fusion) && !some.enables(Rule::Lent));
        assert!(some.enables(Rule::Immediates) && some.enables(Rule::LastUse));
        let limited = Mode::parse(None, Some("12"), None).unwrap();
        assert_eq!(limited.limit(), Some(12));
        assert!(Mode::parse(None, Some("0"), None).unwrap().is_naive());
        let keys = [all.key(), Mode::naive().key(), some.key(), limited.key()];
        for (index, key) in keys.iter().enumerate() {
            assert!(!keys[..index].contains(key), "{} repeats", key);
        }
        assert!(Mode::parse(Some("fusion"), None, None).is_err());
        assert!(Mode::parse(Some("-nothing"), None, None).is_err());
        assert!(Mode::parse(None, Some("ten"), None).is_err());
        assert!(Mode::parse(None, None, Some("unknown")).is_err());
        let fault = Mode::parse(None, None, Some("fusion-ignores-calls")).unwrap();
        assert_eq!(
            fault.fault(),
            cfg!(debug_assertions).then_some(Fault::FusionIgnoresCalls)
        );
    }

    #[test]
    fn decisions_apply_within_the_limit_only() {
        let decisions = Decisions::default();
        let mode = Mode::parse(None, Some("2"), None).unwrap();
        let applied: Vec<bool> = (0..4)
            .map(|_| decisions.decide(&mode, Rule::Fusion, String::new))
            .collect();
        assert_eq!(applied, [true, true, false, false]);
        assert_eq!(decisions.made(), 4);
    }

    use crate::dump::tests::{local, small_file, statement, terminator};
    use prism_ast::Span;

    /// `fun f(u: &User): String`, counted by hand: `_2` lent, an uncounted copy of `u.name`,
    /// shared into the result.
    ///
    /// ```text
    /// bb0: storage_live _2; _2 = copy (*_1).0; _0 = share _2; storage_dead _2; return
    /// ```
    fn counted_file() -> MirFile {
        let mut file = small_file();
        file.phase = MirPhase::Counted;
        let body = &mut file.bodies[BodyId(0)];
        body.locals[LocalId(2)] = local(Type::String, LocalKind::Temporary, None);
        let t = LocalId(2);
        let name = Place::local(LocalId(1))
            .project(Projection::Deref)
            .project(Projection::Field(0));
        body.blocks = prism_typed_tree::Arena::new();
        body.blocks.alloc(BasicBlock {
            statements: vec![
                statement(StatementKind::StorageLive(t)),
                statement(StatementKind::Assign(
                    Place::local(t),
                    Box::new(Rvalue::Use(Operand::Copy(name, Span::default()))),
                )),
                statement(StatementKind::Assign(
                    Place::return_place(),
                    Box::new(Rvalue::Share(Place::local(t))),
                )),
                statement(StatementKind::StorageDead(t)),
            ],
            terminator: terminator(TerminatorKind::Return),
        });
        body.lent_locals = vec![false, false, true];
        file
    }

    #[test]
    fn the_validator_accepts_an_uncounted_copy_into_a_lent_local_in_counted_mir_only() {
        let file = counted_file();
        assert_eq!(file.validate(), Vec::<String>::new());
        // Composed MIR copies no counted value.
        let mut composed = counted_file();
        composed.phase = MirPhase::Composed;
        composed.bodies[BodyId(0)].lent_locals.clear();
        let violations = composed.validate().join("\n");
        assert!(
            violations.contains("copies a String, which is not Copy"),
            "{}",
            violations
        );
        // Nor does counted MIR into a local that is not lent.
        let mut owned = counted_file();
        owned.bodies[BodyId(0)].lent_locals.clear();
        let violations = owned.validate().join("\n");
        assert!(
            violations.contains("copies a String, which is not Copy"),
            "{}",
            violations
        );
    }

    #[test]
    fn the_validator_rejects_a_lent_local_released_or_moved() {
        let mut released = counted_file();
        let body = &mut released.bodies[BodyId(0)];
        body.blocks[BlockId(0)].terminator = terminator(TerminatorKind::Drop {
            place: Place::local(LocalId(2)),
            target: BlockId(1),
        });
        body.blocks.alloc(BasicBlock {
            statements: Vec::new(),
            terminator: terminator(TerminatorKind::Return),
        });
        let violations = released.validate().join("\n");
        assert!(
            violations.contains("releases the lent _2"),
            "{}",
            violations
        );
        let mut moved = counted_file();
        moved.bodies[BodyId(0)].blocks[BlockId(0)].statements[2] =
            statement(StatementKind::Assign(
                Place::return_place(),
                Box::new(Rvalue::Use(Operand::Move(
                    Place::local(LocalId(2)),
                    Span::default(),
                ))),
            ));
        let violations = moved.validate().join("\n");
        assert!(violations.contains("moves the lent _2"), "{}", violations);
    }

    #[test]
    fn the_dump_marks_the_phase_and_lent_locals() {
        let dump = counted_file().dump();
        assert!(dump.starts_with("module main\nphase counted\n"), "{}", dump);
        assert!(
            dump.contains("  local _2: String (temporary, lent)"),
            "{}",
            dump
        );
        assert!(dump.contains("_2 = copy (*_1).name"), "{}", dump);
    }

    #[test]
    fn the_checker_accepts_a_lent_copy_and_rejects_its_release() {
        let file = counted_file();
        let none = |_: &DeclarationPath| false;
        assert_eq!(
            verify_counted(&file, BodyId(0), None, &none),
            Vec::<String>::new()
        );
        let mut released = counted_file();
        let body = &mut released.bodies[BodyId(0)];
        body.blocks[BlockId(0)].terminator = terminator(TerminatorKind::Drop {
            place: Place::local(LocalId(2)),
            target: BlockId(1),
        });
        body.blocks.alloc(BasicBlock {
            statements: Vec::new(),
            terminator: terminator(TerminatorKind::Return),
        });
        let violations = verify_counted(&released, BodyId(0), None, &none).join("\n");
        assert!(
            violations.contains("main::f: bb0 releases the lent _2"),
            "{}",
            violations
        );
    }

    #[test]
    fn a_run_continues_only_into_a_block_whose_only_predecessor_it_is() {
        let file = small_file();
        let body = &file.bodies[BodyId(0)];
        let continued = continued_blocks(body);
        assert_eq!(continued, vec![false, true]);
        assert_eq!(runs(body), vec![vec![BlockId(0), BlockId(1)]]);
        // Every block after a run's first has the previous one as its only predecessor.
        for run in runs(body) {
            for pair in run.windows(2) {
                let predecessors: Vec<BlockId> = body
                    .blocks
                    .iter()
                    .filter(|(_, data)| data.terminator.kind.successors().contains(&pair[1]))
                    .map(|(block, _)| block)
                    .collect();
                assert_eq!(predecessors, vec![pair[0]]);
            }
        }
    }

    #[test]
    fn counted_types() {
        let class = Type::Rc(Box::new(Type::Int));
        assert!(is_counted(&class));
        assert!(is_counted(&Type::Nullable(Box::new(class))));
        assert!(is_counted(&Type::String));
        assert!(!is_counted(&Type::Int));
        assert!(!is_counted(&Type::Heap(Box::new(Type::String))));
    }
}
