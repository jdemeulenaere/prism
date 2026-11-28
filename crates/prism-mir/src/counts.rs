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
///
/// A type a call declares for a parameter is read as its body has it: a class type as the
/// share of its contents, an interface type and a class's type parameter as the word they are
/// lowered to (`Type::lowered_classes`), so that a caller and its callee decide alike what is
/// lent (D3).
pub fn is_counted(ty: &Type) -> bool {
    let object = |ty: &Type| {
        matches!(
            ty,
            Type::Rc(_) | Type::Class { .. } | Type::Interface { .. }
        ) || ty.is_class_parameter()
    };
    match ty {
        Type::Nullable(inner) if object(inner) => true,
        other => object(other) || other.is_counted_reference(),
    }
}

/// Whether `callee` is a Prism body, which takes its counted parameters by the fixed
/// conventions (D3): lent, but for what a constructor or an initializer of a class owns. An
/// external, a built-in and a composer operation keep their own conventions, entry by entry:
/// what a call moves to one of them is theirs, except for the array built-ins that take their
/// stored element lent ([`may_lend_arguments`], D6).
pub fn follows_conventions(callee: &Callee) -> bool {
    matches!(
        callee,
        Callee::Function(_) | Callee::Value(..) | Callee::Default { .. } | Callee::Dispatched(_)
    )
}

/// Whether a call of `callee` may lend any of its arguments: Prism bodies (D3) and the array
/// built-ins whose element parameter is lent (`WordArray.set` and `WordArray.fill`, D6).
pub fn may_lend_arguments(callee: &Callee) -> bool {
    follows_conventions(callee)
        || matches!(
            callee,
            Callee::Builtin(BuiltinFunction::ArraySet | BuiltinFunction::ArrayFill)
        )
}

/// Whether a parameter declared `ty` by a callee called with `type_arguments` is of a counted
/// type, as the callee's body, or its instance for those arguments, has it.
fn counted_parameter(ty: &Type, type_arguments: &[Type]) -> bool {
    if type_arguments.is_empty() {
        is_counted(ty)
    } else {
        is_counted(&ty.substitute(type_arguments))
    }
}

/// Whether the call `call` lends its argument `index` (D3, D4, D6): a Prism body's parameter that
/// it does not own, or the element operand of `WordArray.set` (argument 2) and `WordArray.fill`
/// (argument 1), whose type is counted. The caller holds the reference for the whole call, and
/// releases it after the call when it owns it.
pub fn lends_argument(call: &TerminatorKind, index: usize) -> bool {
    let TerminatorKind::Call {
        callee,
        arguments,
        parameters,
        type_arguments,
        owned_parameters,
        ..
    } = call
    else {
        return false;
    };
    let lent_position = match callee {
        callee if follows_conventions(callee) => !owned_parameters.owns(index, arguments.len()),
        Callee::Builtin(BuiltinFunction::ArraySet) => index == 2,
        Callee::Builtin(BuiltinFunction::ArrayFill) => index == 1,
        _ => false,
    };
    lent_position
        && parameters
            .get(index)
            .is_some_and(|ty| counted_parameter(ty, type_arguments))
}

/// Whether argument local `local` of `body` is lent to it (D3): a counted parameter or
/// receiver the body does not own, which it neither releases nor records.
pub fn is_lent_argument(body: &Body, local: LocalId) -> bool {
    let index = local.0 as usize;
    index >= 1
        && index <= body.argument_count
        && !body.owned_arguments.owns(index - 1, body.argument_count)
        && is_counted(&body.locals[local].ty)
}

/// The lent arguments of `body` (D3), marked in `lent`, which is given its length when there
/// is one: in every mode, since a convention is no removal.
fn mark_lent_arguments(body: &Body, lent: &mut Vec<bool>) {
    for index in 1..=body.argument_count {
        if is_lent_argument(body, LocalId(index as u32)) {
            if lent.is_empty() {
                lent.resize(body.locals.len(), false);
            }
            lent[index] = true;
        }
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
        // The library builds a vararg's list, and a spread's copy walks a collection of the
        // program's (D12 of `kotlin-collections`).
        BuiltinFunction::VarargList | BuiltinFunction::VarargSpread => RunsCode,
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
        // `set` reads its operands, retains its lent element after the bounds check, stores it,
        // then releases the old word.
        BuiltinFunction::ArraySet => ReadsThenReleases,
        // Release each old element while they still write the array; `fill` retains its lent
        // element once per filled slot after its range checks.
        BuiltinFunction::ArrayCopyInto | BuiltinFunction::ArrayFill => RunsCode,
        BuiltinFunction::IterationForm
        | BuiltinFunction::ArrayListModifications
        | BuiltinFunction::ArrayListLength
        | BuiltinFunction::ArrayListNext => RunsNoCode,
        // The member of the class the descriptor names, which registers the class's reads.
        BuiltinFunction::IterationList => RunsCode,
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
    // Each block's number of predecessors, once per edge (D9 of `error-returns`), and the last
    // one seen: the only one when there is one. No list per block: this runs for every body the
    // backend lowers, before the pass and the lowering both read it.
    let mut predecessors = vec![0u32; count];
    let mut predecessor = vec![0u32; count];
    for (block, data) in body.blocks.iter() {
        for_each_successor(&data.terminator.kind, |successor| {
            predecessors[successor.0 as usize] += 1;
            predecessor[successor.0 as usize] = block.0;
        });
    }
    let mut reached = vec![false; count];
    let mut stack: Vec<u32> = if count == 0 { Vec::new() } else { vec![0] };
    while let Some(block) = stack.pop() {
        if std::mem::replace(&mut reached[block as usize], true) {
            continue;
        }
        for_each_successor(&body.blocks[BlockId(block)].terminator.kind, |successor| {
            if !reached[successor.0 as usize] {
                stack.push(successor.0);
            }
        });
    }
    (0..count)
        .map(|block| {
            if predecessors[block] != 1 {
                return false;
            }
            let predecessor = predecessor[block];
            let only_exit = match &body.blocks[BlockId(predecessor)].terminator.kind {
                TerminatorKind::Goto(target)
                | TerminatorKind::Drop { target, .. }
                | TerminatorKind::Call {
                    target: Some(target),
                    ..
                } => target.0 as usize == block,
                _ => false,
            };
            block != 0 && predecessor as usize != block && reached[block] && only_exit
        })
        .collect()
}

/// Calls `visit` with each block `terminator` may jump to, in the order of
/// [`TerminatorKind::successors`], without a list.
fn for_each_successor(terminator: &TerminatorKind, mut visit: impl FnMut(BlockId)) {
    match terminator {
        TerminatorKind::Goto(target) | TerminatorKind::Drop { target, .. } => visit(*target),
        TerminatorKind::SwitchInt {
            targets, otherwise, ..
        } => {
            for (_, target) in targets {
                visit(*target);
            }
            visit(*otherwise);
        }
        TerminatorKind::Call { target, .. } => {
            if let Some(target) = target {
                visit(*target);
            }
        }
        TerminatorKind::Remembered { found, missing, .. } => {
            visit(*found);
            visit(*missing);
        }
        TerminatorKind::Return | TerminatorKind::Unreachable => {}
    }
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

/// What the count pass decides for one body (D2 and R3 of `count-optimizer`), read in place by
/// the lowering and the shadow plan without copying the body.
///
/// Each table is empty when no decision of its kind was made for the body, so checking it costs
/// one branch on bodies where the rule did not fire.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BodyCounts {
    /// Locals that hold a reference without a count (D2): lent arguments, fused temporaries,
    /// lent arguments and locals from stable places, and known immediates.
    pub lent: Vec<bool>,
    /// Temporaries (each written once in the body) whose `Rvalue::Share` of a whole local is
    /// lowered as a move (R3, last-use moves).
    pub handed_shares: Vec<bool>,
    /// Blocks whose `TerminatorKind::Drop` is paired with a last-use move and lowered as a
    /// `Goto` (R3).
    pub skipped_drops: Vec<bool>,
}

impl BodyCounts {
    /// Whether `local` is lent by the pass's decisions.
    #[inline]
    pub fn is_lent(&self, local: LocalId) -> bool {
        self.lent.get(local.0 as usize).copied().unwrap_or(false)
    }

    /// Whether the single share writing `local` is handed on as a move (R3).
    #[inline]
    pub fn is_handed_share(&self, local: LocalId) -> bool {
        self.handed_shares
            .get(local.0 as usize)
            .copied()
            .unwrap_or(false)
    }

    /// Whether `block`'s `Drop` terminator is paired with a last-use move and skipped (R3).
    #[inline]
    pub fn skips_drop(&self, block: BlockId) -> bool {
        self.skipped_drops
            .get(block.0 as usize)
            .copied()
            .unwrap_or(false)
    }
}

/// The lent locals the pass makes of body `id` of `file`, by local index, empty when it makes
/// none: what the backend lowers a composed body with, reading a share into a lent local as an
/// uncounted copy and a drop of one as nothing, which is the counted body [`count_body`] writes
/// out without copying it.
pub fn lent_locals(file: &MirFile, id: BodyId, mode: &Mode, decisions: &Decisions) -> Vec<bool> {
    let continued = continued_blocks(&file.bodies[id]);
    body_counts_in(file, id, &continued, mode, decisions).lent
}

/// The pass's decisions for body `id` of `file` with the body's runs given (`continued_blocks`),
/// which the backend computes once for the pass and the lowering: the lent set and R3's
/// last-use moves, both read in place without copying the body (task 7.8 of `count-optimizer`).
pub fn body_counts_in(
    file: &MirFile,
    id: BodyId,
    continued: &[bool],
    mode: &Mode,
    decisions: &Decisions,
) -> BodyCounts {
    let body = &file.bodies[id];
    let mut lent = Vec::new();
    mark_lent_arguments(body, &mut lent);
    if mode.is_naive() {
        return BodyCounts {
            lent,
            handed_shares: Vec::new(),
            skipped_drops: Vec::new(),
        };
    }
    let lending = may_lend(body, mode);
    let Some(scan) = scan(body, lending) else {
        return BodyCounts {
            lent,
            handed_shares: Vec::new(),
            skipped_drops: Vec::new(),
        };
    };
    let fused = fuse(file, id, body, continued, mode, decisions, &scan);
    let lendings = if lending {
        lend(file, id, body, continued, mode, decisions, &scan, &fused)
    } else {
        Vec::new()
    };
    if !(fused.is_empty() && lendings.is_empty()) {
        if lent.is_empty() {
            lent.resize(body.locals.len(), false);
        }
        for fusion in fused {
            lent[fusion.local.0 as usize] = true;
        }
        for lending in lendings {
            lent[lending.local.0 as usize] = true;
        }
    }
    let (handed_shares, skipped_drops) = if may_hand_on(mode, &scan, &lent) {
        let handed = hand_on(file, id, body, continued, mode, decisions, &scan, &lent);
        if handed.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            let mut shares = vec![false; body.locals.len()];
            let mut drops = vec![false; body.blocks.len()];
            for hand_on in handed {
                debug_assert_eq!(scan.writes[hand_on.target.0 as usize], 1);
                debug_assert!(!lent
                    .get(hand_on.target.0 as usize)
                    .copied()
                    .unwrap_or(false));
                shares[hand_on.target.0 as usize] = true;
                drops[hand_on.drop.0 as usize] = true;
            }
            (shares, drops)
        }
    } else {
        (Vec::new(), Vec::new())
    };
    BodyCounts {
        lent,
        handed_shares,
        skipped_drops,
    }
}

/// R3's decisions written into `body`: each share a move of the local it shares, each drop of
/// that local a goto. Used by [`count_body`] for `prism dump-mir --counted` and the checker;
/// the backend reads [`BodyCounts`] in place without copying the body.
fn apply_hand_ons(body: &mut Body, handed: &[HandOn]) {
    for hand_on in handed {
        let (block, index) = hand_on.share;
        let statement = &mut body.blocks[block].statements[index];
        let span = statement.span;
        if let StatementKind::Assign(_, rvalue) = &mut statement.kind {
            if let Rvalue::Share(place) = &**rvalue {
                **rvalue = Rvalue::Use(Operand::Move(place.clone(), span));
            }
        }
        let terminator = &mut body.blocks[hand_on.drop].terminator;
        if let TerminatorKind::Drop { target, .. } = terminator.kind {
            terminator.kind = TerminatorKind::Goto(target);
        }
    }
}

pub fn count_body<'a>(
    file: &'a MirFile,
    id: BodyId,
    mode: &Mode,
    decisions: &Decisions,
) -> Cow<'a, Body> {
    let body = &file.bodies[id];
    let lending = may_lend(body, mode);
    let mut handed = Vec::new();
    let (fused, lendings) = match scan(body, lending) {
        Some(scan) if !mode.is_naive() => {
            let continued = continued_blocks(body);
            let fused = fuse(file, id, body, &continued, mode, decisions, &scan);
            let lendings = if lending {
                lend(file, id, body, &continued, mode, decisions, &scan, &fused)
            } else {
                Vec::new()
            };
            if mode.enables(Rule::LastUse) && !scan.whole_shares.is_empty() {
                let mut lent = Vec::new();
                mark_lent_arguments(body, &mut lent);
                lent.resize(body.locals.len(), false);
                for local in fused
                    .iter()
                    .map(|fusion| fusion.local)
                    .chain(lendings.iter().map(|lending| lending.local))
                {
                    lent[local.0 as usize] = true;
                }
                if may_hand_on(mode, &scan, &lent) {
                    handed = hand_on(file, id, body, &continued, mode, decisions, &scan, &lent);
                }
            }
            (fused, lendings)
        }
        _ => (Vec::new(), Vec::new()),
    };
    let mut lent = Vec::new();
    mark_lent_arguments(body, &mut lent);
    if fused.is_empty()
        && lendings.is_empty()
        && handed.is_empty()
        && lent.is_empty()
        && !lends_some_argument(body)
    {
        return Cow::Borrowed(body);
    }
    let mut counted = body.clone();
    lent.resize(counted.locals.len(), false);
    counted.lent_locals = lent;
    // The removals first, at the positions their walks saw: the conventions insert statements
    // and blocks.
    let uncounted = |counted: &mut Body, (block, index): (BlockId, usize)| {
        let statement = &mut counted.blocks[block].statements[index];
        let span = statement.span;
        if let StatementKind::Assign(_, rvalue) = &mut statement.kind {
            match &**rvalue {
                Rvalue::Share(place) => {
                    **rvalue = Rvalue::Use(Operand::Copy(place.clone(), span));
                }
                // A lent temporary handed to another (a receiver's upcast, a counted value boxed
                // into a word, or a nullable wrap), or a lent argument bound to a `val` local.
                Rvalue::Use(Operand::Move(place, read)) => {
                    **rvalue = Rvalue::Use(Operand::Copy(place.clone(), *read));
                }
                Rvalue::Subtype(Operand::Move(place, read)) => {
                    **rvalue = Rvalue::Subtype(Operand::Copy(place.clone(), *read));
                }
                Rvalue::Box(Operand::Move(place, read)) => {
                    **rvalue = Rvalue::Box(Operand::Copy(place.clone(), *read));
                }
                Rvalue::WrapNullable(Operand::Move(place, read)) => {
                    **rvalue = Rvalue::WrapNullable(Operand::Copy(place.clone(), *read));
                }
                _ => {}
            }
        }
    };
    for fusion in fused {
        counted.lent_locals[fusion.local.0 as usize] = true;
        if let Some(share) = fusion.share {
            uncounted(&mut counted, share);
        }
        let terminator = &mut counted.blocks[fusion.drop].terminator;
        if let TerminatorKind::Drop { target, .. } = terminator.kind {
            terminator.kind = TerminatorKind::Goto(target);
        }
    }
    for lending in lendings {
        counted.lent_locals[lending.local.0 as usize] = true;
        if let Some(write) = lending.write {
            uncounted(&mut counted, write);
        }
    }
    apply_hand_ons(&mut counted, &handed);
    apply_conventions(&mut counted, &file.types);
    Cow::Owned(counted)
}

/// What one pre-scan of a body says of each of its locals, which the removals read (D1): the
/// walks then decide by comparisons, and no rule scans the body again.
struct Scan {
    /// The mentions of each local, a whole drop of it included. The counters are 32 bits wide:
    /// the tables of a body of thousands of locals are read at every statement of the walks,
    /// and their size is what the walks cost in time.
    total: Vec<u32>,
    /// Its whole writes.
    writes: Vec<u32>,
    /// The moves out of it, whole or in part; a drop is none.
    moves: Vec<u32>,
    /// Whether it is exposed (D5): the body takes `&mut` of a place rooted at it, or a closure
    /// captures it by borrow or by pointer.
    exposed: Vec<bool>,
    /// Whether some statement or call could open a window of R2: a share, a box, an element.
    opens: bool,
    /// Whether some statement shares a place or moves a lent argument into a binding.
    shares: bool,
    /// Whether some statement boxes a value into a word (`Rule::Immediates` in `lend`).
    boxes: bool,
    /// `(target, source)` pairs of `target = share source` where `target` is a temporary and
    /// `source` is a whole counted `User` or `Temporary` local: the only statements R3 can hand
    /// on.
    whole_shares: Vec<(LocalId, LocalId)>,
}

/// The pre-scan of `body`, or none when it holds no counted local a rule could make lent,
/// which most bodies do not. The moves and the exposed locals, which R1 alone reads, are
/// tallied only when `lending`: their tables are not made for a body R1 does not walk.
fn scan(body: &Body, lending: bool) -> Option<Scan> {
    if !body.locals.iter().any(|(_, declaration)| {
        matches!(declaration.kind, LocalKind::Temporary | LocalKind::User)
            && is_counted(&declaration.ty)
    }) {
        return None;
    }
    let count = body.locals.len();
    let mut scan = Scan {
        total: vec![0; count],
        writes: vec![0; count],
        moves: vec![0; if lending { count } else { 0 }],
        exposed: vec![false; if lending { count } else { 0 }],
        opens: false,
        shares: false,
        boxes: false,
        whole_shares: Vec::new(),
    };
    let mut buffer: Vec<(LocalId, Touch)> = Vec::new();
    let tally = |scan: &mut Scan, touches: &[(LocalId, Touch)]| {
        for (local, touch) in touches {
            let index = local.0 as usize;
            scan.total[index] += 1;
            match touch {
                Touch::Write | Touch::WriteNull => scan.writes[index] += 1,
                Touch::Move if lending => scan.moves[index] += 1,
                Touch::Move | Touch::Use => {}
            }
        }
    };
    for (_, data) in body.blocks.iter() {
        for statement in &data.statements {
            statement_touches_into(statement, &mut buffer);
            tally(&mut scan, &buffer);
            if let StatementKind::Assign(place, rvalue) = &statement.kind {
                match &**rvalue {
                    Rvalue::Share(of) => {
                        scan.shares = true;
                        scan.opens = true;
                        if of.projections.is_empty() {
                            if let Some(target) = place.as_local() {
                                let source = &body.locals[of.local];
                                if body.locals[target].kind == LocalKind::Temporary
                                    && matches!(source.kind, LocalKind::User | LocalKind::Temporary)
                                    && is_counted(&source.ty)
                                {
                                    scan.whole_shares.push((target, of.local));
                                }
                            }
                        }
                    }
                    Rvalue::Use(Operand::Move(of, _)) | Rvalue::Subtype(Operand::Move(of, _))
                        if lending
                            && !of.projections.contains(&Projection::Deref)
                            && is_lent_argument(body, of.local) =>
                    {
                        scan.shares = true;
                    }
                    Rvalue::Box(_) => {
                        scan.opens = true;
                        scan.boxes = true;
                    }
                    Rvalue::Borrow {
                        mutable: true,
                        place,
                        ..
                    } if lending => scan.exposed[place.local.0 as usize] = true,
                    Rvalue::Closure { captures, .. } if lending => {
                        for capture in captures {
                            if let Capture::Borrowed(place) | Capture::Pointer(place) = capture {
                                scan.exposed[place.local.0 as usize] = true;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        terminator_touches_into(&data.terminator.kind, &mut buffer);
        tally(&mut scan, &buffer);
        match &data.terminator.kind {
            // A whole drop is a mention, and no move.
            TerminatorKind::Drop { place, .. } if place.projections.is_empty() => {
                scan.total[place.local.0 as usize] += 1;
            }
            TerminatorKind::Call {
                callee: Callee::Builtin(builtin),
                ..
            } if shares_out_an_element(*builtin) => scan.opens = true,
            _ => {}
        }
    }
    Some(scan)
}

/// A decided lending (R1 of D6): the local made lent, and the statement that writes it, a
/// share or a move of another lent temporary, turned into an uncounted copy; none for a word
/// made from a known immediate, which is written as it was.
struct Lending {
    local: LocalId,
    write: Option<(BlockId, usize)>,
}

/// Whether the projections of `place` keep what its root holds reachable and unchanged
/// whatever code runs (D5): the contents of a class's object, a `val` field, a nullable's
/// payload, an enum's payload. A `var` field, an element, the referent of a reference or of a
/// box are not: anyone holding the object may write them. Nor are the contents of a user's
/// `Rc<S>`, which a `&mut` to them can replace whole, `val` fields included; no source can
/// write the contents of a class's object whole.
fn stable_projections(body: &Body, types: &TypeTable, place: &Place) -> bool {
    // The types along the path are read in place: a class's contents and their fields have
    // no type arguments to substitute, so the common path clones no type. A generic struct
    // held inline takes the general walk.
    let mut ty = &body.locals[place.local].ty;
    for projection in &place.projections {
        ty = match (projection, ty) {
            (Projection::Deref, Type::Rc(contents)) if types.is_class_contents(contents) => {
                contents
            }
            (Projection::Field(index), Type::Struct { id, arguments }) if arguments.is_empty() => {
                match types
                    .struct_fields(id)
                    .and_then(|fields| fields.get(*index))
                {
                    Some((_, false, field)) => field,
                    _ => return false,
                }
            }
            (Projection::Payload, Type::Nullable(inner)) => inner,
            (Projection::Field(_), Type::Struct { .. })
            | (Projection::VariantField { .. }, Type::Enum { .. }) => {
                return stable_projections_of_any(body, types, place);
            }
            _ => return false,
        };
    }
    true
}

/// [`stable_projections`] for a path through a generic struct or an enum's payload, whose
/// types are substituted as the path is walked.
fn stable_projections_of_any(body: &Body, types: &TypeTable, place: &Place) -> bool {
    let mut ty = body.locals[place.local].ty.clone();
    for projection in &place.projections {
        let stable = match (projection, &ty) {
            (Projection::Deref, Type::Rc(contents)) => types.is_class_contents(contents),
            (Projection::Field(index), Type::Struct { id, .. }) => types
                .struct_fields(id)
                .and_then(|fields| fields.get(*index))
                .is_some_and(|(_, is_var, _)| !*is_var),
            (Projection::Payload, Type::Nullable(_)) => true,
            (Projection::VariantField { .. }, Type::Enum { .. }) => true,
            _ => false,
        };
        if !stable {
            return false;
        }
        match crate::types::projection_type(&ty, *projection, types) {
            Some(next) => ty = next,
            None => return false,
        }
    }
    true
}

/// Whether `local` is a root that lives, unchanged, for the whole body (D5, (a) and (b)): a
/// lent argument never written or exposed (even if composed MIR moves it, e.g. a generic
/// override's prologue binding it to a `val`), or an owned capture the body never writes, moves
/// or exposes.
fn lives_for_the_body(
    body: &Body,
    local: LocalId,
    writes: &[u32],
    moves: &[u32],
    exposed: &[bool],
) -> bool {
    let index = local.0 as usize;
    if writes[index] != 0 || exposed[index] {
        return false;
    }
    if is_lent_argument(body, local) {
        return true;
    }
    if moves[index] != 0 {
        return false;
    }
    let first_capture = body.argument_count + 1;
    index >= first_capture
        && index < first_capture + body.capture_count
        && body.capture_modes.get(index - first_capture) == Some(&CaptureMode::Owned)
}

/// Whether R1 could lend something in `body`: a call moves a counted temporary for a
/// parameter it lends (a), or the body has a counted binding and a root that lives for the
/// whole of it (b). The terminators and the locals say so, before any statement is read: a
/// body that fails this gate is neither walked for R1 nor scanned for what only R1 reads.
fn may_lend(body: &Body, mode: &Mode) -> bool {
    if !mode.enables(Rule::Lent) && !mode.enables(Rule::Immediates) {
        return false;
    }
    let lends = body
        .blocks
        .iter()
        .any(|(_, data)| match &data.terminator.kind {
            call @ TerminatorKind::Call {
                callee, arguments, ..
            } if may_lend_arguments(callee) => {
                arguments.iter().enumerate().any(|(position, argument)| {
                    matches!(argument, Operand::Move(place, _)
                    if place.projections.is_empty()
                        && body.locals[place.local].kind == LocalKind::Temporary)
                        && lends_argument(call, position)
                })
            }
            _ => false,
        });
    let binds = mode.enables(Rule::Lent)
        && (body.capture_count > 0
            || (1..=body.argument_count)
                .any(|index| is_lent_argument(body, LocalId(index as u32))))
        && body.locals.iter().any(|(_, declaration)| {
            declaration.kind == LocalKind::User && is_counted(&declaration.ty)
        });
    lends || binds
}

/// R1 of D6, lent arguments and lent locals from stable places (D5), in one pre-scan of the
/// body and one walk of each run:
///
/// - (a) a temporary `t = share P` whose only use is as an argument a call of the same run
///   lends, `P` being stable at the call, is an uncounted copy: the caller holds no count of
///   its own for the call, and releases nothing after it;
/// - (b) a local `x = share P` written once and never moved, `P` being rooted at a lent
///   argument or an owned capture, which live for the whole body, is an uncounted copy that
///   is never dropped.
///
/// A root that is a local of the body is stable from the read to the call when it is not
/// exposed (no `&mut` of a place rooted at it, no capture of it by borrow or by pointer) and
/// nothing between them, nor another argument of the call, writes it whole or in part, moves
/// it, drops it or takes it apart. Positions are counted along the walk, so each test is a
/// comparison: the walk is linear in the body's statements.
#[allow(clippy::too_many_arguments)]
fn lend(
    file: &MirFile,
    id: BodyId,
    body: &Body,
    continued: &[bool],
    mode: &Mode,
    decisions: &Decisions,
    scan: &Scan,
    fused: &[Fusion],
) -> Vec<Lending> {
    let types = &file.types;
    let count = body.locals.len();
    let allow_lent = mode.enables(Rule::Lent);
    let allow_immediates = mode.enables(Rule::Immediates);
    if !(allow_lent && scan.shares) && !(allow_immediates && scan.boxes) {
        return Vec::new();
    }
    let (total, writes, moves, exposed) = (&scan.total, &scan.writes, &scan.moves, &scan.exposed);
    let mut buffer: Vec<(LocalId, Touch)> = Vec::new();
    let mut is_fused = vec![false; count];
    for fusion in fused {
        is_fused[fusion.local.0 as usize] = true;
    }
    let mut lendings = Vec::new();
    // The position of the last change of each local (a write whole or in part, a move, a drop,
    // a destructuring), along the walk; and each candidate temporary's share.
    let mut changed = vec![0u32; count];
    let mut shared: Vec<Option<(u32, BlockId, usize)>> = vec![None; count];
    // A candidate temporary moved whole into another one (a receiver's upcast): the temporary
    // it came from and the statement of the move. The newer one stands for the share.
    let mut handed: Vec<Option<(LocalId, BlockId, usize)>> = vec![None; count];
    // The temporaries that hold a word made from a known immediate, which owns nothing.
    let mut immediate = vec![false; count];
    let mut now = 0u32;
    let change = |changed: &mut [u32], place: &Place, now: u32| {
        if !place.projections.contains(&Projection::Deref) {
            changed[place.local.0 as usize] = now;
        }
    };
    for index in 0..body.blocks.len() {
        if continued[index] {
            continue;
        }
        let run_start = now + 1;
        let mut block = BlockId(index as u32);
        loop {
            let data = &body.blocks[block];
            for (index, statement) in data.statements.iter().enumerate() {
                now += 1;
                match &statement.kind {
                    StatementKind::Assign(place, rvalue) => {
                        // What the rvalue moves out of, whole or in part, is changed.
                        buffer.clear();
                        touch_rvalue(rvalue, &mut buffer);
                        for (moved, touch) in &buffer {
                            if *touch == Touch::Move {
                                changed[moved.0 as usize] = now;
                            }
                        }
                        change(&mut changed, place, now);
                        let Some(local) = place.as_local() else {
                            continue;
                        };
                        let slot = local.0 as usize;
                        let declaration = &body.locals[local];
                        if writes[slot] != 1 || is_fused[slot] || !is_counted(&declaration.ty) {
                            continue;
                        }
                        let passed_on = declaration.kind == LocalKind::Temporary
                            && total[slot] == 2
                            && moves[slot] == 1;
                        let source = match &**rvalue {
                            Rvalue::Share(source) if allow_lent => source,
                            // A lent argument moved into a `val` local (such as a generic
                            // override's prologue binding a class type-parameter word): the
                            // caller keeps the argument alive for the whole body.
                            Rvalue::Use(Operand::Move(source, _))
                            | Rvalue::Subtype(Operand::Move(source, _))
                                if allow_lent
                                    && declaration.kind == LocalKind::User
                                    && !source.projections.contains(&Projection::Deref)
                                    && is_lent_argument(body, source.local) =>
                            {
                                source
                            }
                            // A candidate handed whole to another temporary of the run (a
                            // receiver's upcast, a counted value boxed to `Any`/`Any?`, or
                            // wrapped as a nullable pointer — all word-value identities). Only
                            // counted sources match here so boxing a moved immediate scalar falls
                            // through to `is_known_immediate` below.
                            Rvalue::Use(Operand::Move(moved, _))
                            | Rvalue::Subtype(Operand::Move(moved, _))
                            | Rvalue::Box(Operand::Move(moved, _))
                            | Rvalue::WrapNullable(Operand::Move(moved, _))
                                if allow_lent
                                    && passed_on
                                    && moved
                                        .as_local()
                                        .is_some_and(|from| is_counted(&body.locals[from].ty)) =>
                            {
                                let from = moved.local;
                                if let Some((at, _, _)) = shared[from.0 as usize] {
                                    if at >= run_start {
                                        shared[slot] = shared[from.0 as usize];
                                        handed[slot] = Some((from, block, index));
                                    }
                                }
                                continue;
                            }
                            // A word that owns nothing: lent wherever it is passed.
                            rvalue
                                if passed_on
                                    && allow_immediates
                                    && is_known_immediate(body, types, rvalue) =>
                            {
                                immediate[slot] = true;
                                continue;
                            }
                            _ => continue,
                        };
                        match declaration.kind {
                            // (a): decided at the call that moves it.
                            LocalKind::Temporary if total[slot] == 2 && moves[slot] == 1 => {
                                shared[slot] = Some((now, block, index));
                            }
                            // (b): decided here, from the pre-scan's facts.
                            LocalKind::User
                                if moves[slot] == 0
                                    && !exposed[slot]
                                    && lives_for_the_body(
                                        body,
                                        source.local,
                                        writes,
                                        moves,
                                        exposed,
                                    )
                                    && stable_projections(body, types, source)
                                    && decisions.decide(mode, Rule::Lent, || {
                                        describe(file, id, body, (block, Some(index)))
                                    }) =>
                            {
                                lendings.push(Lending {
                                    local,
                                    write: Some((block, index)),
                                });
                            }
                            _ => {}
                        }
                    }
                    StatementKind::Destructure { source, parts, .. } => {
                        changed[source.0 as usize] = now;
                        for (_, part) in parts {
                            changed[part.0 as usize] = now;
                        }
                    }
                    _ => {}
                }
            }
            now += 1;
            match &data.terminator.kind {
                call @ TerminatorKind::Call {
                    callee,
                    arguments,
                    destination,
                    ..
                } => {
                    // What the call moves is changed by it: stamped before the decisions, so
                    // that a root another argument of the call moves is not stable at it,
                    // without a scan of the arguments for each of them (a call of thousands
                    // of arguments would be quadratic).
                    for argument in arguments {
                        if let Operand::Move(place, _) = argument {
                            change(&mut changed, place, now);
                        }
                    }
                    if may_lend_arguments(callee) {
                        for (position, argument) in arguments.iter().enumerate() {
                            let Operand::Move(place, _) = argument else {
                                continue;
                            };
                            let Some(temporary) = place.as_local() else {
                                continue;
                            };
                            // A word made from an immediate owns nothing: no count to hold
                            // for the call, no record, nothing to release after it.
                            if immediate[temporary.0 as usize] {
                                if lends_argument(call, position)
                                    && decisions.decide(mode, Rule::Immediates, || {
                                        describe(file, id, body, (block, None))
                                    })
                                {
                                    lendings.push(Lending {
                                        local: temporary,
                                        write: None,
                                    });
                                }
                                continue;
                            }
                            let Some((at, share_block, share_index)) = shared[temporary.0 as usize]
                            else {
                                continue;
                            };
                            if at < run_start || !lends_argument(call, position) {
                                continue;
                            }
                            let StatementKind::Assign(_, rvalue) =
                                &body.blocks[share_block].statements[share_index].kind
                            else {
                                continue;
                            };
                            let Rvalue::Share(source) = &**rvalue else {
                                continue;
                            };
                            let root = source.local;
                            let slot = root.0 as usize;
                            let stable_root =
                                lives_for_the_body(body, root, writes, moves, exposed)
                                    || (matches!(
                                        body.locals[root].kind,
                                        LocalKind::User | LocalKind::Temporary
                                    ) && !exposed[slot]
                                        && !is_fused[slot]
                                        && changed[slot] <= at
                                        && destination.local != root);
                            if stable_root
                                && stable_projections(body, types, source)
                                && decisions.decide(mode, Rule::Lent, || {
                                    describe(file, id, body, (share_block, Some(share_index)))
                                })
                            {
                                // The temporaries the share was handed through, then its own.
                                let mut local = temporary;
                                while let Some((from, hop_block, hop_index)) =
                                    handed[local.0 as usize]
                                {
                                    lendings.push(Lending {
                                        local,
                                        write: Some((hop_block, hop_index)),
                                    });
                                    local = from;
                                }
                                lendings.push(Lending {
                                    local,
                                    write: Some((share_block, share_index)),
                                });
                            }
                        }
                    }
                    change(&mut changed, destination, now);
                }
                TerminatorKind::Drop { place, .. } => change(&mut changed, place, now),
                TerminatorKind::Remembered { destination, .. } => {
                    change(&mut changed, destination, now)
                }
                _ => {}
            }
            match data.terminator.kind.successors().as_slice() {
                [next] if continued[next.0 as usize] => block = *next,
                _ => break,
            }
        }
    }
    lendings
}

/// Whether some call of `body` lends an argument it moves: what the conventions rewrite.
fn lends_some_argument(body: &Body) -> bool {
    body.blocks
        .iter()
        .any(|(_, data)| match &data.terminator.kind {
            call @ TerminatorKind::Call {
                callee, arguments, ..
            } if may_lend_arguments(callee) => {
                arguments.iter().enumerate().any(|(index, argument)| {
                    matches!(argument, Operand::Move(..)) && lends_argument(call, index)
                })
            }
            _ => false,
        })
}

/// Whether `place` is a lent argument of `body`, or its payload, reached without a reference.
fn is_lent_argument_place(body: &Body, place: &Place) -> bool {
    !place.projections.contains(&Projection::Deref) && is_lent_argument(body, place.local)
}

/// Writes the conventions of D3 and D4 into `body`, whose lent arguments are marked: what the
/// backend does when it lowers the composed body with the pass's lent set.
///
/// - **Callee**: a drop of a lent argument is deleted, and a move of one into an owned
///   position is a move of a share of it.
/// - **Caller**: an argument a call lends is passed as an uncounted copy; what the caller
///   owned of it (a temporary's share, an owned result) is dropped once the call returned, in
///   blocks of their own on the call's return edge. A lent local passed on, and a literal, hold
///   no count to drop.
fn apply_conventions(body: &mut Body, types: &TypeTable) {
    // The locals from here on are the shares this function makes.
    let first_share = body.locals.len();
    for index in 0..body.blocks.len() {
        let block = BlockId(index as u32);
        // Callee: drops of lent arguments.
        if let TerminatorKind::Drop { place, target } = &body.blocks[block].terminator.kind {
            if place.projections.is_empty() && body.is_lent(place.local) {
                body.blocks[block].terminator.kind = TerminatorKind::Goto(*target);
            }
        }
        // Callee: moves of lent arguments in statements.
        let mut statement = 0;
        while statement < body.blocks[block].statements.len() {
            let span = body.blocks[block].statements[statement].span;
            let mut moved: Vec<Place> = Vec::new();
            if let StatementKind::Assign(_, rvalue) = &body.blocks[block].statements[statement].kind
            {
                if let Rvalue::Use(Operand::Move(place, _)) = &**rvalue {
                    if is_lent_argument_place(body, place) {
                        let place = place.clone();
                        if let StatementKind::Assign(_, rvalue) =
                            &mut body.blocks[block].statements[statement].kind
                        {
                            **rvalue = Rvalue::Share(place);
                        }
                        statement += 1;
                        continue;
                    }
                }
                for place in rvalue_moves(rvalue) {
                    if is_lent_argument_place(body, place) {
                        moved.push(place.clone());
                    }
                }
            }
            for place in moved {
                let share = share_of(body, types, &place, span);
                if let StatementKind::Assign(_, rvalue) =
                    &mut body.blocks[block].statements[statement].kind
                {
                    replace_move(rvalue, &place, share);
                }
                let statements = &mut body.blocks[block].statements;
                statements.insert(
                    statement + 1,
                    Statement {
                        kind: StatementKind::StorageDead(share),
                        span,
                    },
                );
                statements.insert(
                    statement,
                    Statement {
                        kind: StatementKind::Assign(
                            Place::local(share),
                            Box::new(Rvalue::Share(place)),
                        ),
                        span,
                    },
                );
                statements.insert(
                    statement,
                    Statement {
                        kind: StatementKind::StorageLive(share),
                        span,
                    },
                );
                statement += 2;
            }
            // Past the statement and the ends of the shares' storage after it.
            statement += 1;
            while matches!(
                body.blocks[block].statements.get(statement),
                Some(Statement {
                    kind: StatementKind::StorageDead(local),
                    ..
                }) if local.0 as usize >= first_share
            ) {
                statement += 1;
            }
        }
        // The call: what it lends, and what it moves of the lent arguments into owned
        // positions.
        let span = body.blocks[block].terminator.span;
        let mut held: Vec<Place> = Vec::new();
        let mut shared: Vec<(usize, Place)> = Vec::new();
        if let call @ TerminatorKind::Call { arguments, .. } = &body.blocks[block].terminator.kind {
            for (position, argument) in arguments.iter().enumerate() {
                let Operand::Move(place, _) = argument else {
                    continue;
                };
                if lends_argument(call, position) {
                    if !(body.is_lent(place.local)
                        && !place.projections.contains(&Projection::Deref))
                    {
                        held.push(place.clone());
                    }
                } else if is_lent_argument_place(body, place) {
                    shared.push((position, place.clone()));
                }
            }
        } else {
            continue;
        }
        for (position, place) in shared {
            let share = share_of(body, types, &place, span);
            body.blocks[block].statements.push(Statement {
                kind: StatementKind::StorageLive(share),
                span,
            });
            body.blocks[block].statements.push(Statement {
                kind: StatementKind::Assign(Place::local(share), Box::new(Rvalue::Share(place))),
                span,
            });
            if let TerminatorKind::Call { arguments, .. } = &mut body.blocks[block].terminator.kind
            {
                arguments[position] = Operand::Move(Place::local(share), span);
            }
        }
        // The drops of what the call was lent, on its return edge.
        let mut next = match &body.blocks[block].terminator.kind {
            TerminatorKind::Call { target, .. } => *target,
            _ => None,
        };
        if let Some(target) = next {
            let mut entry = target;
            for place in held.iter().rev() {
                entry = body.blocks.alloc(BasicBlock {
                    statements: Vec::new(),
                    terminator: Terminator {
                        kind: TerminatorKind::Drop {
                            place: place.clone(),
                            target: entry,
                        },
                        span,
                    },
                });
            }
            next = Some(entry);
        }
        if let call @ TerminatorKind::Call { .. } = &mut body.blocks[block].terminator.kind {
            let lends: Vec<bool> = match &*call {
                TerminatorKind::Call { arguments, .. } => (0..arguments.len())
                    .map(|position| lends_argument(call, position))
                    .collect(),
                _ => Vec::new(),
            };
            if let TerminatorKind::Call {
                arguments, target, ..
            } = call
            {
                for (position, argument) in arguments.iter_mut().enumerate() {
                    if let (true, Operand::Move(place, read)) = (lends[position], &*argument) {
                        *argument = Operand::Copy(place.clone(), *read);
                    }
                }
                *target = next;
            }
        }
    }
}

/// The places `rvalue` moves out of.
fn rvalue_moves(rvalue: &Rvalue) -> Vec<&Place> {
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
                if let crate::Capture::Owned(operand) = capture {
                    operands.push(operand);
                }
            }
        }
        Rvalue::Borrow { .. } | Rvalue::Discriminant(_) | Rvalue::Share(_) => {}
    }
    operands
        .into_iter()
        .filter_map(|operand| match operand {
            Operand::Move(place, _) => Some(place),
            _ => None,
        })
        .collect()
}

/// A new temporary of `body` for a share of `place`.
fn share_of(body: &mut Body, types: &TypeTable, place: &Place, span: prism_ast::Span) -> LocalId {
    let ty = place.ty(body, types);
    let scope_rank = body.locals[place.local].scope_rank;
    let local = body.locals.alloc(crate::LocalDeclaration {
        ty,
        kind: LocalKind::Temporary,
        mutable: false,
        name: None,
        binding: None,
        parameter_kind: crate::ParameterKind::Plain,
        span,
        scope_rank,
    });
    body.lent_locals.push(false);
    local
}

/// Replaces the moves of `place` in `rvalue` by moves of `share`.
fn replace_move(rvalue: &mut Rvalue, place: &Place, share: LocalId) {
    let replace = |operand: &mut Operand| {
        if let Operand::Move(moved, read) = operand {
            if moved == place {
                *operand = Operand::Move(Place::local(share), *read);
            }
        }
    };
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
        | Rvalue::Keep(operand) => replace(operand),
        Rvalue::Binary(_, left, right) | Rvalue::Bits(_, left, right) => {
            replace(left);
            replace(right);
        }
        Rvalue::Aggregate(_, parts) => parts.iter_mut().for_each(replace),
        Rvalue::Template(parts) => {
            for part in parts {
                if let TemplatePart::Value(operand) = part {
                    replace(operand);
                }
            }
        }
        Rvalue::Closure { captures, .. } => {
            for capture in captures {
                if let crate::Capture::Owned(operand) = capture {
                    replace(operand);
                }
            }
        }
        Rvalue::Borrow { .. } | Rvalue::Discriminant(_) | Rvalue::Share(_) => {}
    }
}

/// What makes a temporary a candidate of R2 (D6): a share of a place, a word made from a
/// known immediate, or the element a built-in shares out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    Share,
    Immediate,
    Element,
}

/// A decided fusion: the temporary made lent, its share statement turned into an uncounted
/// copy (none for an immediate or an element), and the block whose drop of it goes.
struct Fusion {
    local: LocalId,
    share: Option<(BlockId, usize)>,
    drop: BlockId,
}

/// A temporary whose window is open in the current run.
struct Candidate {
    origin: Origin,
    /// Where it was written: a statement, or the terminator of a block (`None`).
    written: (BlockId, Option<usize>),
    /// Its mentions in the run so far, its write included.
    seen: usize,
    /// Its last use was the operand of a built-in that reads first, then releases: only its
    /// drop may follow.
    finished: bool,
}

/// Whether `ty` is a scalar a word holds as an immediate: at most 32 bits (D6 of
/// `uniform-words`).
fn is_immediate_scalar(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Byte | Type::Short | Type::Int | Type::Float | Type::Bool | Type::Char
    )
}

/// Whether `rvalue` makes a word that owns nothing: a box of a scalar of at most 32 bits, or of
/// `null` (D6, known immediates).
pub fn is_known_immediate(body: &Body, types: &TypeTable, rvalue: &Rvalue) -> bool {
    match rvalue {
        Rvalue::Box(Operand::Constant(Constant::Null(_))) => true,
        Rvalue::Box(Operand::Constant(constant)) => {
            constant.ty().is_some_and(|ty| is_immediate_scalar(&ty))
        }
        Rvalue::Box(Operand::Copy(place, _) | Operand::Move(place, _)) => place
            .try_ty(body, types)
            .is_some_and(|ty| is_immediate_scalar(&ty)),
        _ => false,
    }
}

/// Whether the built-in `builtin` gives an element it shares out, which it can give without a
/// count to a lent result (D6, lent results).
pub fn shares_out_an_element(builtin: BuiltinFunction) -> bool {
    matches!(
        builtin,
        BuiltinFunction::ArrayGet | BuiltinFunction::ArrayListNext
    )
}

/// R2 over `body`: the forward walk over each run, keeping each open window by local (D6).
fn fuse(
    file: &MirFile,
    id: BodyId,
    body: &Body,
    continued: &[bool],
    mode: &Mode,
    decisions: &Decisions,
    scan: &Scan,
) -> Vec<Fusion> {
    let types = &file.types;
    let count = body.locals.len();
    let mut buffer: Vec<(LocalId, Touch)> = Vec::new();
    if !scan.opens {
        return Vec::new();
    }
    let (total, writes) = (&scan.total, &scan.writes);
    let ignores_calls = mode.fault() == Some(Fault::FusionIgnoresCalls);
    let eligible = |local: LocalId, rule: Rule| {
        let declaration = &body.locals[local];
        // A temporary, or a binding the compiler introduced (`element#3`, a loop's element),
        // written once: with no code point before its drop, it holds its object to its scope's
        // end all the same. A `val` the program writes is R1(b)'s, under its own conditions.
        mode.enables(rule)
            && match declaration.kind {
                LocalKind::Temporary => true,
                LocalKind::User => declaration
                    .name
                    .as_deref()
                    .is_some_and(|name| name.contains('#')),
                _ => false,
            }
            && writes[local.0 as usize] == 1
            && is_counted(&declaration.ty)
    };
    let mut fused = Vec::new();
    let mut table = Windows::new(count);
    let mut operands: Vec<LocalId> = Vec::new();
    // Each run: a block that is not continued, then the blocks continued into it, followed
    // in place as `crossing_locals` follows them, with no list of runs built.
    for first in 0..body.blocks.len() {
        if continued[first] {
            continue;
        }
        table.end_run();
        let mut next = Some(BlockId(first as u32));
        while let Some(block) = next {
            let data = &body.blocks[block];
            // A continued block is its predecessor's only successor.
            next = match &data.terminator.kind {
                TerminatorKind::Goto(successor)
                | TerminatorKind::Drop {
                    target: successor, ..
                }
                | TerminatorKind::Call {
                    target: Some(successor),
                    ..
                } if continued[successor.0 as usize] => Some(*successor),
                _ => None,
            };
            for (index, statement) in data.statements.iter().enumerate() {
                statement_touches_into(statement, &mut buffer);
                let closure = matches!(&statement.kind,
                    StatementKind::Assign(_, rvalue) if matches!(**rvalue, Rvalue::Closure { .. }));
                // An alias may be read or lent, never kept: a statement that copies or moves
                // it whole into a place keeps it.
                let keeps_whole = |local: LocalId| match &statement.kind {
                    StatementKind::Assign(_, rvalue) => match &**rvalue {
                        Rvalue::Use(operand)
                        | Rvalue::WrapNullable(operand)
                        | Rvalue::Subtype(operand)
                        | Rvalue::Keep(operand)
                        | Rvalue::Box(operand) => operand_is_whole(operand, local),
                        Rvalue::Aggregate(_, parts) => {
                            parts.iter().any(|part| operand_is_whole(part, local))
                        }
                        _ => false,
                    },
                    _ => false,
                };
                table.uses(&buffer, |local| closure || keeps_whole(local));
                if let StatementKind::Assign(place, rvalue) = &statement.kind {
                    if let Some(destination) = place.as_local() {
                        match &**rvalue {
                            Rvalue::Share(_) if eligible(destination, Rule::Fusion) => {
                                table.open(destination, Origin::Share, (block, Some(index)));
                            }
                            rvalue
                                if eligible(destination, Rule::Immediates)
                                    && is_known_immediate(body, types, rvalue) =>
                            {
                                table.open(destination, Origin::Immediate, (block, Some(index)));
                            }
                            Rvalue::Borrow {
                                place: borrowed, ..
                            } if body.locals[destination].kind == LocalKind::Temporary
                                && writes[destination.0 as usize] == 1 =>
                            {
                                table.borrow(destination, borrowed.local);
                            }
                            _ => {}
                        }
                    }
                    if rvalue_releases(rvalue) {
                        table.close_all();
                    }
                }
            }
            let terminator = &data.terminator.kind;
            match terminator {
                TerminatorKind::Drop { place, .. } if place.projections.is_empty() => {
                    let local = place.local;
                    match table.take(local) {
                        Some(mut candidate) => {
                            candidate.seen += 1;
                            let whole = candidate.seen == total[local.0 as usize] as usize
                                && table.aliases_seen(local, total);
                            let rule = match candidate.origin {
                                Origin::Immediate => Rule::Immediates,
                                Origin::Share | Origin::Element => Rule::Fusion,
                            };
                            let decided = whole
                                && decisions.decide(mode, rule, || {
                                    describe(file, id, body, candidate.written)
                                });
                            if decided {
                                fused.push(Fusion {
                                    local,
                                    share: match (candidate.origin, candidate.written) {
                                        (Origin::Share, (block, Some(index))) => {
                                            Some((block, index))
                                        }
                                        _ => None,
                                    },
                                    drop: block,
                                });
                            } else {
                                table.close_all();
                            }
                        }
                        None => {
                            table.uses(&[(local, Touch::Move)], |_| false);
                            table.close_all();
                        }
                    }
                }
                TerminatorKind::Call {
                    callee,
                    destination,
                    ..
                } => {
                    terminator_touches_into(terminator, &mut buffer);
                    let written_from = buffer
                        .iter()
                        .position(|(_, touch)| matches!(touch, Touch::Write | Touch::WriteNull))
                        .unwrap_or(buffer.len());
                    operands.clear();
                    operands.extend(
                        buffer[..written_from]
                            .iter()
                            .map(|(local, _)| table.root(*local)),
                    );
                    table.uses(&buffer[..written_from], |_| false);
                    let effect = match callee {
                        Callee::Builtin(_) => callee_effect(callee),
                        _ if ignores_calls => BuiltinEffect::RunsNoCode,
                        callee => callee_effect(callee),
                    };
                    match effect {
                        BuiltinEffect::RunsNoCode => {}
                        BuiltinEffect::ReadsThenReleases => table.finish_all_but(&operands),
                        BuiltinEffect::RunsCode => table.close_all(),
                    }
                    table.uses(&buffer[written_from..], |_| false);
                    if let (Callee::Builtin(builtin), Some(result)) =
                        (callee, destination.as_local())
                    {
                        if shares_out_an_element(*builtin) && eligible(result, Rule::Fusion) {
                            table.open(result, Origin::Element, (block, None));
                        }
                    }
                }
                TerminatorKind::Remembered { .. } | TerminatorKind::Drop { .. } => {
                    all_terminator_touches_into(terminator, &mut buffer);
                    table.uses(&buffer, |_| false);
                    table.close_all();
                }
                TerminatorKind::Goto(_)
                | TerminatorKind::SwitchInt { .. }
                | TerminatorKind::Return
                | TerminatorKind::Unreachable => {
                    all_terminator_touches_into(terminator, &mut buffer);
                    table.uses(&buffer, |_| false);
                }
            }
        }
    }
    fused
}

/// A decided last-use move (R3 of D6): the share `t = share L` at `share` (writing `target`,
/// written once in the body) made `t = move L`, and the drop of `L` that ends the block `drop`
/// made a goto.
pub struct HandOn {
    share: (BlockId, usize),
    target: LocalId,
    drop: BlockId,
}

/// A share of a whole owned local that may become its last use: where, the temporary it writes,
/// and whether that temporary (or one it was handed to whole) was consumed since.
struct PendingHandOn {
    share: (BlockId, usize),
    target: LocalId,
    consumed: bool,
}

/// The root a lent local reaches: the local `local` is an alias of (a lent copy of a place
/// rooted at it, an element lent out of a list it lends), or `local` itself.
fn alias_root(roots: &[u32], local: LocalId) -> LocalId {
    match roots[local.0 as usize] {
        0 => local,
        root => LocalId(root - 1),
    }
}

/// The lent aliases of the body's locals (see [`alias_root`]), by local index, `0` for none,
/// and the locals ineligible for R3 hand-on (`blocked`: any local borrowed by `&` or `&mut`,
/// captured by borrow or pointer, or reached through a lent alias that is borrowed or captured).
///
/// Lent locals are single-write, so their alias graph is a forest: one pass records direct
/// parents in any block order, path compression resolves every chain transitively in O(n), and
/// any borrow/capture on a lent alias propagates to its root. Treating all borrowed locals as
/// ineligible for R3 closes copied borrows, branch-merged borrows, closures capturing borrows,
/// and borrow-returning calls without multi-root flow analysis.
fn alias_roots(body: &Body, lent: &[bool], known_exposed: &[bool]) -> (Vec<u32>, Vec<bool>) {
    let count = body.locals.len();
    let mut roots = vec![0u32; count];
    let mut blocked = if known_exposed.len() == count {
        known_exposed.to_vec()
    } else {
        vec![false; count]
    };
    let is_lent = |local: LocalId| lent.get(local.0 as usize).copied().unwrap_or(false);
    for (_, data) in body.blocks.iter() {
        for statement in &data.statements {
            let StatementKind::Assign(place, rvalue) = &statement.kind else {
                continue;
            };
            match &**rvalue {
                Rvalue::Borrow { place: of, .. } => {
                    blocked[of.local.0 as usize] = true;
                }
                Rvalue::Closure { captures, .. } => {
                    for capture in captures {
                        if let Capture::Borrowed(of) | Capture::Pointer(of) = capture {
                            blocked[of.local.0 as usize] = true;
                        }
                    }
                }
                _ => {}
            }
            let Some(destination) = place.as_local() else {
                continue;
            };
            if is_lent(destination) {
                match &**rvalue {
                    Rvalue::Share(of)
                    | Rvalue::Use(Operand::Copy(of, _) | Operand::Move(of, _))
                    | Rvalue::Subtype(Operand::Copy(of, _) | Operand::Move(of, _))
                    | Rvalue::Box(Operand::Copy(of, _) | Operand::Move(of, _))
                    | Rvalue::WrapNullable(Operand::Copy(of, _) | Operand::Move(of, _))
                        if of.local != destination =>
                    {
                        roots[destination.0 as usize] = of.local.0 + 1;
                    }
                    _ => {}
                }
            }
        }
        if let TerminatorKind::Call {
            callee: Callee::Builtin(builtin),
            arguments,
            destination,
            ..
        } = &data.terminator.kind
        {
            if let (Some(result), Some(Operand::Copy(list, _) | Operand::Move(list, _))) =
                (destination.as_local(), arguments.first())
            {
                if shares_out_an_element(*builtin) && is_lent(result) && list.local != result {
                    roots[result.0 as usize] = list.local.0 + 1;
                }
            }
        }
    }
    // Resolve multi-hop lent chains transitively regardless of block order (O(n) with path
    // compression and a cycle guard).
    let mut chain = Vec::new();
    for index in 0..count {
        if roots[index] == 0 {
            continue;
        }
        chain.clear();
        let mut cursor = index;
        while let Some(next) = roots[cursor].checked_sub(1) {
            let next = next as usize;
            if next == cursor || chain.len() >= count {
                cursor = next;
                break;
            }
            chain.push(cursor);
            cursor = next;
        }
        for &node in &chain {
            roots[node] = if cursor == node { 0 } else { cursor as u32 + 1 };
        }
    }
    // Any borrow or capture of a lent alias also blocks its root from R3 hand-on.
    for index in 0..count {
        if blocked[index] {
            let root = alias_root(&roots, LocalId(index as u32));
            blocked[root.0 as usize] = true;
        }
    }
    (roots, blocked)
}

/// Whether R3 could hand a local on in `body`: the rule is on and at least one share of a whole
/// counted `User` or `Temporary` local into a single-write temporary survived fusion and lending
/// without either local becoming lent. A body that fails this is not walked for R3.
fn may_hand_on(mode: &Mode, scan: &Scan, lent: &[bool]) -> bool {
    if !mode.enables(Rule::LastUse) || mode.is_naive() || scan.whole_shares.is_empty() {
        return false;
    }
    let is_lent = |local: LocalId| lent.get(local.0 as usize).copied().unwrap_or(false);
    scan.whole_shares.iter().any(|&(target, source)| {
        scan.writes[target.0 as usize] == 1 && !is_lent(target) && !is_lent(source)
    })
}

/// R3 of D6, last-use moves, first cut: a share `t = share L` of a whole owned local `L` (a
/// binding or a temporary, not lent, not exposed), whose temporary `t` is consumed (moved into
/// an owned position: a store, a constructor's or an initializer's parameter, a return, a box,
/// a kept value) and where the next mention of `L` after the share, in the same run, is its
/// whole drop, with no alias of `L` (a borrow of a place rooted at it, a lent value read from
/// one) used at or after the share: `t = move L`, the drop of `L` deleted. The walk keeps one
/// pending share per local, cancelled by any mention of the local or of an alias of it, and
/// decided at the local's drop: linear in the body's statements.
#[allow(clippy::too_many_arguments)]
fn hand_on(
    file: &MirFile,
    id: BodyId,
    body: &Body,
    continued: &[bool],
    mode: &Mode,
    decisions: &Decisions,
    scan: &Scan,
    lent: &[bool],
) -> Vec<HandOn> {
    let is_lent = |local: LocalId| lent.get(local.0 as usize).copied().unwrap_or(false);
    let (roots, blocked) = alias_roots(body, lent, &scan.exposed);
    let candidate = |local: LocalId| {
        let declaration = &body.locals[local];
        matches!(declaration.kind, LocalKind::User | LocalKind::Temporary)
            && !is_lent(local)
            && !blocked[local.0 as usize]
            && is_counted(&declaration.ty)
    };
    let mut pending: Vec<Option<PendingHandOn>> = (0..body.locals.len()).map(|_| None).collect();
    // The locals with a pending share in the current run, cleared when it ends.
    let mut opened: Vec<LocalId> = Vec::new();
    // The temporaries that carry a pending share's count in the current run, cleared with it.
    let mut marked: Vec<LocalId> = Vec::new();
    // Each temporary's pending share, by the temporary: its root, so that consuming it marks it.
    let mut shared_by: Vec<u32> = vec![0; body.locals.len()];
    let mut handed = Vec::new();
    let mut buffer: Vec<(LocalId, Touch)> = Vec::new();
    // A mention of `local` (other than by the share or the decided drop) cancels a pending share
    // of it, and of the root it aliases.
    let cancel = |pending: &mut Vec<Option<PendingHandOn>>, local: LocalId| {
        pending[local.0 as usize] = None;
        let root = alias_root(&roots, local);
        if root != local {
            pending[root.0 as usize] = None;
        }
    };
    let consume = |pending: &mut Vec<Option<PendingHandOn>>, shared_by: &[u32], t: LocalId| {
        if let Some(root) = shared_by[t.0 as usize].checked_sub(1) {
            if let Some(share) = pending[root as usize].as_mut() {
                share.consumed = true;
            }
        }
    };
    for first in 0..body.blocks.len() {
        if continued[first] {
            continue;
        }
        for local in opened.drain(..) {
            pending[local.0 as usize] = None;
        }
        for temporary in marked.drain(..) {
            shared_by[temporary.0 as usize] = 0;
        }
        let mut next = Some(BlockId(first as u32));
        while let Some(block) = next {
            let data = &body.blocks[block];
            next = match &data.terminator.kind {
                TerminatorKind::Goto(successor)
                | TerminatorKind::Drop {
                    target: successor, ..
                }
                | TerminatorKind::Call {
                    target: Some(successor),
                    ..
                } if continued[successor.0 as usize] => Some(*successor),
                _ => None,
            };
            for (index, statement) in data.statements.iter().enumerate() {
                statement_touches_into(statement, &mut buffer);
                // A move into a temporary hands the count on rather than consuming it.
                let hands_to_temporary = matches!(&statement.kind,
                StatementKind::Assign(place, rvalue)
                    if place.as_local().is_some_and(|destination| {
                        body.locals[destination].kind == LocalKind::Temporary
                    }) && match &**rvalue {
                        Rvalue::Use(_) | Rvalue::Subtype(_) | Rvalue::WrapNullable(_) => true,
                        Rvalue::Box(Operand::Move(from, _)) => from
                            .as_local()
                            .is_some_and(|local| is_counted(&body.locals[local].ty)),
                        _ => false,
                    });
                for (local, touch) in &buffer {
                    if *touch == Touch::Move && !hands_to_temporary {
                        consume(&mut pending, &shared_by, *local);
                    }
                    // The temporary of a pending share is no alias of its root: its own
                    // mentions are its consumption, or uses of the count it holds.
                    if shared_by[local.0 as usize] == 0 {
                        cancel(&mut pending, *local);
                    }
                }
                if let StatementKind::Assign(place, rvalue) = &statement.kind {
                    // A temporary the share's temporary is handed to whole (an upcast, a
                    // nullable's wrap, or boxing a counted value) carries the same count: its
                    // consumption is the share's.
                    if let (
                        true,
                        Some(to),
                        Rvalue::Use(Operand::Move(from, _))
                        | Rvalue::Subtype(Operand::Move(from, _))
                        | Rvalue::WrapNullable(Operand::Move(from, _))
                        | Rvalue::Box(Operand::Move(from, _)),
                    ) = (hands_to_temporary, place.as_local(), &**rvalue)
                    {
                        if from.projections.is_empty() && scan.writes[to.0 as usize] == 1 {
                            shared_by[to.0 as usize] = shared_by[from.local.0 as usize];
                            marked.push(to);
                        }
                    }
                    if let (Some(t), Rvalue::Share(of)) = (place.as_local(), &**rvalue) {
                        if of.projections.is_empty()
                            && candidate(of.local)
                            && body.locals[t].kind == LocalKind::Temporary
                            && scan.writes[t.0 as usize] == 1
                            && !is_lent(t)
                        {
                            pending[of.local.0 as usize] = Some(PendingHandOn {
                                share: (block, index),
                                target: t,
                                consumed: false,
                            });
                            shared_by[t.0 as usize] = of.local.0 + 1;
                            marked.push(t);
                            opened.push(of.local);
                        }
                    }
                }
            }
            let terminator = &data.terminator.kind;
            match terminator {
                TerminatorKind::Drop { place, .. } if place.projections.is_empty() => {
                    let local = place.local;
                    let decided = match pending[local.0 as usize].take() {
                        Some(share) if share.consumed => {
                            let decided = decisions.decide(mode, Rule::LastUse, || {
                                describe(file, id, body, (share.share.0, Some(share.share.1)))
                            });
                            if decided {
                                handed.push(HandOn {
                                    share: share.share,
                                    target: share.target,
                                    drop: block,
                                });
                            }
                            decided
                        }
                        _ => false,
                    };
                    if !decided {
                        // A drop releases: what it frees may be an alias's object.
                        cancel(&mut pending, local);
                    }
                }
                TerminatorKind::Call {
                    callee,
                    arguments,
                    destination,
                    ..
                } => {
                    if let Callee::Value(place, _) = callee {
                        if shared_by[place.local.0 as usize] == 0 {
                            cancel(&mut pending, place.local);
                        }
                    }
                    for (argument_index, argument) in arguments.iter().enumerate() {
                        buffer.clear();
                        touch_operand(argument, &mut buffer);
                        // Use the true argument index in `arguments`, not an index into a
                        // flattened touches list (which omits `Operand::Constant`).
                        let lent_argument = lends_argument(terminator, argument_index);
                        for &(local, touch) in &buffer {
                            if touch == Touch::Move && !lent_argument {
                                consume(&mut pending, &shared_by, local);
                            }
                            if shared_by[local.0 as usize] == 0 {
                                cancel(&mut pending, local);
                            }
                        }
                    }
                    if shared_by[destination.local.0 as usize] == 0 {
                        cancel(&mut pending, destination.local);
                    }
                }
                _ => {
                    all_terminator_touches_into(terminator, &mut buffer);
                    for (local, touch) in &buffer {
                        if *touch == Touch::Move {
                            consume(&mut pending, &shared_by, *local);
                        }
                        if shared_by[local.0 as usize] == 0 {
                            cancel(&mut pending, *local);
                        }
                    }
                }
            }
        }
    }
    handed
}

/// Whether `operand` is the whole local `local`, copied or moved.
fn operand_is_whole(operand: &Operand, local: LocalId) -> bool {
    matches!(operand, Operand::Copy(place, _) | Operand::Move(place, _)
        if place.local == local && place.projections.is_empty())
}

/// The touches of `terminator`, its drop's place included, into `touches`.
fn all_terminator_touches_into(terminator: &TerminatorKind, touches: &mut Vec<(LocalId, Touch)>) {
    terminator_touches_into(terminator, touches);
    if let TerminatorKind::Drop { place, .. } = terminator {
        if place.projections.is_empty() {
            touches.push((place.local, Touch::Move));
        }
    }
}

/// The open windows of the walk, by local: tables indexed by local with lists of what they
/// hold, so that every step is constant time and closing every window visits each one once
/// (a table of closed windows visited at every code point made the probe of the proposal, and
/// this walk's first version, quadratic on one long run: `counted-calls`).
struct Windows {
    candidates: Vec<Option<Candidate>>,
    /// The locals of `candidates` that may be open.
    open: Vec<LocalId>,
    /// The candidate each borrow held by a temporary is of: its uses are the candidate's.
    alias_of: Vec<Option<LocalId>>,
    /// Each borrow's mentions in the run.
    seen_alias: Vec<usize>,
    /// The borrows of `alias_of`, to reset at a run's end, with their candidate.
    aliases: Vec<(LocalId, LocalId)>,
    /// The borrows of each candidate, by candidate.
    borrows_of: Vec<Vec<LocalId>>,
}

impl Windows {
    fn new(count: usize) -> Self {
        Windows {
            candidates: (0..count).map(|_| None).collect(),
            open: Vec::new(),
            alias_of: vec![None; count],
            seen_alias: vec![0; count],
            aliases: Vec::new(),
            borrows_of: (0..count).map(|_| Vec::new()).collect(),
        }
    }

    /// Ends the run: no window stays open across runs, and the borrows are forgotten.
    fn end_run(&mut self) {
        self.close_all();
        for (alias, root) in self.aliases.drain(..) {
            self.alias_of[alias.0 as usize] = None;
            self.seen_alias[alias.0 as usize] = 0;
            self.borrows_of[root.0 as usize].clear();
        }
    }

    fn open(&mut self, local: LocalId, origin: Origin, written: (BlockId, Option<usize>)) {
        self.candidates[local.0 as usize] = Some(Candidate {
            origin,
            written,
            seen: 1,
            finished: false,
        });
        self.open.push(local);
    }

    /// A code point: every window closes, its candidate no longer fusible.
    fn close_all(&mut self) {
        for local in self.open.drain(..) {
            self.candidates[local.0 as usize] = None;
        }
    }

    /// A built-in that reads `operands` first, then releases: the candidates among its
    /// operands may only be dropped from now on, every other window closes.
    fn finish_all_but(&mut self, operands: &[LocalId]) {
        let open = std::mem::take(&mut self.open);
        for local in open {
            let slot = &mut self.candidates[local.0 as usize];
            match slot {
                Some(candidate) if operands.contains(&local) => {
                    candidate.finished = true;
                    self.open.push(local);
                }
                _ => *slot = None,
            }
        }
    }

    /// The candidate `local` stands for: itself, or the candidate it borrows.
    fn root(&self, local: LocalId) -> LocalId {
        self.alias_of[local.0 as usize].unwrap_or(local)
    }

    fn borrow(&mut self, alias: LocalId, borrowed: LocalId) {
        let root = self.root(borrowed);
        if self.candidates[root.0 as usize].is_some() {
            self.alias_of[alias.0 as usize] = Some(root);
            self.seen_alias[alias.0 as usize] = 1;
            self.aliases.push((alias, root));
            self.borrows_of[root.0 as usize].push(alias);
        }
    }

    /// Removes the candidate `local` from the table, at its drop.
    fn take(&mut self, local: LocalId) -> Option<Candidate> {
        self.candidates[local.0 as usize].take()
    }

    /// Whether every borrow of `local` was mentioned in the run as often as in the body.
    fn aliases_seen(&self, local: LocalId, total: &[u32]) -> bool {
        self.borrows_of[local.0 as usize]
            .iter()
            .all(|alias| self.seen_alias[alias.0 as usize] == total[alias.0 as usize] as usize)
    }

    /// Applies uses to the open windows: a candidate used after the last use a built-in that
    /// reads first allowed, moved whole, written again, or kept through a borrow (`keeps` says
    /// which borrows a statement keeps) leaves the table; each mention is counted.
    fn uses(&mut self, touches: &[(LocalId, Touch)], keeps: impl Fn(LocalId) -> bool) {
        for (local, touch) in touches {
            let (root, through_alias) = match self.alias_of[local.0 as usize] {
                Some(root) => {
                    self.seen_alias[local.0 as usize] += 1;
                    (root, true)
                }
                None => (*local, false),
            };
            let slot = &mut self.candidates[root.0 as usize];
            let Some(candidate) = slot else {
                continue;
            };
            if !through_alias {
                candidate.seen += 1;
            }
            let consumed = !through_alias && *touch != Touch::Use;
            if candidate.finished || consumed || (through_alias && keeps(*local)) {
                *slot = None;
            }
        }
    }
}

/// How the log names a decision: `in <body> at <file>:<line>:<column>: <statement>`.
fn describe(file: &MirFile, id: BodyId, body: &Body, written: (BlockId, Option<usize>)) -> String {
    let (block, index) = written;
    let (span, text) = match index {
        Some(index) => {
            let statement = &body.blocks[block].statements[index];
            (statement.span, file.render_statement(body, statement))
        }
        None => {
            let terminator = &body.blocks[block].terminator;
            (
                terminator.span,
                file.render_terminator(body, &terminator.kind),
            )
        }
    };
    format!(
        "in {} at {}.prism:{}:{}: {}",
        file.body_name(id),
        file.module,
        span.line,
        span.column,
        text
    )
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
    statement_touches_into(statement, &mut touches);
    touches
}

/// [`statement_touches`] into `touches`, which it empties first: the walk reuses one buffer.
fn statement_touches_into(statement: &Statement, touches: &mut Vec<(LocalId, Touch)>) {
    touches.clear();
    match &statement.kind {
        StatementKind::Assign(place, rvalue) => {
            touch_rvalue(rvalue, touches);
            match &**rvalue {
                Rvalue::Use(Operand::Constant(Constant::Null(_)))
                    if place.projections.is_empty() =>
                {
                    touches.push((place.local, Touch::WriteNull))
                }
                _ => touch_destination(place, touches),
            }
        }
        StatementKind::Read(place)
        | StatementKind::KeepShare(place)
        | StatementKind::CheckInitialized { place, .. }
        | StatementKind::BeginAccess { place, .. } => touch_place(place, touches),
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
}

/// How `terminator` touches locals before it transfers control (a drop's release is apart).
fn terminator_touches(terminator: &TerminatorKind) -> Vec<(LocalId, Touch)> {
    let mut touches = Vec::new();
    terminator_touches_into(terminator, &mut touches);
    touches
}

/// [`terminator_touches`] into `touches`, which it empties first.
fn terminator_touches_into(terminator: &TerminatorKind, touches: &mut Vec<(LocalId, Touch)>) {
    touches.clear();
    match terminator {
        TerminatorKind::SwitchInt { value, .. } => touch_operand(value, touches),
        TerminatorKind::Call {
            callee,
            arguments,
            destination,
            ..
        } => {
            if let Callee::Value(place, _) = callee {
                touch_place(place, touches);
            }
            for argument in arguments {
                touch_operand(argument, touches);
            }
            touch_destination(destination, touches);
        }
        TerminatorKind::Remembered {
            composer,
            destination,
            ..
        } => {
            touch_operand(composer, touches);
            touch_destination(destination, touches);
        }
        TerminatorKind::Drop { place, .. } if !place.projections.is_empty() => {
            touch_place(place, touches)
        }
        TerminatorKind::Drop { .. }
        | TerminatorKind::Goto(_)
        | TerminatorKind::Return
        | TerminatorKind::Unreachable => {}
    }
}

/// Forward state of [`Checker`]: each tracked local's possible [`Holding`] bits and, for every
/// local, the sorted list of `(root, killed)` entries for tracked owned locals it may alias along
/// the path (through borrows, copied or branch-merged borrows, closures capturing borrows,
/// borrow-returning calls, or lent copies/elements). `killed` turns `true` when `root` is moved,
/// dropped, or ends storage while the alias exists (or was already empty when aliased), keeping
/// branch-extended temporaries correlated with the branch that initialized them while catching
/// any use of an alias after its owner was moved or released (R3 alias safety).
#[derive(Clone)]
struct CheckState {
    holdings: Vec<Holding>,
    aliases: Vec<Vec<(LocalId, bool)>>,
}

fn insert_alias(target: &mut Vec<(LocalId, bool)>, root: LocalId, killed: bool) -> bool {
    match target.binary_search_by_key(&root, |&(id, _)| id) {
        Ok(position) => {
            if killed && !target[position].1 {
                target[position].1 = true;
                true
            } else {
                false
            }
        }
        Err(position) => {
            target.insert(position, (root, killed));
            true
        }
    }
}

fn union_aliases(target: &mut Vec<(LocalId, bool)>, source: &[(LocalId, bool)]) -> bool {
    let mut changed = false;
    for &(root, killed) in source {
        if insert_alias(target, root, killed) {
            changed = true;
        }
    }
    changed
}

fn kill_aliases(aliases: &mut [Vec<(LocalId, bool)>], root: LocalId) {
    for entries in aliases.iter_mut() {
        if let Ok(position) = entries.binary_search_by_key(&root, |&(id, _)| id) {
            entries[position].1 = true;
        }
    }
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

    fn initial(&self) -> CheckState {
        let holdings = self
            .body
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
            .collect();
        CheckState {
            holdings,
            aliases: vec![Vec::new(); self.body.locals.len()],
        }
    }

    fn collect_place_aliases(
        &self,
        state: &CheckState,
        place: &Place,
        include_root: bool,
        into: &mut Vec<(LocalId, bool)>,
    ) {
        if include_root && self.tracked[place.local.0 as usize] {
            let empty = state.holdings[place.local.0 as usize] & MAY_BE_EMPTY != 0;
            insert_alias(into, place.local, empty);
        }
        union_aliases(into, &state.aliases[place.local.0 as usize]);
    }

    fn rvalue_aliases(
        &self,
        state: &CheckState,
        dest: LocalId,
        rvalue: &Rvalue,
    ) -> Vec<(LocalId, bool)> {
        let mut result = Vec::new();
        let lent = self.body.is_lent(dest);
        match rvalue {
            Rvalue::Borrow { place, .. } => {
                self.collect_place_aliases(state, place, true, &mut result);
            }
            Rvalue::Use(operand)
            | Rvalue::Subtype(operand)
            | Rvalue::Box(operand)
            | Rvalue::WrapNullable(operand) => {
                if let Some(place) = operand.place() {
                    self.collect_place_aliases(state, place, lent, &mut result);
                }
            }
            Rvalue::Closure { captures, .. } => {
                for capture in captures {
                    match capture {
                        Capture::Borrowed(place) | Capture::Pointer(place) => {
                            self.collect_place_aliases(state, place, true, &mut result);
                        }
                        Capture::Owned(operand) => {
                            if let Some(place) = operand.place() {
                                self.collect_place_aliases(state, place, false, &mut result);
                            }
                        }
                    }
                }
            }
            Rvalue::Aggregate(_, operands) => {
                for operand in operands {
                    if let Some(place) = operand.place() {
                        self.collect_place_aliases(state, place, false, &mut result);
                    }
                }
            }
            _ => {}
        }
        result
    }

    /// Applies `touches`, reporting a use of a local that may hold nothing, a use of an alias
    /// whose tracked owner may already have been moved or released, and a whole write of a local
    /// that may still hold a reference.
    fn apply(
        &self,
        state: &mut CheckState,
        touches: &[(LocalId, Touch)],
        at: &dyn Fn() -> String,
        report: &mut Option<&mut Vec<String>>,
    ) {
        for (local, touch) in touches {
            let index = local.0 as usize;
            if matches!(touch, Touch::Use | Touch::Move) {
                if let Some(report) = report.as_deref_mut() {
                    for &(root, killed) in &state.aliases[index] {
                        if killed {
                            report.push(format!(
                                "{}: uses {}, an alias of {}, which may hold no reference there (moved or released while aliased)",
                                at(),
                                self.name(*local),
                                self.name(root)
                            ));
                        }
                    }
                }
            }
            if !self.tracked[index] {
                continue;
            }
            let holding = state.holdings[index];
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
                        state.holdings[index] = emptied(holding);
                        kill_aliases(&mut state.aliases, *local);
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
                    state.holdings[index] = if *touch == Touch::WriteNull {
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
        state: &mut CheckState,
        mut report: Option<&mut Vec<String>>,
    ) {
        let data = &self.body.blocks[block];
        for (index, statement) in data.statements.iter().enumerate() {
            let at = || self.at_statement(block, index, statement);
            if let Some(report) = report.as_deref_mut() {
                if raise::statement_raises(self.body, self.types, statement) {
                    self.check_raise(&state.holdings, &at, report);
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
                        state.holdings[index] = with_flag(state.holdings[index], set);
                    }
                }
                StatementKind::StorageDead(local) | StatementKind::StorageLive(local) => {
                    let index = local.0 as usize;
                    state.aliases[index].clear();
                    if self.tracked[index] {
                        let dead = matches!(statement.kind, StatementKind::StorageDead(_));
                        if dead && state.holdings[index] & MAY_BE_HELD != 0 {
                            if let Some(report) = report.as_deref_mut() {
                                report.push(format!(
                                    "{}: ends the storage of {}, which may still hold a reference (leaked)",
                                    at(),
                                    self.name(*local)
                                ));
                            }
                        }
                        state.holdings[index] = emptied(state.holdings[index]);
                        kill_aliases(&mut state.aliases, *local);
                    }
                }
                StatementKind::Assign(place, rvalue) => {
                    let touches = statement_touches(statement);
                    self.apply(state, &touches, &at, &mut report);
                    if let Some(dest) = place.as_local() {
                        state.aliases[dest.0 as usize] = self.rvalue_aliases(state, dest, rvalue);
                    }
                }
                StatementKind::Destructure { source, parts, .. } => {
                    let touches = statement_touches(statement);
                    self.apply(state, &touches, &at, &mut report);
                    let source_aliases = state.aliases[source.0 as usize].clone();
                    for (_, part) in parts {
                        state.aliases[part.0 as usize] = source_aliases.clone();
                    }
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
                self.check_raise(&state.holdings, &at, report);
            }
        }
        match &terminator.kind {
            TerminatorKind::Drop { place, .. } if place.projections.is_empty() => {
                let index = place.local.0 as usize;
                if self.tracked[index] {
                    if state.holdings[index] & MAY_BE_EMPTY != 0 {
                        if let Some(report) = report.as_deref_mut() {
                            report.push(format!(
                                "{}: releases {}, which may hold no reference there (released twice, or never written)",
                                at(),
                                self.name(place.local)
                            ));
                        }
                    }
                    state.holdings[index] = emptied(state.holdings[index]);
                    kill_aliases(&mut state.aliases, place.local);
                }
            }
            TerminatorKind::Call {
                callee,
                arguments,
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
                        self.check_raise(&state.holdings, &at, report);
                    }
                }
                self.apply(state, &write, &at, &mut report);
                if let Some(dest) = destination.as_local() {
                    let mut result_aliases = Vec::new();
                    // A reference returned by a non-composer call may alias whatever reference
                    // or aliased value was passed in (e.g. `peek(&l)`). Composer slot operations
                    // (`KeepValue`, `StoreSlot`) move the value into the composition's own slot
                    // and return a reference to that slot, not to the moved local.
                    if matches!(self.body.locals[dest].ty, Type::Reference { .. })
                        && !matches!(callee, Callee::Composer(_))
                    {
                        // Under Prism's borrow elision rules, a method's returned reference
                        // borrows only from its receiver (`arguments[0]`), not from its other
                        // arguments.
                        let has_receiver = match callee {
                            Callee::Function(path) => path.receiver.is_some(),
                            Callee::Dispatched(_) => true,
                            _ => false,
                        };
                        let borrowed_arguments = if has_receiver && !arguments.is_empty() {
                            &arguments[..1]
                        } else {
                            arguments.as_slice()
                        };
                        for argument in borrowed_arguments {
                            if let Some(place) = argument.place() {
                                let by_reference = matches!(
                                    place.ty(self.body, self.types),
                                    Type::Reference { .. }
                                );
                                if by_reference || !state.aliases[place.local.0 as usize].is_empty()
                                {
                                    self.collect_place_aliases(
                                        state,
                                        place,
                                        by_reference,
                                        &mut result_aliases,
                                    );
                                }
                            }
                        }
                    } else if matches!(
                        callee,
                        Callee::Builtin(builtin) if shares_out_an_element(*builtin)
                    ) && self.body.is_lent(dest)
                    {
                        if let Some(place) = arguments.first().and_then(Operand::place) {
                            self.collect_place_aliases(state, place, true, &mut result_aliases);
                        }
                    }
                    state.aliases[dest.0 as usize] = result_aliases;
                }
            }
            TerminatorKind::Return => {
                if let Some(report) = report.as_deref_mut() {
                    for (index, holding) in state.holdings.iter().enumerate() {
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
                if let TerminatorKind::Remembered { destination, .. } = kind {
                    if let Some(dest) = destination.as_local() {
                        state.aliases[dest.0 as usize].clear();
                    }
                }
            }
        }
    }

    /// The state along the edge from `block` to `successor`: a switch on a drop flag keeps,
    /// on each edge, only what the flag's value there allows of the local it guards.
    fn edge(&self, block: BlockId, successor: BlockId, state: &mut CheckState) {
        if let Some((local, null)) = self.tag_switch(block) {
            if null == successor && self.tracked[local.0 as usize] {
                state.holdings[local.0 as usize] = nulled(state.holdings[local.0 as usize]);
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
            state.holdings[index] &= FLAG_UNSET;
        } else if set && !unset {
            state.holdings[index] &= FLAG_SET;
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
    let mut entry: Vec<Option<CheckState>> = vec![None; count];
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
                    for (old, new) in existing.holdings.iter_mut().zip(along.holdings) {
                        if *old | new != *old {
                            *old |= new;
                            changed = true;
                        }
                    }
                    for (old, new) in existing.aliases.iter_mut().zip(along.aliases) {
                        if union_aliases(old, &new) {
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
/// Whether `local`, when it is not the root of a place reached through a reference, is
/// changed by `statement`: written whole or in part, moved out of, or taken apart.
fn statement_changes(statement: &Statement, local: LocalId) -> bool {
    let rooted =
        |place: &Place| place.local == local && !place.projections.contains(&Projection::Deref);
    match &statement.kind {
        StatementKind::Assign(place, rvalue) => {
            rooted(place) || rvalue_moves(rvalue).into_iter().any(rooted)
        }
        StatementKind::Destructure { source, parts, .. } => {
            *source == local || parts.iter().any(|(_, part)| *part == local)
        }
        _ => false,
    }
}

/// [`statement_changes`] for a terminator: a move by a call, a call's destination, a drop, a
/// remembered value.
fn terminator_changes(terminator: &TerminatorKind, local: LocalId) -> bool {
    let rooted =
        |place: &Place| place.local == local && !place.projections.contains(&Projection::Deref);
    match terminator {
        TerminatorKind::Call {
            arguments,
            destination,
            ..
        } => {
            rooted(destination)
                || arguments
                    .iter()
                    .any(|argument| matches!(argument, Operand::Move(place, _) if rooted(place)))
        }
        TerminatorKind::Drop { place, .. } => rooted(place),
        TerminatorKind::Remembered { destination, .. } => rooted(destination),
        _ => false,
    }
}

/// Whether every projection of `source` is the contents of a share, a `val` field or a
/// payload: the checker's own reading of D5's paths.
fn simply_stable_path(file: &MirFile, body: &Body, source: &Place) -> bool {
    let mut ty = body.locals[source.local].ty.clone();
    for projection in &source.projections {
        let stable = match (projection, &ty) {
            (Projection::Deref, Type::Rc(contents)) => file.types.is_class_contents(contents),
            (Projection::Field(index), Type::Struct { id, .. }) => {
                match file
                    .types
                    .struct_fields(id)
                    .and_then(|fields| fields.get(*index))
                {
                    Some((_, is_var, _)) => !*is_var,
                    None => false,
                }
            }
            (Projection::Payload, Type::Nullable(_)) => true,
            (Projection::VariantField { .. }, Type::Enum { .. }) => true,
            _ => false,
        };
        if !stable {
            return false;
        }
        match crate::types::projection_type(&ty, *projection, &file.types) {
            Some(next) => ty = next,
            None => return false,
        }
    }
    true
}

/// Whether `root` is a lent argument or an owned capture that nothing of the body changes: the
/// checker's own reading of D5's roots (a) and (b).
fn simply_lives_for_the_body(body: &Body, root: LocalId) -> bool {
    let index = root.0 as usize;
    let first_capture = body.argument_count + 1;
    let owned_capture = index >= first_capture
        && index < first_capture + body.capture_count
        && body.capture_modes.get(index - first_capture) == Some(&CaptureMode::Owned);
    (is_lent_argument(body, root) || owned_capture)
        && !body.blocks.iter().any(|(_, data)| {
            data.statements
                .iter()
                .any(|statement| statement_changes(statement, root))
                || terminator_changes(&data.terminator.kind, root)
        })
}

/// The checker's own reading of D5, by scans of the whole body: whether the lent `local`,
/// written at `write` by an uncounted copy of `source`, is a copy of a stable place.
///
/// The path must be stable (the contents of a share, `val` fields, payloads). Then either the
/// root lives unchanged for the whole body (a lent argument, an owned capture, never written
/// or moved), or the lent local's one other mention is as the argument a call of the write's
/// run lends, and the root is a local of the body that nothing exposes and nothing changes
/// from the write to the call, the call included.
fn simply_stable(
    file: &MirFile,
    body: &Body,
    local: LocalId,
    source: &Place,
    write: (BlockId, usize),
    runs: &[Vec<BlockId>],
    run_of: &[(usize, usize)],
) -> bool {
    // A copy of a lent temporary that has no other use is that temporary under another name
    // (a receiver's upcast): the place is what the first of them copies, and the use is the
    // last one's.
    let copy_of = |lent: LocalId| -> Option<(&Place, (BlockId, usize))> {
        let mut found = None;
        for (block, data) in body.blocks.iter() {
            for (index, statement) in data.statements.iter().enumerate() {
                if let StatementKind::Assign(place, rvalue) = &statement.kind {
                    if place.as_local() == Some(lent) {
                        match &**rvalue {
                            Rvalue::Use(Operand::Copy(copied, _))
                            | Rvalue::Subtype(Operand::Copy(copied, _))
                            | Rvalue::Box(Operand::Copy(copied, _))
                            | Rvalue::WrapNullable(Operand::Copy(copied, _))
                                if found.is_none() && is_counted(&copied.ty(body, &file.types)) =>
                            {
                                found = Some((copied, (block, index)));
                            }
                            _ => return None,
                        }
                    }
                }
            }
        }
        found
    };
    let single_use = |lent: LocalId| -> Option<(BlockId, usize)> {
        let uses: Vec<(BlockId, usize, Touch)> = mentions(body, lent)
            .into_iter()
            .filter(|(_, _, touch)| *touch != Touch::Write)
            .collect();
        match uses.as_slice() {
            [(block, index, Touch::Use)] => Some((*block, *index)),
            _ => None,
        }
    };
    let (mut source, mut write) = (source, write);
    while let Some(from) = source.as_local() {
        if !body.is_lent(from) || is_lent_argument(body, from) || single_use(from) != Some(write) {
            break;
        }
        match copy_of(from) {
            Some((copied, at)) => {
                source = copied;
                write = at;
            }
            None => return false,
        }
    }
    let mut local = local;
    while let Some((block, index)) = single_use(local) {
        let next = match body.blocks[block].statements.get(index) {
            Some(Statement {
                kind: StatementKind::Assign(place, rvalue),
                ..
            }) => match (&**rvalue, place.as_local()) {
                (
                    Rvalue::Use(Operand::Copy(copied, _))
                    | Rvalue::Subtype(Operand::Copy(copied, _))
                    | Rvalue::Box(Operand::Copy(copied, _))
                    | Rvalue::WrapNullable(Operand::Copy(copied, _)),
                    Some(next),
                ) if copied.as_local() == Some(local)
                    && body.is_lent(next)
                    && is_counted(&copied.ty(body, &file.types)) =>
                {
                    next
                }
                _ => break,
            },
            _ => break,
        };
        local = next;
    }
    if !simply_stable_path(file, body, source) {
        return false;
    }
    let root = source.local;
    // A root that lives for the whole body.
    if simply_lives_for_the_body(body, root) {
        return true;
    }
    // A local root, stable from the write to the one call the lent local is lent to.
    if !matches!(
        body.locals[root].kind,
        LocalKind::User | LocalKind::Temporary
    ) {
        return false;
    }
    let exposed = body.blocks.iter().any(|(_, data)| {
        data.statements
            .iter()
            .any(|statement| match &statement.kind {
                StatementKind::Assign(_, rvalue) => match &**rvalue {
                    Rvalue::Borrow {
                        mutable: true,
                        place,
                        ..
                    } => place.local == root,
                    Rvalue::Closure { captures, .. } => captures.iter().any(|capture| {
                        matches!(capture, Capture::Borrowed(place) | Capture::Pointer(place)
                        if place.local == root)
                    }),
                    _ => false,
                },
                _ => false,
            })
    });
    if exposed {
        return false;
    }
    // A lent root must itself live for the whole body, as a copy of a place that does: a fused
    // temporary's window ends at the first code point.
    if body.is_lent(root) {
        let writes: Vec<&Place> = body
            .blocks
            .iter()
            .flat_map(|(_, data)| data.statements.iter())
            .filter_map(|statement| match &statement.kind {
                StatementKind::Assign(place, rvalue) if place.as_local() == Some(root) => {
                    match &**rvalue {
                        Rvalue::Use(Operand::Copy(copied, _))
                        | Rvalue::Subtype(Operand::Copy(copied, _)) => Some(copied),
                        _ => None,
                    }
                }
                _ => None,
            })
            .collect();
        let [copied] = writes.as_slice() else {
            return false;
        };
        let written_elsewhere = mentions(body, root)
            .iter()
            .filter(|(_, _, touch)| matches!(touch, Touch::Write | Touch::WriteNull))
            .count()
            != 1;
        if written_elsewhere
            || !simply_stable_path(file, body, copied)
            || !simply_lives_for_the_body(body, copied.local)
        {
            return false;
        }
    }
    let uses: Vec<(BlockId, usize, Touch)> = mentions(body, local)
        .into_iter()
        .filter(|(_, _, touch)| *touch != Touch::Write)
        .collect();
    let [(call_block, call_index, Touch::Use)] = uses.as_slice() else {
        return false;
    };
    let data = &body.blocks[*call_block];
    if *call_index != data.statements.len() {
        return false;
    }
    let lends = match &data.terminator.kind {
        call @ TerminatorKind::Call { arguments, .. } => {
            arguments.iter().enumerate().any(|(position, argument)| {
                matches!(argument, Operand::Copy(place, _) if place.as_local() == Some(local))
                    && lends_argument(call, position)
            }) && arguments
                .iter()
                .filter(|argument| argument.place().is_some_and(|place| place.local == local))
                .count()
                == 1
        }
        _ => false,
    };
    if !lends || terminator_changes(&data.terminator.kind, root) {
        return false;
    }
    // Nothing changes the root from the write to the call, in one run.
    let (run_index, write_position) = run_of[write.0 .0 as usize];
    let (call_run, call_position) = run_of[call_block.0 as usize];
    if call_run != run_index || (call_position, *call_index) <= (write_position, write.1) {
        return false;
    }
    for (position, block) in runs[run_index]
        .iter()
        .enumerate()
        .skip(write_position)
        .take(call_position - write_position + 1)
    {
        let data = &body.blocks[*block];
        for (index, statement) in data.statements.iter().enumerate() {
            let after_write = (position, index) > (write_position, write.1);
            if after_write && statement_changes(statement, root) {
                return false;
            }
        }
        if position < call_position && terminator_changes(&data.terminator.kind, root) {
            return false;
        }
    }
    true
}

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
        // A lent argument is the caller's for the whole call (D3): nothing the body does to it
        // is a rule's to re-derive, but that it is never written, released or moved into an
        // owned position.
        if is_lent_argument(body, local) {
            for (block, index, touch) in mentions(body, local) {
                let is_drop = index == body.blocks[block].statements.len()
                    && matches!(
                        body.blocks[block].terminator.kind,
                        TerminatorKind::Drop { .. }
                    );
                match touch {
                    Touch::Move if !is_drop => violations.push(format!(
                        "bb{}[{}] moves the lent {} into an owned position",
                        block.0, index, name
                    )),
                    Touch::Write | Touch::WriteNull => violations.push(format!(
                        "bb{}[{}] writes the lent argument {}",
                        block.0, index, name
                    )),
                    _ => {}
                }
            }
            continue;
        }
        let mut found = mentions(body, local);
        // A borrow of the lent local held by a temporary is used for it: the borrow's uses are
        // the lent local's (an argument `&(_t as payload)` read by a built-in).
        let aliases: Vec<LocalId> = body
            .blocks
            .iter()
            .flat_map(|(_, data)| data.statements.iter())
            .filter_map(|statement| match &statement.kind {
                StatementKind::Assign(place, rvalue) => match &**rvalue {
                    Rvalue::Borrow {
                        place: borrowed, ..
                    } if borrowed.local == local => place.as_local(),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        for alias in &aliases {
            found.extend(
                mentions(body, *alias)
                    .into_iter()
                    .filter(|(_, _, touch)| *touch != Touch::Write)
                    .map(|(block, index, _)| (block, index, Touch::Use)),
            );
        }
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
        // An uncounted copy (a fused share), a known immediate, or the element of a built-in
        // that gives it without a count.
        let written = match body.blocks[*write_block].statements.get(*write_index) {
            Some(write) => matches!(&write.kind, StatementKind::Assign(_, rvalue)
                if matches!(
                    &**rvalue,
                    Rvalue::Use(Operand::Copy(..))
                        | Rvalue::Subtype(Operand::Copy(..))
                        | Rvalue::Box(Operand::Copy(..))
                        | Rvalue::WrapNullable(Operand::Copy(..))
                ) || is_known_immediate(body, &file.types, rvalue)),
            None => matches!(&body.blocks[*write_block].terminator.kind,
                TerminatorKind::Call { callee: Callee::Builtin(builtin), .. }
                    if shares_out_an_element(*builtin)),
        };
        if !written {
            violations.push(format!(
                "bb{}[{}] writes the lent {} other than by an uncounted copy, an immediate or a lent element",
                write_block.0, write_index, name
            ));
            continue;
        }
        // R1 (D5): a copy of a stable place needs no window without code, re-derived by scans
        // of the whole body. A word made from a known immediate owns nothing, wherever it is
        // used.
        if let Some(Statement {
            kind: StatementKind::Assign(_, rvalue),
            ..
        }) = body.blocks[*write_block].statements.get(*write_index)
        {
            if is_known_immediate(body, &file.types, rvalue) {
                continue;
            }
            if let Rvalue::Use(Operand::Copy(source, _))
            | Rvalue::Subtype(Operand::Copy(source, _))
            | Rvalue::Box(Operand::Copy(source, _))
            | Rvalue::WrapNullable(Operand::Copy(source, _)) = &**rvalue
            {
                if is_counted(&source.ty(body, &file.types))
                    && simply_stable(
                        file,
                        body,
                        local,
                        source,
                        (*write_block, *write_index),
                        &runs,
                        &run_of,
                    )
                {
                    continue;
                }
            }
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

    #[test]
    fn alias_roots_resolves_multi_hop_chains_in_descending_block_order_and_propagates_borrows() {
        let mut file = counted_file();
        let body = &mut file.bodies[BodyId(0)];
        let owner = body
            .locals
            .alloc(local(Type::String, LocalKind::User, None));
        let hop1 = body
            .locals
            .alloc(local(Type::String, LocalKind::Temporary, None));
        let hop2 = body
            .locals
            .alloc(local(Type::String, LocalKind::Temporary, None));
        let hop3 = body
            .locals
            .alloc(local(Type::String, LocalKind::Temporary, None));
        let borrow = body.locals.alloc(local(
            Type::Reference {
                mutable: false,
                inner: Box::new(Type::String),
            },
            LocalKind::Temporary,
            None,
        ));
        body.blocks = Default::default();
        // Later hops live in lower-numbered blocks so a 1-hop BlockId-order pass would truncate.
        body.blocks.alloc(BasicBlock {
            statements: vec![
                statement(StatementKind::Assign(
                    Place::local(hop3),
                    Box::new(Rvalue::Use(Operand::Copy(
                        Place::local(hop2),
                        Span::default(),
                    ))),
                )),
                statement(StatementKind::Assign(
                    Place::local(borrow),
                    Box::new(Rvalue::Borrow {
                        mutable: false,
                        origin: crate::mir::BorrowOrigin::Written,
                        place: Place::local(hop3),
                    }),
                )),
            ],
            terminator: terminator(TerminatorKind::Return),
        });
        body.blocks.alloc(BasicBlock {
            statements: vec![statement(StatementKind::Assign(
                Place::local(hop2),
                Box::new(Rvalue::Use(Operand::Copy(
                    Place::local(hop1),
                    Span::default(),
                ))),
            ))],
            terminator: terminator(TerminatorKind::Goto(BlockId(0))),
        });
        body.blocks.alloc(BasicBlock {
            statements: vec![statement(StatementKind::Assign(
                Place::local(hop1),
                Box::new(Rvalue::Use(Operand::Copy(
                    Place::local(owner),
                    Span::default(),
                ))),
            ))],
            terminator: terminator(TerminatorKind::Goto(BlockId(1))),
        });
        let mut lent = vec![false; body.locals.len()];
        lent[hop1.0 as usize] = true;
        lent[hop2.0 as usize] = true;
        lent[hop3.0 as usize] = true;
        let (roots, blocked) = alias_roots(body, &lent, &[]);
        assert_eq!(alias_root(&roots, hop1), owner);
        assert_eq!(alias_root(&roots, hop2), owner);
        assert_eq!(alias_root(&roots, hop3), owner);
        assert!(
            blocked[owner.0 as usize],
            "borrow on lent hop3 must block owner"
        );
    }
}
