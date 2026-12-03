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
use std::cell::RefCell;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// Whether a value of `ty` is one reference the pass counts (D1 of `count-optimizer`, D3 of
/// `shared-function-values`): a class value or a user's share (`Rc<_>`), a string, an array, a
/// function value, a word (`Any`, an interface value, a class's type parameter, a function's
/// bounded one), or the nullable of one. Every other type that needs a drop is single-owner,
/// and the pass never touches its drops.
///
/// A type a call declares for a parameter is read as its body has it: a class type as the
/// share of its contents, an interface type and a class's type parameter as the word they are
/// lowered to (`Type::lowered_classes`), so that a caller and its callee decide alike what is
/// lent (D3).
#[inline]
pub fn is_counted(mut ty: &Type) -> bool {
    while let Type::Nullable(inner) = ty {
        ty = inner;
    }
    matches!(
        ty,
        Type::Rc(_)
            | Type::Class { .. }
            | Type::Interface { .. }
            | Type::String
            | Type::Any
            | Type::WordArray
            | Type::IntArray
            | Type::Fn { .. }
    ) || matches!(ty, Type::Parameter(parameter) if parameter.is_class_parameter() || parameter.is_word)
}

/// Where a closure body's objects are built (D2 and D9 of `shared-function-values`): the
/// type-level twin of `LayoutTable::environment_layout` and `capture_records`, so `prism-mir`
/// needs no layouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosurePlace {
    /// No captures: one static object in data.
    Static,
    /// Only borrowed (`Shared` or `Mutable`) captures: built in the frame, marked `BORROWING`,
    /// owns nothing, never promoted.
    Borrowing,
    /// Part closure (D11 of `shared-function-values`, D-024): allocated directly on the heap
    /// with `PART_BIT` and `PART_FLAG` set, capture 0 being its uncounted owner reference.
    Part,
    /// At least one `Owned` capture, and every capture is describable by the closure table's
    /// records: built in the frame, promoted on share. `counts` is `true` when at least one
    /// capture owns a counted value that must be released on discard.
    Described { counts: bool },
    /// At least one capture cannot be described by the closure table's records (a single-owner
    /// value, an enum, a tagged nullable, etc.): allocated directly on the heap at construction.
    Heap,
}

/// Maximum struct-nesting depth walked when describing captures, matching
/// `prism_codegen::layout::MAXIMUM_DEPTH`.
pub const MAXIMUM_CAPTURE_DEPTH: usize = 256;

/// Type-level twin of `LayoutTable::capture_records`: `Some(counts)` when an owned capture of
/// type `ty` is described by capture records (`counts == true` if the capture owns a counted
/// object/string/word that must be released on discard and retained on promotion), or `None`
/// when the closure keeps generated glue and allocates on the heap.
fn describe_capture_type(ty: &Type, types: &TypeTable, depth: usize) -> Option<bool> {
    match ty {
        Type::Unit
        | Type::Bool
        | Type::Byte
        | Type::Short
        | Type::Int
        | Type::Char
        | Type::EnumClass(_)
        | Type::Long
        | Type::Float
        | Type::Double
        | Type::Reference { .. } => Some(false),
        Type::String | Type::Rc(_) | Type::WordArray | Type::IntArray | Type::Fn { .. } => {
            Some(true)
        }
        ty if ty.is_word_value() || ty.is_counted_reference() || ty.is_function_value() => {
            Some(true)
        }
        Type::Nullable(inner) if matches!(**inner, Type::Rc(_)) => Some(true),
        Type::Struct { id, arguments }
            if depth < MAXIMUM_CAPTURE_DEPTH
                && !types.is_class(id)
                && types.is_copy(ty)
                && !types.has_equality_operator(ty) =>
        {
            let fields = types.instantiated_fields(id, arguments)?;
            let mut counts = false;
            for (_, _, field_ty) in fields {
                counts |= describe_capture_type(&field_ty, types, depth + 1)?;
            }
            Some(counts)
        }
        _ => None,
    }
}

/// Where the closure body `id` of `file` builds its objects (D2 and D9 of
/// `shared-function-values`).
pub fn closure_place(file: &MirFile, id: BodyId) -> ClosurePlace {
    let closure = &file.bodies[id];
    if closure.is_part {
        return ClosurePlace::Part;
    }
    if closure.capture_count == 0 {
        return ClosurePlace::Static;
    }
    let held = (0..closure.capture_count)
        .any(|index| matches!(closure.capture_modes.get(index), Some(CaptureMode::Owned)));
    if !held {
        return ClosurePlace::Borrowing;
    }
    let mut counts = false;
    for index in 0..closure.capture_count {
        if closure.capture_modes.get(index) == Some(&CaptureMode::Owned) {
            let local = LocalId((closure.argument_count + 1 + index) as u32);
            match describe_capture_type(&closure.locals[local].ty, &file.types, 0) {
                Some(capture_counts) => counts |= capture_counts,
                None => return ClosurePlace::Heap,
            }
        }
    }
    ClosurePlace::Described { counts }
}

/// Classification of a single-write `Temporary | User` closure local of a body, shared by the
/// count pass and the backend lowering (D2 and D3 of `shared-function-values`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FrameClosureKind {
    /// Not a single-write frame or static closure local (or heap-allocated).
    #[default]
    None,
    /// Capture-free static closure, not mutably borrowed; marked lent.
    Static,
    /// Borrowing closure, not mutably borrowed and never moved to a non-lending position;
    /// marked lent.
    BorrowingLent,
    /// Borrowing closure moved to another local in the same frame; not lent (moves remain
    /// pointer moves, never promoted), drop and shadow record skipped.
    BorrowingMoved,
    /// Described owning closure with `counts == false`, not borrowed; built in a frame slot
    /// and marked lent (promoted on share, `framed = true` in `KeepValue`).
    DescribedUnowning,
    /// Described owning closure with `counts == true`, not borrowed; built in a frame slot,
    /// owns its captures (discarded on drop/unwind, `framed = true` in `KeepValue`,
    /// promoted-moved into other owned positions).
    DescribedOwning,
    /// Heap closure object returned by `ComposerOperation::KeepValue` (D10 of
    /// `shared-function-values`), not mutably borrowed: owned by the composition slot for the
    /// duration of the pass, marked lent (never dropped/recorded; sharing uses an inline retain).
    Kept,
}

impl FrameClosureKind {
    /// Whether this closure local is marked lent by the representation (never dropped, never
    /// recorded).
    #[inline]
    pub fn is_lent_closure(self) -> bool {
        matches!(
            self,
            FrameClosureKind::Static
                | FrameClosureKind::BorrowingLent
                | FrameClosureKind::DescribedUnowning
                | FrameClosureKind::Kept
        )
    }

    /// Whether this closure local is a described closure built in a stack slot of the frame.
    #[inline]
    pub fn is_described_framed(self) -> bool {
        matches!(
            self,
            FrameClosureKind::DescribedUnowning | FrameClosureKind::DescribedOwning
        )
    }

    /// Whether this closure local owns nothing on drop/unwind.
    #[inline]
    pub fn is_unowning(self) -> bool {
        matches!(
            self,
            FrameClosureKind::Static
                | FrameClosureKind::BorrowingLent
                | FrameClosureKind::BorrowingMoved
                | FrameClosureKind::DescribedUnowning
                | FrameClosureKind::Kept
        )
    }
}

/// Classifies every single-write `Temporary | User` closure local of `body`. Returns an empty
/// vector when the body has no eligible closure local (fast-pathing bodies without function
/// locals in O(|locals|) without touching any blocks).
pub fn classify_closure_locals(file: &MirFile, body: &Body) -> Vec<FrameClosureKind> {
    let has_fn_local = body.locals.iter().any(|(_, declaration)| {
        matches!(declaration.kind, LocalKind::Temporary | LocalKind::User)
            && matches!(declaration.ty, Type::Fn { .. })
    });
    if !has_fn_local {
        return Vec::new();
    }
    const WRITE_ONCE: u8 = 1 << 0;
    const WRITE_MANY: u8 = 1 << 1;
    const BORROWED: u8 = 1 << 2;
    const MUTABLY_BORROWED: u8 = 1 << 3;
    const MOVED_NON_LENDING: u8 = 1 << 4;

    #[inline]
    fn record_write(flags: &mut [u8], local: LocalId) -> u8 {
        let slot = local.0 as usize;
        let previous = flags[slot];
        flags[slot] = if previous & WRITE_ONCE != 0 {
            previous | WRITE_MANY
        } else {
            previous | WRITE_ONCE
        };
        previous
    }

    let local_count = body.locals.len();
    let mut flags = vec![0u8; local_count];
    let mut candidates: Vec<(LocalId, BodyId)> = Vec::new();
    let mut kept_candidates: Vec<LocalId> = Vec::new();

    for (_, data) in body.blocks.iter() {
        for statement in &data.statements {
            match &statement.kind {
                StatementKind::Assign(place, rvalue) => {
                    if place.projections.is_empty() {
                        let previous = record_write(&mut flags, place.local);
                        if previous & WRITE_ONCE == 0 {
                            if let Rvalue::Closure { body: closure, .. } = &**rvalue {
                                if matches!(
                                    body.locals[place.local].kind,
                                    LocalKind::Temporary | LocalKind::User
                                ) {
                                    candidates.push((place.local, *closure));
                                }
                            }
                        }
                    }
                    match &**rvalue {
                        Rvalue::Borrow {
                            mutable, place: of, ..
                        } => {
                            let bit = if *mutable {
                                BORROWED | MUTABLY_BORROWED
                            } else {
                                BORROWED
                            };
                            flags[of.local.0 as usize] |= bit;
                        }
                        Rvalue::Closure {
                            body: closure,
                            captures,
                        } => {
                            let modes = &file.bodies[*closure].capture_modes;
                            for (index, capture) in captures.iter().enumerate() {
                                match capture {
                                    Capture::Owned(operand) => {
                                        visit_operand_move(operand, &mut |local| {
                                            flags[local.0 as usize] |= MOVED_NON_LENDING;
                                        });
                                    }
                                    Capture::Borrowed(of) => {
                                        let mutable = modes.get(index).is_none_or(|mode| {
                                            *mode == crate::CaptureMode::Mutable
                                        });
                                        let bit = if mutable {
                                            BORROWED | MUTABLY_BORROWED
                                        } else {
                                            BORROWED
                                        };
                                        flags[of.local.0 as usize] |= bit;
                                    }
                                }
                            }
                        }
                        other => {
                            visit_rvalue_moves(other, |local| {
                                flags[local.0 as usize] |= MOVED_NON_LENDING;
                            });
                        }
                    }
                }
                StatementKind::Destructure { source, parts, .. } => {
                    flags[source.0 as usize] |= MOVED_NON_LENDING;
                    for (_, target) in parts {
                        record_write(&mut flags, *target);
                    }
                }
                StatementKind::WriteOut { value, .. } => {
                    visit_operand_move(value, &mut |local| {
                        flags[local.0 as usize] |= MOVED_NON_LENDING;
                    });
                }
                _ => {}
            }
        }
        match &data.terminator.kind {
            call @ TerminatorKind::Call {
                callee,
                arguments,
                destination,
                ..
            } => {
                if destination.projections.is_empty() {
                    let previous = record_write(&mut flags, destination.local);
                    if previous & WRITE_ONCE == 0
                        && matches!(callee, Callee::Composer(ComposerOperation::KeepValue(_)))
                        && matches!(
                            body.locals[destination.local].kind,
                            LocalKind::Temporary | LocalKind::User
                        )
                        && matches!(body.locals[destination.local].ty, Type::Fn { .. })
                    {
                        kept_candidates.push(destination.local);
                    }
                }
                for (position, argument) in arguments.iter().enumerate() {
                    if !lends_argument(call, position) {
                        visit_operand_move(argument, &mut |local| {
                            flags[local.0 as usize] |= MOVED_NON_LENDING;
                        });
                    }
                }
            }
            TerminatorKind::ProtectedCall {
                body: callee_id,
                captures,
                result_slot,
                return_slot,
                ..
            } => {
                let callee_modes = file
                    .bodies
                    .get(*callee_id)
                    .map(|b| b.capture_modes.as_slice())
                    .unwrap_or(&[]);
                for (i, capture) in captures.iter().enumerate() {
                    let bit = if callee_modes.get(i) == Some(&CaptureMode::Mutable) {
                        BORROWED | MUTABLY_BORROWED
                    } else {
                        BORROWED
                    };
                    flags[capture.local.0 as usize] |= bit;
                }
                if let Some(slot) = result_slot {
                    record_write(&mut flags, *slot);
                    flags[slot.0 as usize] |= BORROWED | MUTABLY_BORROWED;
                }
                if let Some(slot) = return_slot {
                    record_write(&mut flags, *slot);
                    flags[slot.0 as usize] |= BORROWED | MUTABLY_BORROWED;
                }
            }
            TerminatorKind::Remembered { destination, .. } => {
                if destination.projections.is_empty() {
                    record_write(&mut flags, destination.local);
                }
            }
            TerminatorKind::SwitchInt { value, .. } => {
                visit_operand_move(value, &mut |local| {
                    flags[local.0 as usize] |= MOVED_NON_LENDING;
                });
            }
            _ => {}
        }
    }

    if candidates.is_empty() && kept_candidates.is_empty() {
        return Vec::new();
    }
    let mut kinds = vec![FrameClosureKind::None; local_count];
    let mut any = false;
    for (local, closure_id) in candidates {
        let slot = local.0 as usize;
        let state = flags[slot];
        if state & (WRITE_ONCE | WRITE_MANY) != WRITE_ONCE {
            continue;
        }
        let kind = match closure_place(file, closure_id) {
            ClosurePlace::Static if state & MUTABLY_BORROWED == 0 => FrameClosureKind::Static,
            ClosurePlace::Borrowing if state & MUTABLY_BORROWED == 0 => {
                if state & MOVED_NON_LENDING != 0 {
                    FrameClosureKind::BorrowingMoved
                } else {
                    FrameClosureKind::BorrowingLent
                }
            }
            ClosurePlace::Described { counts: false } if state & BORROWED == 0 => {
                FrameClosureKind::DescribedUnowning
            }
            ClosurePlace::Described { counts: true } if state & BORROWED == 0 => {
                FrameClosureKind::DescribedOwning
            }
            _ => FrameClosureKind::None,
        };
        if kind != FrameClosureKind::None {
            kinds[slot] = kind;
            any = true;
        }
    }
    for local in kept_candidates {
        let slot = local.0 as usize;
        let state = flags[slot];
        if state & (WRITE_ONCE | WRITE_MANY) == WRITE_ONCE && state & MUTABLY_BORROWED == 0 {
            kinds[slot] = FrameClosureKind::Kept;
            any = true;
        }
    }
    if any {
        kinds
    } else {
        Vec::new()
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

/// Whether external `name`'s argument at `index` is a function value or modifier lent to the
/// runtime entry: the composable-content entries (`prism_compose_start_composable`,
/// `prism_compose_set_composable`, `prism_ui_run_app`'s `content`), handler/effect/toolkit
/// registration entries (`prism_compose_side_effect`, `prism_ui_register_*`, `prism_ui_run_app`'s
/// `elementMeasurer` and `listMaker`), which take ownership via a promoting `FunctionValue::share`
/// (or match an existing handler by word), and `prism_ui_set_modifier`, which borrows the
/// `Modifier` object and retains a share only when the node's modifier changes.
#[inline]
pub fn external_lent_argument(name: &str, index: usize) -> bool {
    matches!(
        (name, index),
        ("prism_compose_start_composable", 0)
            | ("prism_compose_set_composable", 1)
            | ("prism_compose_side_effect", 1)
            | ("prism_ui_set_modifier", 1)
            | ("prism_ui_register_text", 0)
            | ("prism_ui_register_measure_policy", 0)
            | ("prism_ui_register_node_measure_policy", 0)
            | ("prism_ui_run_app", 3..=5)
            | ("prism_rt_weak_make_word", 0)
            | ("prism_rt_weak_read_word", 0)
    )
}

/// Whether a call of `callee` may lend any of its arguments: Prism bodies (D3), the array
/// built-ins whose element parameter is lent (`WordArray.set` and `WordArray.fill`, D6), and
/// the runtime externals that take counted values lent ([`external_lent_argument`]).
pub fn may_lend_arguments(callee: &Callee) -> bool {
    follows_conventions(callee)
        || matches!(
            callee,
            Callee::Builtin(BuiltinFunction::ArraySet | BuiltinFunction::ArrayFill)
        )
        || matches!(
            callee,
            Callee::External(path)
                if matches!(
                    path.name.as_str(),
                    "prism_compose_start_composable"
                        | "prism_compose_set_composable"
                        | "prism_compose_side_effect"
                        | "prism_ui_set_modifier"
                        | "prism_ui_register_text"
                        | "prism_ui_register_measure_policy"
                        | "prism_ui_register_node_measure_policy"
                        | "prism_ui_run_app"
                        | "prism_rt_weak_make_word"
                        | "prism_rt_weak_read_word"
                )
        )
}

/// Whether a parameter declared `ty` by a callee called with `type_arguments` is of a counted
/// type, as the callee's body, or its instance for those arguments, has it, without allocating
/// a substituted [`Type`].
#[inline]
fn counted_parameter(mut ty: &Type, type_arguments: &[Type]) -> bool {
    if type_arguments.is_empty() {
        return is_counted(ty);
    }
    while let Type::Nullable(inner) = ty {
        ty = inner;
    }
    match ty {
        Type::Parameter(parameter) => type_arguments
            .get(parameter.index as usize)
            .map_or_else(|| is_counted(ty), is_counted),
        other => is_counted(other),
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
        Callee::Builtin(BuiltinFunction::FunctionEquals) => index == 1,
        Callee::External(path) => external_lent_argument(&path.name, index),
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
        | BuiltinFunction::CellAllocate
        | BuiltinFunction::Unbox
        | BuiltinFunction::ObjectAllocate { .. }
        | BuiltinFunction::ArrayNew => RunsNoCode,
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
        BuiltinFunction::IterationList
        | BuiltinFunction::Throw
        | BuiltinFunction::MaterializeError
        | BuiltinFunction::ReRaise => RunsCode,
        BuiltinFunction::EnumName
        | BuiltinFunction::EnumOrdinal
        | BuiltinFunction::EnumHash
        | BuiltinFunction::EnumCompare
        | BuiltinFunction::EnumValueOf
        | BuiltinFunction::FunctionText
        | BuiltinFunction::FunctionHash
        | BuiltinFunction::FunctionEquals => RunsNoCode,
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
        TerminatorKind::Drop { .. }
        | TerminatorKind::Remembered { .. }
        | TerminatorKind::ProtectedCall { .. } => true,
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
        TerminatorKind::ProtectedCall {
            normal,
            exits,
            on_error,
            ..
        } => {
            if let Some(normal) = normal {
                visit(*normal);
            }
            for (_, target) in exits {
                visit(*target);
            }
            visit(*on_error);
        }
        TerminatorKind::Return | TerminatorKind::Unreachable => {}
    }
}

/// The single block continued directly after `terminator` in the same run, without allocating a
/// successor list.
#[inline]
fn continued_successor(terminator: &TerminatorKind, continued: &[bool]) -> Option<BlockId> {
    match terminator {
        TerminatorKind::Goto(successor)
        | TerminatorKind::Drop {
            target: successor, ..
        }
        | TerminatorKind::Call {
            target: Some(successor),
            ..
        } if continued[successor.0 as usize] => Some(*successor),
        _ => None,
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
        while let Some(next) = continued_successor(&body.blocks[block].terminator.kind, &continued)
        {
            block = next;
            run.push(block);
        }
        runs.push(run);
    }
    runs
}

/// Sentinel for "no parent local" in compact `u32` tables.
const NO_LOCAL: LocalId = LocalId(u32::MAX);

/// What the count pass decides for one body (D2 and R3 of `count-optimizer`), read in place by
/// the lowering and the shadow plan without copying the body.
///
/// Each table is empty when no decision of its kind was made for the body, so checking it costs
/// one branch on bodies where the rule did not fire.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BodyCounts {
    /// Locals that hold a reference without a count (D2): lent arguments, fused temporaries,
    /// lent arguments and locals from stable places, known immediates, and lent static,
    /// borrowing or unowning framed closure locals.
    pub lent: Vec<bool>,
    /// Temporaries (each written once in the body) whose `Rvalue::Share` of a whole local is
    /// lowered as a move (R3, last-use moves).
    pub handed_shares: Vec<bool>,
    /// Blocks whose `TerminatorKind::Drop` is paired with a last-use move and lowered as a
    /// `Goto` (R3).
    pub skipped_drops: Vec<bool>,
    /// Single-write frame or static closure locals of the body (empty when none).
    pub closure_locals: Vec<FrameClosureKind>,
    /// Locals that may hold a borrowing closure (empty when none): any local written a
    /// `ClosurePlace::Borrowing` closure, and any frame local that receives it via a
    /// frame-local share or transfer (Group-3 bridge until Group 4 replaces `Plain` with
    /// `inline`).
    pub borrowing_locals: Vec<bool>,
    /// Temporary function-typed locals written once by `Rvalue::Share` and used exclusively as
    /// `Callee::Value(local)` (plus whole `Drop`): holding a count across a synchronous call
    /// without escaping, so codegen retains heap closures inline without promoting frame or
    /// borrowing closures.
    pub callee_hold_locals: Vec<bool>,
}

impl BodyCounts {
    /// Whether `local` may hold a borrowing closure in this frame.
    #[inline]
    pub fn is_borrowing_local(&self, local: LocalId) -> bool {
        self.borrowing_locals
            .get(local.0 as usize)
            .copied()
            .unwrap_or(false)
    }

    /// Whether `local` is a non-escaping temporary holding a callee function value across one
    /// synchronous call.
    #[inline]
    pub fn is_callee_hold(&self, local: LocalId) -> bool {
        self.callee_hold_locals
            .get(local.0 as usize)
            .copied()
            .unwrap_or(false)
    }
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

    /// The frame/static closure classification of `local`.
    #[inline]
    pub fn closure_kind(&self, local: LocalId) -> FrameClosureKind {
        self.closure_locals
            .get(local.0 as usize)
            .copied()
            .unwrap_or(FrameClosureKind::None)
    }

    /// Whether `local` is a described closure built in a frame stack slot (`counts` either
    /// `false` or `true`).
    #[inline]
    pub fn is_framed_closure(&self, local: LocalId) -> bool {
        self.closure_kind(local).is_described_framed()
    }

    /// Whether `local` is a described closure built in a frame stack slot that owns counted
    /// captures (`counts == true`).
    #[inline]
    pub fn is_owning_frame_closure(&self, local: LocalId) -> bool {
        self.closure_kind(local) == FrameClosureKind::DescribedOwning
    }

    /// Whether `local` is a closure local that owns nothing on drop/unwind.
    #[inline]
    pub fn is_unowning_closure(&self, local: LocalId) -> bool {
        self.closure_kind(local).is_unowning()
    }
}

/// Marks the lent closure locals (`Static`, `BorrowingLent`, `DescribedUnowning`) in `lent`.
fn mark_lent_closures(body: &Body, closure_locals: &[FrameClosureKind], lent: &mut Vec<bool>) {
    if closure_locals.is_empty() {
        return;
    }
    for (index, &kind) in closure_locals.iter().enumerate() {
        if kind.is_lent_closure() {
            if lent.is_empty() {
                lent.resize(body.locals.len(), false);
            }
            lent[index] = true;
        }
    }
}

/// Reusable scratch storage for the count pass on one thread, avoiding per-body heap
/// allocations and `memset` passes across the bodies of a unit. Every sparse per-local index
/// table (`windows.slot`, `temp_state`, `roots`, `pending_slot`, `shared_by`) is maintained
/// all-zero between bodies by clearing only touched entries.
#[derive(Default)]
struct CountScratch {
    locals: Vec<LocalScan>,
    whole_shares: Vec<(LocalId, LocalId)>,
    windows: Windows,
    operands: Vec<LocalId>,
    changed: Vec<u32>,
    lend_clock: u32,
    temp_state: Vec<u32>,
    lend_entries: Vec<LendEntry>,
    touched_temps: Vec<LocalId>,
    roots: Vec<u32>,
    chain: Vec<usize>,
    pending_slot: Vec<u32>,
    shared_by: Vec<u32>,
    pending_pool: Vec<PendingHandOn>,
    opened: Vec<LocalId>,
    marked: Vec<LocalId>,
    consumed_roots: Vec<LocalId>,
    fused: Vec<Fusion>,
    lendings: Vec<Lending>,
    handed: Vec<HandOn>,
}

/// Upper bound on retained per-local scratch capacity on a thread so one unusually wide body
/// does not pin megabytes permanently.
const MAX_RETAINED_SCRATCH: usize = 65_536;

impl CountScratch {
    fn maybe_shrink(&mut self) {
        if self.locals.capacity() > MAX_RETAINED_SCRATCH {
            *self = CountScratch::default();
        }
    }
}

thread_local! {
    static COUNT_SCRATCH: RefCell<CountScratch> = RefCell::new(CountScratch::default());
}

fn with_scratch<R>(run: impl FnOnce(&mut CountScratch) -> R) -> R {
    COUNT_SCRATCH.with(|cell| {
        if let Ok(mut scratch) = cell.try_borrow_mut() {
            struct Guard<'a>(&'a mut CountScratch);
            impl Drop for Guard<'_> {
                fn drop(&mut self) {
                    if std::thread::panicking() {
                        *self.0 = CountScratch::default();
                    } else {
                        self.0.maybe_shrink();
                    }
                }
            }
            let guard = Guard(&mut scratch);
            run(guard.0)
        } else {
            let mut scratch = CountScratch::default();
            run(&mut scratch)
        }
    })
}

/// Runs R2, R1 and R3 on body `id` of `file`, writing the decided removals into
/// `scratch.fused`, `scratch.lendings` and `scratch.handed`. Both [`body_counts_in`] and
/// [`count_body`] share this entry point so their decisions and decision numbering agree
/// identically.
fn analyze_body(
    file: &MirFile,
    id: BodyId,
    continued: &[bool],
    closure_locals: &[FrameClosureKind],
    mode: &Mode,
    decisions: &Decisions,
    scratch: &mut CountScratch,
) {
    scratch.fused.clear();
    scratch.lendings.clear();
    scratch.handed.clear();
    if mode.is_naive() {
        return;
    }
    let body = &file.bodies[id];
    let Some(summary) = scan_into(body, closure_locals, mode, scratch) else {
        return;
    };
    if summary.do_fuse {
        fuse(file, id, body, continued, mode, decisions, scratch);
        for fusion in &scratch.fused {
            scratch.locals[fusion.local.0 as usize].flags |= FLAG_FUSED | FLAG_LENT;
        }
    }
    if summary.do_lend_calls {
        lend(
            file, id, body, continued, mode, decisions, &summary, scratch,
        );
        for lending in &scratch.lendings {
            scratch.locals[lending.local.0 as usize].flags |= FLAG_LENT;
        }
    } else if summary.do_lend_user {
        lend_user_only(
            file,
            id,
            body,
            continued,
            mode,
            decisions,
            summary.user_lend_count,
            scratch,
        );
        for lending in &scratch.lendings {
            scratch.locals[lending.local.0 as usize].flags |= FLAG_LENT;
        }
    }
    if may_hand_on(mode, scratch) {
        hand_on(
            file,
            id,
            body,
            continued,
            mode,
            decisions,
            summary.has_any_borrow,
            scratch,
        );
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
    let closure_locals = classify_closure_locals(file, body);
    mark_lent_closures(body, &closure_locals, &mut lent);
    let borrowing_locals = borrowing_function_locals(file, body, &closure_locals);
    let callee_hold_locals = callee_hold_function_locals(body);
    if mode.is_naive() {
        return BodyCounts {
            lent,
            handed_shares: Vec::new(),
            skipped_drops: Vec::new(),
            closure_locals,
            borrowing_locals,
            callee_hold_locals,
        };
    }
    with_scratch(|scratch| {
        analyze_body(
            file,
            id,
            continued,
            &closure_locals,
            mode,
            decisions,
            scratch,
        );
        if !(scratch.fused.is_empty() && scratch.lendings.is_empty()) {
            if lent.is_empty() {
                lent.resize(body.locals.len(), false);
            }
            for fusion in &scratch.fused {
                lent[fusion.local.0 as usize] = true;
            }
            for lending in &scratch.lendings {
                lent[lending.local.0 as usize] = true;
            }
        }
        let (handed_shares, skipped_drops) = if scratch.handed.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            let mut shares = vec![false; body.locals.len()];
            let mut drops = vec![false; body.blocks.len()];
            for hand_on in &scratch.handed {
                debug_assert_eq!(scratch.locals[hand_on.target.0 as usize].writes(), 1);
                debug_assert!(!lent
                    .get(hand_on.target.0 as usize)
                    .copied()
                    .unwrap_or(false));
                shares[hand_on.target.0 as usize] = true;
                drops[hand_on.drop.0 as usize] = true;
            }
            (shares, drops)
        };
        BodyCounts {
            lent,
            handed_shares,
            skipped_drops,
            closure_locals,
            borrowing_locals,
            callee_hold_locals,
        }
    })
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
    let mut lent = Vec::new();
    mark_lent_arguments(body, &mut lent);
    let closure_locals = classify_closure_locals(file, body);
    mark_lent_closures(body, &closure_locals, &mut lent);
    with_scratch(|scratch| {
        if mode.is_naive() || !has_counted_local(body) {
            scratch.fused.clear();
            scratch.lendings.clear();
            scratch.handed.clear();
        } else {
            let continued = continued_blocks(body);
            analyze_body(
                file,
                id,
                &continued,
                &closure_locals,
                mode,
                decisions,
                scratch,
            );
        }
        if scratch.fused.is_empty()
            && scratch.lendings.is_empty()
            && scratch.handed.is_empty()
            && lent.is_empty()
            && closure_locals.is_empty()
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
        for fusion in &scratch.fused {
            counted.lent_locals[fusion.local.0 as usize] = true;
            if let Some(share) = fusion.share {
                uncounted(&mut counted, share);
            }
            let terminator = &mut counted.blocks[fusion.drop].terminator;
            if let TerminatorKind::Drop { target, .. } = terminator.kind {
                terminator.kind = TerminatorKind::Goto(target);
            }
        }
        for lending in &scratch.lendings {
            counted.lent_locals[lending.local.0 as usize] = true;
            if let Some(write) = lending.write {
                uncounted(&mut counted, write);
            }
        }
        apply_hand_ons(&mut counted, &scratch.handed);
        apply_conventions(&mut counted, &file.types, &closure_locals);
        Cow::Owned(counted)
    })
}

/// Bit-packed flags of [`LocalScan`]: 8 bytes total per local in one contiguous array,
/// combining the counts and per-local predicates that R1, R2 and R3 read.
const WRITES_MASK: u32 = 0b11;
const MOVES_SHIFT: u32 = 2;
const MOVES_MASK: u32 = 0b11 << MOVES_SHIFT;
const FLAG_COUNTED: u32 = 1 << 4;
const FLAG_TEMP: u32 = 1 << 5;
const FLAG_USER: u32 = 1 << 6;
const FLAG_COMPILER_USER: u32 = 1 << 7;
const FLAG_LENT_ARG: u32 = 1 << 8;
const FLAG_OWNED_CAPTURE: u32 = 1 << 9;
const FLAG_EXPOSED: u32 = 1 << 10;
const FLAG_BORROWED: u32 = 1 << 11;
const FLAG_DROPPED: u32 = 1 << 12;
const FLAG_FUSE_OPEN: u32 = 1 << 13;
const FLAG_FUSED: u32 = 1 << 14;
const FLAG_LENT: u32 = 1 << 15;
const FLAG_LENT_CALL_ARG: u32 = 1 << 16;
const FLAG_BOXED: u32 = 1 << 17;
const FLAG_TEMP_HAND_OFF_SRC: u32 = 1 << 18;
const FLAG_LEND_WRITE: u32 = 1 << 19;
const FLAG_FRAME_CLOSURE: u32 = 1 << 20;
const FLAG_LENT_CALLEE: u32 = 1 << 21;

#[derive(Clone, Copy, Default)]
struct LocalScan {
    /// Total mentions of the local, whole drops included.
    total: u32,
    /// Packed 2-bit saturating `writes`/`moves` counters and boolean flags.
    flags: u32,
}

impl LocalScan {
    #[inline]
    fn add_write(&mut self) {
        if (self.flags & WRITES_MASK) < 2 {
            self.flags += 1;
        }
    }

    #[inline]
    fn add_move(&mut self) {
        if (self.flags & MOVES_MASK) < (2 << MOVES_SHIFT) {
            self.flags += 1 << MOVES_SHIFT;
        }
    }

    #[inline]
    fn writes(self) -> u32 {
        self.flags & WRITES_MASK
    }

    #[inline]
    fn moves(self) -> u32 {
        (self.flags & MOVES_MASK) >> MOVES_SHIFT
    }

    #[inline]
    fn is_counted(self) -> bool {
        self.flags & FLAG_COUNTED != 0
    }

    #[inline]
    fn is_temp(self) -> bool {
        self.flags & FLAG_TEMP != 0
    }

    #[inline]
    fn is_user(self) -> bool {
        self.flags & FLAG_USER != 0
    }

    #[inline]
    fn is_user_or_temp(self) -> bool {
        self.flags & (FLAG_USER | FLAG_TEMP) != 0
    }

    #[inline]
    fn is_fuse_kind(self) -> bool {
        self.flags & (FLAG_TEMP | FLAG_COMPILER_USER) != 0
    }

    #[inline]
    fn is_lent_arg(self) -> bool {
        self.flags & FLAG_LENT_ARG != 0
    }

    #[inline]
    fn is_owned_capture(self) -> bool {
        self.flags & FLAG_OWNED_CAPTURE != 0
    }

    #[inline]
    fn is_exposed(self) -> bool {
        self.flags & FLAG_EXPOSED != 0
    }

    #[inline]
    fn is_borrowed(self) -> bool {
        self.flags & FLAG_BORROWED != 0
    }

    #[inline]
    fn is_dropped(self) -> bool {
        self.flags & FLAG_DROPPED != 0
    }

    #[inline]
    fn is_fused(self) -> bool {
        self.flags & FLAG_FUSED != 0
    }

    #[inline]
    fn is_lent(self) -> bool {
        self.flags & FLAG_LENT != 0
    }

    #[inline]
    fn is_lent_call_arg(self) -> bool {
        self.flags & FLAG_LENT_CALL_ARG != 0
    }

    #[inline]
    fn is_lent_callee(self) -> bool {
        self.flags & FLAG_LENT_CALLEE != 0
    }

    #[inline]
    fn is_frame_closure(self) -> bool {
        self.flags & FLAG_FRAME_CLOSURE != 0
    }

    /// Whether a temporary can reach a lending call (directly or through a temporary hand-off).
    #[inline]
    fn may_reach_lent_call(self) -> bool {
        self.flags & (FLAG_LENT_CALL_ARG | FLAG_TEMP_HAND_OFF_SRC) != 0
    }

    /// Whether R2 could ever fuse this local: opened by a share/box/element, whole-dropped in
    /// the body, single-write, never moved, and of a fusible counted kind.
    #[inline]
    fn is_fuse_candidate(self) -> bool {
        const REQUIRED: u32 = FLAG_FUSE_OPEN | FLAG_DROPPED | FLAG_COUNTED;
        (self.flags & REQUIRED) == REQUIRED
            && self.is_fuse_kind()
            && self.writes() == 1
            && self.moves() == 0
    }

    /// Whether this local is a root that lives, unchanged, for the whole body (D5, (a) and
    /// (b)): a lent argument never written or exposed (even if composed MIR moves it), or an
    /// owned capture the body never writes, moves or exposes.
    #[inline]
    fn lives_for_the_body(self) -> bool {
        if self.writes() != 0 || self.is_exposed() {
            return false;
        }
        self.is_lent_arg() || (self.is_owned_capture() && self.moves() == 0)
    }
}

/// Which rule walks need to run on the scanned body, with exact candidate counts for early
/// termination once all candidates in a body have been processed.
struct ScanSummary {
    do_fuse: bool,
    do_lend_calls: bool,
    do_lend_user: bool,
    has_lent_box: bool,
    lend_temp_targets: u32,
    user_lend_count: u32,
    has_any_borrow: bool,
}

#[inline]
fn has_counted_local(body: &Body) -> bool {
    body.locals.iter().any(|(_, declaration)| {
        matches!(declaration.kind, LocalKind::Temporary | LocalKind::User)
            && is_counted(&declaration.ty)
    })
}

#[inline]
fn tally_one(locals: &mut [LocalScan], local: LocalId, touch: Touch) {
    let info = &mut locals[local.0 as usize];
    info.total += 1;
    match touch {
        Touch::Write | Touch::WriteNull => info.add_write(),
        Touch::Move => info.add_move(),
        Touch::Use => {}
    }
}

#[inline]
fn tally_operand(locals: &mut [LocalScan], operand: &Operand) {
    match operand {
        Operand::Copy(place, _) => locals[place.local.0 as usize].total += 1,
        Operand::Move(place, _) if place.projections.contains(&Projection::Deref) => {
            locals[place.local.0 as usize].total += 1;
        }
        Operand::Move(place, _) => {
            let info = &mut locals[place.local.0 as usize];
            info.total += 1;
            info.add_move();
        }
        Operand::Constant(_) => {}
    }
}

#[inline]
fn tally_destination(locals: &mut [LocalScan], place: &Place) {
    let info = &mut locals[place.local.0 as usize];
    info.total += 1;
    if place.projections.is_empty() {
        info.add_write();
    }
}

/// One pre-scan of `body` into `scratch.locals` and `scratch.whole_shares` (D1), returning
/// `None` when the body holds no counted `Temporary` or `User` local. Computes exact gates so
/// bodies with no eligible R2, R1 or R3 candidates skip those walks altogether.
fn scan_into(
    body: &Body,
    closure_locals: &[FrameClosureKind],
    mode: &Mode,
    scratch: &mut CountScratch,
) -> Option<ScanSummary> {
    if !has_counted_local(body) {
        return None;
    }
    let allow_fusion = mode.enables(Rule::Fusion);
    let allow_immediates = mode.enables(Rule::Immediates);
    let allow_lent = mode.enables(Rule::Lent);
    let allow_last_use = mode.enables(Rule::LastUse);

    scratch.locals.clear();
    scratch.locals.reserve(body.locals.len());
    let first_capture = body.argument_count + 1;
    let last_capture = first_capture + body.capture_count;
    let mut has_body_root = body.capture_count > 0;
    for (local, declaration) in body.locals.iter() {
        let index = local.0 as usize;
        let mut flags = 0u32;
        let counted = is_counted(&declaration.ty);
        if counted {
            flags |= FLAG_COUNTED;
        }
        match declaration.kind {
            LocalKind::Temporary => flags |= FLAG_TEMP,
            LocalKind::User => {
                flags |= FLAG_USER;
                if declaration
                    .name
                    .as_deref()
                    .is_some_and(|name| name.contains('#'))
                {
                    flags |= FLAG_COMPILER_USER;
                }
            }
            _ => {}
        }
        if counted
            && index >= 1
            && index <= body.argument_count
            && !body.owned_arguments.owns(index - 1, body.argument_count)
        {
            flags |= FLAG_LENT_ARG | FLAG_LENT;
            has_body_root = true;
        }
        if index >= first_capture
            && index < last_capture
            && body.capture_modes.get(index - first_capture) == Some(&CaptureMode::Owned)
        {
            flags |= FLAG_OWNED_CAPTURE;
        }
        if let Some(&kind) = closure_locals.get(index) {
            if kind != FrameClosureKind::None {
                flags |= FLAG_FRAME_CLOSURE;
                if kind.is_lent_closure() {
                    flags |= FLAG_LENT;
                }
            }
        }
        scratch.locals.push(LocalScan { total: 0, flags });
    }
    scratch.whole_shares.clear();
    let mut has_fuse_open = false;
    let mut has_shares_for_lend = false;
    let mut user_lend_count = 0u32;
    let mut has_lends_temp_at_call = false;
    let mut has_boxes = false;
    let mut has_any_borrow = false;
    let locals = &mut scratch.locals;
    for (_, data) in body.blocks.iter() {
        for statement in &data.statements {
            match &statement.kind {
                StatementKind::StorageLive(_)
                | StatementKind::StorageDead(_)
                | StatementKind::GroupStart(_)
                | StatementKind::GroupEnd(_)
                | StatementKind::AccessDepth { .. }
                | StatementKind::EndAccesses { .. } => {}
                StatementKind::Read(place)
                | StatementKind::KeepShare(place)
                | StatementKind::CheckInitialized { place, .. }
                | StatementKind::BeginAccess { place, .. } => {
                    locals[place.local.0 as usize].total += 1;
                }
                StatementKind::Destructure { source, parts, .. } => {
                    let info = &mut locals[source.0 as usize];
                    info.total += 1;
                    info.add_move();
                    for (_, part) in parts {
                        let part_info = &mut locals[part.0 as usize];
                        part_info.total += 1;
                        part_info.add_write();
                    }
                }
                StatementKind::WriteOut { value, .. } => {
                    tally_operand(locals, value);
                }
                StatementKind::Assign(place, rvalue) => match &**rvalue {
                    Rvalue::Share(of) => {
                        locals[of.local.0 as usize].total += 1;
                        has_shares_for_lend = true;
                        if place.projections.is_empty() {
                            let dest = place.local;
                            let dest_flags = {
                                let info = &mut locals[dest.0 as usize];
                                info.total += 1;
                                info.add_write();
                                if info.is_counted() {
                                    if allow_fusion && info.is_fuse_kind() {
                                        info.flags |= FLAG_FUSE_OPEN;
                                        has_fuse_open = true;
                                    }
                                    if allow_lent && info.is_temp() {
                                        info.flags |= FLAG_LEND_WRITE;
                                    }
                                }
                                info.flags
                            };
                            if allow_lent
                                && (dest_flags & (FLAG_USER | FLAG_COUNTED))
                                    == (FLAG_USER | FLAG_COUNTED)
                            {
                                user_lend_count += 1;
                            }
                            if allow_last_use
                                && of.projections.is_empty()
                                && (dest_flags & FLAG_TEMP) != 0
                            {
                                let source_info = locals[of.local.0 as usize];
                                if source_info.is_user_or_temp() && source_info.is_counted() {
                                    scratch.whole_shares.push((dest, of.local));
                                }
                            }
                        } else {
                            locals[place.local.0 as usize].total += 1;
                        }
                    }
                    Rvalue::Borrow {
                        mutable, place: of, ..
                    } => {
                        let of_info = &mut locals[of.local.0 as usize];
                        of_info.total += 1;
                        of_info.flags |= FLAG_BORROWED;
                        has_any_borrow = true;
                        if *mutable {
                            of_info.flags |= FLAG_EXPOSED;
                        }
                        tally_destination(locals, place);
                    }
                    Rvalue::Box(operand) => {
                        tally_operand(locals, operand);
                        tally_destination(locals, place);
                        if place.projections.is_empty() {
                            if allow_lent {
                                if let Operand::Move(of, _) = operand {
                                    if of.projections.is_empty() {
                                        let dest_info = locals[place.local.0 as usize];
                                        let of_info = locals[of.local.0 as usize];
                                        if dest_info.is_temp()
                                            && dest_info.is_counted()
                                            && of_info.is_temp()
                                            && of_info.is_counted()
                                            && !body.locals[of.local].ty.is_function_value()
                                        {
                                            locals[of.local.0 as usize].flags |=
                                                FLAG_TEMP_HAND_OFF_SRC;
                                            locals[place.local.0 as usize].flags |= FLAG_LEND_WRITE;
                                        }
                                    }
                                }
                            }
                            if allow_immediates {
                                let dest = &mut locals[place.local.0 as usize];
                                if dest.is_counted() {
                                    if dest.is_fuse_kind() {
                                        dest.flags |= FLAG_FUSE_OPEN;
                                        has_fuse_open = true;
                                    }
                                    if dest.is_temp() {
                                        dest.flags |= FLAG_BOXED | FLAG_LEND_WRITE;
                                        has_boxes = true;
                                    }
                                }
                            }
                        }
                    }
                    Rvalue::Closure { captures, .. } => {
                        for capture in captures {
                            match capture {
                                Capture::Owned(operand) => tally_operand(locals, operand),
                                Capture::Borrowed(of) => {
                                    let of_info = &mut locals[of.local.0 as usize];
                                    of_info.total += 1;
                                    of_info.flags |= FLAG_EXPOSED | FLAG_BORROWED;
                                    has_any_borrow = true;
                                }
                            }
                        }
                        tally_destination(locals, place);
                    }
                    Rvalue::Use(operand @ Operand::Move(of, _))
                    | Rvalue::Subtype(operand @ Operand::Move(of, _)) => {
                        tally_operand(locals, operand);
                        if allow_lent && !of.projections.contains(&Projection::Deref) {
                            let of_info = locals[of.local.0 as usize];
                            let lent_source = of_info.is_lent_arg()
                                || (of_info.is_frame_closure() && of_info.is_lent());
                            if lent_source {
                                has_shares_for_lend = true;
                                if place.projections.is_empty() {
                                    let dest_info = locals[place.local.0 as usize];
                                    if dest_info.is_counted() {
                                        if dest_info.is_temp() {
                                            locals[place.local.0 as usize].flags |= FLAG_LEND_WRITE;
                                        } else if dest_info.is_user() && of_info.is_lent_arg() {
                                            user_lend_count += 1;
                                        }
                                    }
                                }
                            } else if of.projections.is_empty()
                                && place.projections.is_empty()
                                && of_info.is_temp()
                                && of_info.is_counted()
                            {
                                let dest_info = locals[place.local.0 as usize];
                                if dest_info.is_temp() && dest_info.is_counted() {
                                    locals[of.local.0 as usize].flags |= FLAG_TEMP_HAND_OFF_SRC;
                                    locals[place.local.0 as usize].flags |= FLAG_LEND_WRITE;
                                }
                            }
                        }
                        tally_destination(locals, place);
                    }
                    Rvalue::WrapNullable(operand @ Operand::Move(of, _)) => {
                        tally_operand(locals, operand);
                        if allow_lent && of.projections.is_empty() && place.projections.is_empty() {
                            let of_info = locals[of.local.0 as usize];
                            let dest_info = locals[place.local.0 as usize];
                            if of_info.is_counted() && dest_info.is_counted() && dest_info.is_temp()
                            {
                                if of_info.is_lent_arg()
                                    || (of_info.is_frame_closure() && of_info.is_lent())
                                {
                                    has_shares_for_lend = true;
                                    locals[place.local.0 as usize].flags |= FLAG_LEND_WRITE;
                                } else if of_info.is_temp() {
                                    locals[of.local.0 as usize].flags |= FLAG_TEMP_HAND_OFF_SRC;
                                    locals[place.local.0 as usize].flags |= FLAG_LEND_WRITE;
                                }
                            }
                        }
                        tally_destination(locals, place);
                    }
                    other => {
                        visit_rvalue(other, |local, touch| tally_one(locals, local, touch));
                        tally_destination(locals, place);
                    }
                },
            }
        }
        match &data.terminator.kind {
            TerminatorKind::Goto(_) | TerminatorKind::Return | TerminatorKind::Unreachable => {}
            TerminatorKind::Drop { place, .. } => {
                let info = &mut locals[place.local.0 as usize];
                info.total += 1;
                if place.projections.is_empty() {
                    info.flags |= FLAG_DROPPED;
                }
            }
            TerminatorKind::SwitchInt { value, .. } => tally_operand(locals, value),
            TerminatorKind::Remembered {
                composer,
                destination,
                ..
            } => {
                tally_operand(locals, composer);
                tally_destination(locals, destination);
            }
            TerminatorKind::ProtectedCall {
                captures,
                result_slot,
                return_slot,
                ..
            } => {
                for capture in captures {
                    let info = &mut locals[capture.local.0 as usize];
                    info.total += 1;
                    info.flags |= FLAG_EXPOSED | FLAG_BORROWED;
                    has_any_borrow = true;
                }
                if let Some(slot) = result_slot {
                    let info = &mut locals[slot.0 as usize];
                    info.total += 1;
                    info.flags |= FLAG_EXPOSED | FLAG_BORROWED;
                    has_any_borrow = true;
                }
                if let Some(slot) = return_slot {
                    let info = &mut locals[slot.0 as usize];
                    info.total += 1;
                    info.flags |= FLAG_EXPOSED | FLAG_BORROWED;
                    has_any_borrow = true;
                }
            }
            call @ TerminatorKind::Call {
                callee,
                arguments,
                destination,
                ..
            } => {
                if let Callee::Value(place, _) = callee {
                    let info = &mut locals[place.local.0 as usize];
                    info.total += 1;
                    if allow_lent && place.projections.is_empty() && info.is_temp() {
                        info.flags |= FLAG_LENT_CALLEE;
                        has_lends_temp_at_call = true;
                    }
                }
                let may_lend_call = (allow_lent || allow_immediates) && may_lend_arguments(callee);
                for (position, argument) in arguments.iter().enumerate() {
                    tally_operand(locals, argument);
                    if may_lend_call {
                        if let Operand::Move(place, _) = argument {
                            if place.projections.is_empty()
                                && locals[place.local.0 as usize].is_temp()
                                && lends_argument(call, position)
                            {
                                locals[place.local.0 as usize].flags |= FLAG_LENT_CALL_ARG;
                                has_lends_temp_at_call = true;
                            }
                        }
                    }
                }
                tally_destination(locals, destination);
                if allow_fusion {
                    if let (Callee::Builtin(builtin), Some(result)) =
                        (callee, destination.as_local())
                    {
                        if shares_out_an_element(*builtin) {
                            let info = &mut locals[result.0 as usize];
                            if info.is_counted() && info.is_fuse_kind() {
                                info.flags |= FLAG_FUSE_OPEN;
                                has_fuse_open = true;
                            }
                        }
                    }
                }
            }
        }
    }
    let do_fuse = has_fuse_open && scratch.locals.iter().any(|info| info.is_fuse_candidate());
    let mut has_lent_box = false;
    let mut lend_temp_targets = 0u32;
    let check_lend_temps = has_lends_temp_at_call
        && ((allow_lent && has_shares_for_lend) || (allow_immediates && has_boxes));
    if check_lend_temps {
        const LEND_TARGET: u32 = FLAG_LEND_WRITE | FLAG_LENT_CALL_ARG | FLAG_COUNTED | FLAG_TEMP;
        const LEND_CALLEE: u32 =
            FLAG_LEND_WRITE | FLAG_LENT_CALLEE | FLAG_DROPPED | FLAG_COUNTED | FLAG_TEMP;
        const BOX_CALL_ARG: u32 = FLAG_BOXED | FLAG_LENT_CALL_ARG;
        for info in &scratch.locals {
            if (info.flags & LEND_TARGET) == LEND_TARGET
                && info.writes() == 1
                && info.total == 2
                && info.moves() == 1
            {
                lend_temp_targets += 1;
                if allow_immediates && (info.flags & BOX_CALL_ARG) == BOX_CALL_ARG {
                    has_lent_box = true;
                }
            } else if (info.flags & LEND_CALLEE) == LEND_CALLEE
                && info.writes() == 1
                && info.total == 3
                && info.moves() == 0
            {
                lend_temp_targets += 1;
            }
        }
    }
    let do_lend_calls = lend_temp_targets > 0;
    let do_lend_user = allow_lent && user_lend_count > 0 && has_body_root;
    Some(ScanSummary {
        do_fuse,
        do_lend_calls,
        do_lend_user,
        has_lent_box,
        lend_temp_targets,
        user_lend_count,
        has_any_borrow,
    })
}

/// A decided lending (R1 of D6): the local made lent, the statement that writes it (a share or
/// a move of another lent temporary, turned into an uncounted copy; none for a word made from
/// a known immediate, which is written as it was), and its direct alias parent for R3's
/// `alias_roots`.
#[derive(Clone, Copy)]
struct Lending {
    local: LocalId,
    write: Option<(BlockId, usize)>,
    parent: LocalId,
}

/// One candidate temporary tracked during [`lend`]: either a share chain (`at > 0`) or a known
/// immediate (`at == 0`).
#[derive(Clone, Copy)]
struct LendEntry {
    local: LocalId,
    at: u32,
    share_block: BlockId,
    share_stmt: u32,
    /// Previous entry in `scratch.lend_entries` (`u32::MAX` for the root share).
    hop_prev: u32,
    hop_block: BlockId,
    hop_stmt: u32,
    parent: LocalId,
}

/// Whether the projections of `place` keep what its root holds reachable and unchanged
/// whatever code runs (D5): the contents of a class's object, a `val` field, a nullable's
/// payload, an enum's payload. A `var` field, an element, the referent of a reference or of a
/// box are not: anyone holding the object may write them. Nor are the contents of a user's
/// `Rc<S>`, which a `&mut` to them can replace whole, `val` fields included; no source can
/// write the contents of a class's object whole.
fn stable_projections(body: &Body, types: &TypeTable, place: &Place) -> bool {
    // A read from a captured mutable variable's cell is never stable: any callee could invoke a
    // closure that reassigns the cell (D5 of `count-optimizer`, D6 of `shared-function-values`).
    if body.locals[place.local].is_cell && !place.projections.is_empty() {
        return false;
    }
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

/// The direct alias parent of a known immediate `Box(operand)` for R3's `alias_roots`.
#[inline]
fn box_alias_parent(rvalue: &Rvalue, destination: LocalId) -> LocalId {
    match rvalue {
        Rvalue::Box(Operand::Copy(of, _) | Operand::Move(of, _)) if of.local != destination => {
            of.local
        }
        _ => NO_LOCAL,
    }
}

/// R1(b) alone when the body has no call that lends a temporary: checks only `User` bindings
/// rooted at a lent argument or owned capture, in run order so decision numbering matches
/// [`lend`].
#[allow(clippy::too_many_arguments)]
fn lend_user_only(
    file: &MirFile,
    id: BodyId,
    body: &Body,
    continued: &[bool],
    mode: &Mode,
    decisions: &Decisions,
    mut remaining_users: u32,
    scratch: &mut CountScratch,
) {
    let types = &file.types;
    let locals = &scratch.locals;
    'runs: for first in 0..body.blocks.len() {
        if continued[first] {
            continue;
        }
        let mut block = BlockId(first as u32);
        loop {
            let data = &body.blocks[block];
            for (index, statement) in data.statements.iter().enumerate() {
                let StatementKind::Assign(place, rvalue) = &statement.kind else {
                    continue;
                };
                let Some(local) = place.as_local() else {
                    continue;
                };
                let info = locals[local.0 as usize];
                if !info.is_user() || !info.is_counted() {
                    continue;
                }
                let source = match &**rvalue {
                    Rvalue::Share(source) => source,
                    Rvalue::Use(Operand::Move(source, _))
                    | Rvalue::Subtype(Operand::Move(source, _))
                        if !source.projections.contains(&Projection::Deref)
                            && locals[source.local.0 as usize].is_lent_arg() =>
                    {
                        source
                    }
                    _ => continue,
                };
                remaining_users = remaining_users.saturating_sub(1);
                if info.writes() == 1
                    && info.moves() == 0
                    && !info.is_exposed()
                    && !info.is_fused()
                    && locals[source.local.0 as usize].lives_for_the_body()
                    && stable_projections(body, types, source)
                    && decisions.decide(mode, Rule::Lent, || {
                        describe(file, id, body, (block, Some(index)))
                    })
                {
                    scratch.lendings.push(Lending {
                        local,
                        write: Some((block, index)),
                        parent: if source.local != local {
                            source.local
                        } else {
                            NO_LOCAL
                        },
                    });
                }
                if remaining_users == 0 {
                    break 'runs;
                }
            }
            match continued_successor(&data.terminator.kind, continued) {
                Some(next) => block = next,
                None => break,
            }
        }
    }
}

/// R1 of D6, lent arguments and lent locals from stable places (D5), in one walk of each run:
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
/// it, drops it or takes it apart. Positions are stamped into a monotonically-clocked table
/// only while a share candidate is open in the run, so statements outside a candidate window
/// do no change-stamping work.
#[allow(clippy::too_many_arguments)]
fn lend(
    file: &MirFile,
    id: BodyId,
    body: &Body,
    continued: &[bool],
    mode: &Mode,
    decisions: &Decisions,
    summary: &ScanSummary,
    scratch: &mut CountScratch,
) {
    let types = &file.types;
    let count = body.locals.len();
    let allow_lent = mode.enables(Rule::Lent);
    let allow_immediates = mode.enables(Rule::Immediates);
    let has_lent_box = summary.has_lent_box;
    let mut remaining_targets = summary.lend_temp_targets;
    let mut remaining_users = if summary.do_lend_user {
        summary.user_lend_count
    } else {
        0
    };
    if scratch.lend_clock > u32::MAX / 2 {
        scratch.changed.fill(0);
        scratch.lend_clock = 0;
    }
    if scratch.changed.len() < count {
        scratch.changed.resize(count, 0);
    }
    if scratch.temp_state.len() < count {
        scratch.temp_state.resize(count, 0);
    }
    scratch.lend_entries.clear();
    scratch.touched_temps.clear();

    let locals = &scratch.locals;
    let changed = &mut scratch.changed;
    let temp_state = &mut scratch.temp_state;
    let entries = &mut scratch.lend_entries;
    let touched = &mut scratch.touched_temps;
    let lendings = &mut scratch.lendings;
    let mut now = scratch.lend_clock;

    let change = |changed: &mut [u32], place: &Place, now: u32| {
        if !place.projections.contains(&Projection::Deref) {
            changed[place.local.0 as usize] = now;
        }
    };

    'runs: for first in 0..body.blocks.len() {
        if continued[first] {
            continue;
        }
        now += 1;
        let run_start = now;
        let mut open_shares = 0u32;
        let mut block = BlockId(first as u32);
        loop {
            let data = &body.blocks[block];
            for (index, statement) in data.statements.iter().enumerate() {
                match &statement.kind {
                    StatementKind::Assign(place, rvalue) => {
                        if open_shares > 0 {
                            now += 1;
                            visit_rvalue_moves(rvalue, |moved| {
                                changed[moved.0 as usize] = now;
                            });
                            change(changed, place, now);
                        }
                        let mut handled_hand_off = false;
                        if let Some(local) = place.as_local() {
                            let slot = local.0 as usize;
                            let info = locals[slot];
                            if info.is_counted() {
                                if info.writes() == 1 && !info.is_fused() {
                                    let passed_on = info.is_temp()
                                        && info.total == 2
                                        && info.moves() == 1
                                        && info.may_reach_lent_call();
                                    let passed_on_callee = info.is_temp()
                                        && info.total == 3
                                        && info.moves() == 0
                                        && info.is_dropped()
                                        && info.is_lent_callee();
                                    match &**rvalue {
                                        Rvalue::Share(source) if allow_lent => {
                                            if passed_on || passed_on_callee {
                                                if open_shares == 0 {
                                                    now += 1;
                                                }
                                                let entry_index = entries.len() as u32;
                                                entries.push(LendEntry {
                                                    local,
                                                    at: now,
                                                    share_block: block,
                                                    share_stmt: index as u32,
                                                    hop_prev: u32::MAX,
                                                    hop_block: block,
                                                    hop_stmt: index as u32,
                                                    parent: if source.local != local {
                                                        source.local
                                                    } else {
                                                        NO_LOCAL
                                                    },
                                                });
                                                temp_state[slot] = entry_index + 1;
                                                touched.push(local);
                                                open_shares += 1;
                                            } else if info.is_user() {
                                                remaining_users = remaining_users.saturating_sub(1);
                                                if info.moves() == 0
                                                    && !info.is_exposed()
                                                    && locals[source.local.0 as usize]
                                                        .lives_for_the_body()
                                                    && stable_projections(body, types, source)
                                                    && decisions.decide(mode, Rule::Lent, || {
                                                        describe(
                                                            file,
                                                            id,
                                                            body,
                                                            (block, Some(index)),
                                                        )
                                                    })
                                                {
                                                    lendings.push(Lending {
                                                        local,
                                                        write: Some((block, index)),
                                                        parent: if source.local != local {
                                                            source.local
                                                        } else {
                                                            NO_LOCAL
                                                        },
                                                    });
                                                }
                                            }
                                        }
                                        // A lent argument or lent closure local moved into a
                                        // call-argument temporary (e.g. `val g = { a + 1 };
                                        // run(g)` or wrapping a lent argument as nullable):
                                        // lend the temporary across the call without promoting
                                        // or sharing.
                                        Rvalue::Use(Operand::Move(source, _))
                                        | Rvalue::Subtype(Operand::Move(source, _))
                                        | Rvalue::WrapNullable(Operand::Move(source, _))
                                            if allow_lent
                                                && passed_on
                                                && !source
                                                    .projections
                                                    .contains(&Projection::Deref)
                                                && (locals[source.local.0 as usize]
                                                    .is_lent_arg()
                                                    || (locals[source.local.0 as usize]
                                                        .is_frame_closure()
                                                        && locals[source.local.0 as usize]
                                                            .is_lent())) =>
                                        {
                                            if open_shares == 0 {
                                                now += 1;
                                            }
                                            let entry_index = entries.len() as u32;
                                            entries.push(LendEntry {
                                                local,
                                                at: now,
                                                share_block: block,
                                                share_stmt: index as u32,
                                                hop_prev: u32::MAX,
                                                hop_block: block,
                                                hop_stmt: index as u32,
                                                parent: if source.local != local {
                                                    source.local
                                                } else {
                                                    NO_LOCAL
                                                },
                                            });
                                            temp_state[slot] = entry_index + 1;
                                            touched.push(local);
                                            open_shares += 1;
                                        }
                                        // A lent argument moved into a `val` local (such as a
                                        // generic override's prologue binding a class
                                        // type-parameter word): the caller keeps the argument
                                        // alive for the whole body.
                                        Rvalue::Use(Operand::Move(source, _))
                                        | Rvalue::Subtype(Operand::Move(source, _))
                                            if allow_lent
                                                && info.is_user()
                                                && !source
                                                    .projections
                                                    .contains(&Projection::Deref)
                                                && locals[source.local.0 as usize]
                                                    .is_lent_arg() =>
                                        {
                                            remaining_users = remaining_users.saturating_sub(1);
                                            if info.moves() == 0
                                                && !info.is_exposed()
                                                && locals[source.local.0 as usize]
                                                    .lives_for_the_body()
                                                && stable_projections(body, types, source)
                                                && decisions.decide(mode, Rule::Lent, || {
                                                    describe(file, id, body, (block, Some(index)))
                                                })
                                            {
                                                lendings.push(Lending {
                                                    local,
                                                    write: Some((block, index)),
                                                    parent: if source.local != local {
                                                        source.local
                                                    } else {
                                                        NO_LOCAL
                                                    },
                                                });
                                            }
                                        }
                                        // A candidate handed whole to another temporary of the
                                        // run (a receiver's upcast, a counted value boxed to
                                        // `Any`/`Any?`, or wrapped as a nullable pointer — all
                                        // word-value identities). Only counted sources match here
                                        // so boxing a moved immediate scalar falls through to
                                        // `is_known_immediate` below.
                                        Rvalue::Use(Operand::Move(moved, _))
                                        | Rvalue::Subtype(Operand::Move(moved, _))
                                        | Rvalue::Box(Operand::Move(moved, _))
                                        | Rvalue::WrapNullable(Operand::Move(moved, _))
                                            if allow_lent
                                                && passed_on
                                                && moved.as_local().is_some_and(|from| {
                                                    locals[from.0 as usize].is_counted()
                                                        && !(matches!(&**rvalue, Rvalue::Box(_))
                                                            && body.locals[from]
                                                                .ty
                                                                .is_function_value())
                                                }) =>
                                        {
                                            let from = moved.local;
                                            let from_state = temp_state[from.0 as usize];
                                            if from_state != 0 {
                                                let prev = entries[(from_state - 1) as usize];
                                                if prev.at >= run_start {
                                                    let entry_index = entries.len() as u32;
                                                    entries.push(LendEntry {
                                                        local,
                                                        at: prev.at,
                                                        share_block: prev.share_block,
                                                        share_stmt: prev.share_stmt,
                                                        hop_prev: from_state - 1,
                                                        hop_block: block,
                                                        hop_stmt: index as u32,
                                                        parent: if from != local {
                                                            from
                                                        } else {
                                                            NO_LOCAL
                                                        },
                                                    });
                                                    temp_state[slot] = entry_index + 1;
                                                    touched.push(local);
                                                    temp_state[from.0 as usize] = 0;
                                                    handled_hand_off = true;
                                                }
                                            }
                                        }
                                        // A word that owns nothing: lent wherever it is passed.
                                        rvalue
                                            if passed_on
                                                && allow_immediates
                                                && info.is_lent_call_arg()
                                                && is_known_immediate(body, types, rvalue) =>
                                        {
                                            let entry_index = entries.len() as u32;
                                            entries.push(LendEntry {
                                                local,
                                                at: 0,
                                                share_block: block,
                                                share_stmt: index as u32,
                                                hop_prev: u32::MAX,
                                                hop_block: block,
                                                hop_stmt: index as u32,
                                                parent: box_alias_parent(rvalue, local),
                                            });
                                            temp_state[slot] = entry_index + 1;
                                            touched.push(local);
                                        }
                                        _ => {}
                                    }
                                } else if remaining_users > 0
                                    && allow_lent
                                    && info.is_user()
                                    && matches!(
                                        &**rvalue,
                                        Rvalue::Share(_)
                                            | Rvalue::Use(Operand::Move(..))
                                            | Rvalue::Subtype(Operand::Move(..))
                                    )
                                {
                                    // Keep `remaining_users` exact for multi-write or fused `User`
                                    // bindings counted in `scan_into`.
                                    let is_user_lend = match &**rvalue {
                                        Rvalue::Share(_) => true,
                                        Rvalue::Use(Operand::Move(source, _))
                                        | Rvalue::Subtype(Operand::Move(source, _)) => {
                                            !source.projections.contains(&Projection::Deref)
                                                && locals[source.local.0 as usize].is_lent_arg()
                                        }
                                        _ => false,
                                    };
                                    if is_user_lend {
                                        remaining_users = remaining_users.saturating_sub(1);
                                    }
                                }
                            }
                        }
                        // Any open share temporary moved by this statement (other than a hand-off
                        // already transferred above) has spent its single move and can never reach
                        // a later call.
                        if open_shares > 0 && !handled_hand_off {
                            visit_rvalue_moves(rvalue, |moved| {
                                let state = temp_state[moved.0 as usize];
                                if state != 0 && entries[(state - 1) as usize].at >= run_start {
                                    temp_state[moved.0 as usize] = 0;
                                    open_shares -= 1;
                                }
                            });
                        }
                    }
                    StatementKind::Destructure { source, parts, .. } if open_shares > 0 => {
                        now += 1;
                        changed[source.0 as usize] = now;
                        for (_, part) in parts {
                            changed[part.0 as usize] = now;
                        }
                    }
                    StatementKind::WriteOut { value, .. } if open_shares > 0 => {
                        now += 1;
                        visit_operand_move(value, &mut |moved| {
                            changed[moved.0 as usize] = now;
                            let state = temp_state[moved.0 as usize];
                            if state != 0 && entries[(state - 1) as usize].at >= run_start {
                                temp_state[moved.0 as usize] = 0;
                                open_shares -= 1;
                            }
                        });
                    }
                    _ => {}
                }
            }
            match &data.terminator.kind {
                TerminatorKind::Call {
                    callee,
                    arguments,
                    destination,
                    ..
                } => {
                    if open_shares > 0 || has_lent_box {
                        let lends_call = may_lend_arguments(callee);
                        if !lends_call {
                            if open_shares > 0 {
                                now += 1;
                                for argument in arguments {
                                    if let Operand::Move(place, _) = argument {
                                        change(changed, place, now);
                                        if place.projections.is_empty() {
                                            let state = temp_state[place.local.0 as usize];
                                            if state != 0
                                                && entries[(state - 1) as usize].at >= run_start
                                            {
                                                temp_state[place.local.0 as usize] = 0;
                                                open_shares -= 1;
                                            }
                                        }
                                    }
                                }
                                if open_shares > 0 {
                                    change(changed, destination, now);
                                }
                            }
                        } else {
                            // Fast path for the common single-argument call moving the sole open
                            // share temporary: no other argument can move its root.
                            let single_open_move = open_shares == 1
                                && arguments.len() == 1
                                && !matches!(
                                    callee,
                                    Callee::Value(place, _)
                                        if place.projections.is_empty()
                                            && temp_state[place.local.0 as usize] != 0
                                )
                                && matches!(
                                    &arguments[0],
                                    Operand::Move(place, _)
                                        if place.projections.is_empty()
                                            && temp_state[place.local.0 as usize] != 0
                                            && entries[(temp_state[place.local.0 as usize] - 1)
                                                as usize]
                                                .at
                                                >= run_start
                                );
                            if open_shares > 0 && !single_open_move {
                                now += 1;
                                for argument in arguments {
                                    if let Operand::Move(place, _) = argument {
                                        change(changed, place, now);
                                    }
                                }
                            }
                            if let Callee::Value(place, _) = callee {
                                if let Some(temporary) = place.as_local() {
                                    let state = temp_state[temporary.0 as usize];
                                    if state != 0 && locals[temporary.0 as usize].is_lent_callee() {
                                        let entry_index = (state - 1) as usize;
                                        let entry = entries[entry_index];
                                        remaining_targets = remaining_targets.saturating_sub(1);
                                        temp_state[temporary.0 as usize] = 0;
                                        if entry.at >= run_start {
                                            open_shares -= 1;
                                            if let StatementKind::Assign(_, rvalue) =
                                                &body.blocks[entry.share_block].statements
                                                    [entry.share_stmt as usize]
                                                    .kind
                                            {
                                                if let Rvalue::Share(source) = &**rvalue {
                                                    let root = source.local;
                                                    let root_info = locals[root.0 as usize];
                                                    let stable_root = root_info
                                                        .lives_for_the_body()
                                                        || (root_info.is_user_or_temp()
                                                            && !root_info.is_exposed()
                                                            && !root_info.is_fused()
                                                            && changed[root.0 as usize]
                                                                <= entry.at
                                                            && destination.local != root);
                                                    if stable_root
                                                        && stable_projections(body, types, source)
                                                        && decisions.decide(
                                                            mode,
                                                            Rule::Lent,
                                                            || {
                                                                describe(
                                                                    file,
                                                                    id,
                                                                    body,
                                                                    (
                                                                        entry.share_block,
                                                                        Some(
                                                                            entry.share_stmt
                                                                                as usize,
                                                                        ),
                                                                    ),
                                                                )
                                                            },
                                                        )
                                                    {
                                                        lendings.push(Lending {
                                                            local: entry.local,
                                                            write: Some((
                                                                entry.share_block,
                                                                entry.share_stmt as usize,
                                                            )),
                                                            parent: entry.parent,
                                                        });
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            for argument in arguments {
                                let Operand::Move(place, _) = argument else {
                                    continue;
                                };
                                let Some(temporary) = place.as_local() else {
                                    continue;
                                };
                                let state = temp_state[temporary.0 as usize];
                                if state == 0 {
                                    continue;
                                }
                                let entry_index = (state - 1) as usize;
                                let entry = entries[entry_index];
                                let is_lent_arg = locals[temporary.0 as usize].is_lent_call_arg();
                                if is_lent_arg {
                                    remaining_targets = remaining_targets.saturating_sub(1);
                                }
                                // A word made from an immediate owns nothing: no count to hold
                                // for the call, no record, nothing to release after it.
                                if entry.at == 0 {
                                    temp_state[temporary.0 as usize] = 0;
                                    if is_lent_arg
                                        && decisions.decide(mode, Rule::Immediates, || {
                                            describe(file, id, body, (block, None))
                                        })
                                    {
                                        lendings.push(Lending {
                                            local: temporary,
                                            write: None,
                                            parent: entry.parent,
                                        });
                                    }
                                    continue;
                                }
                                // Every `temp_state` temporary has `moves == 1`: this call spends
                                // its unique move.
                                temp_state[temporary.0 as usize] = 0;
                                if entry.at < run_start {
                                    continue;
                                }
                                open_shares -= 1;
                                if !is_lent_arg {
                                    continue;
                                }
                                let StatementKind::Assign(_, rvalue) = &body.blocks
                                    [entry.share_block]
                                    .statements[entry.share_stmt as usize]
                                    .kind
                                else {
                                    continue;
                                };
                                let source = match &**rvalue {
                                    Rvalue::Share(source)
                                    | Rvalue::Use(Operand::Move(source, _))
                                    | Rvalue::Subtype(Operand::Move(source, _))
                                    | Rvalue::WrapNullable(Operand::Move(source, _)) => source,
                                    _ => continue,
                                };
                                let root = source.local;
                                let root_info = locals[root.0 as usize];
                                let stable_root = root_info.lives_for_the_body()
                                    || (root_info.is_user_or_temp()
                                        && !root_info.is_exposed()
                                        && !root_info.is_fused()
                                        && changed[root.0 as usize] <= entry.at
                                        && destination.local != root);
                                if stable_root
                                    && stable_projections(body, types, source)
                                    && decisions.decide(mode, Rule::Lent, || {
                                        describe(
                                            file,
                                            id,
                                            body,
                                            (entry.share_block, Some(entry.share_stmt as usize)),
                                        )
                                    })
                                {
                                    // The temporaries the share was handed through, then its own.
                                    let mut cursor = entry_index;
                                    loop {
                                        let step = entries[cursor];
                                        if step.hop_prev == u32::MAX {
                                            lendings.push(Lending {
                                                local: step.local,
                                                write: Some((
                                                    step.share_block,
                                                    step.share_stmt as usize,
                                                )),
                                                parent: step.parent,
                                            });
                                            break;
                                        }
                                        lendings.push(Lending {
                                            local: step.local,
                                            write: Some((step.hop_block, step.hop_stmt as usize)),
                                            parent: step.parent,
                                        });
                                        cursor = step.hop_prev as usize;
                                    }
                                }
                            }
                            if open_shares > 0 {
                                change(changed, destination, now);
                            }
                        }
                    }
                }
                TerminatorKind::Drop { place, .. }
                | TerminatorKind::Remembered {
                    destination: place, ..
                } if open_shares > 0 => {
                    now += 1;
                    change(changed, place, now);
                }
                _ => {}
            }
            if remaining_targets == 0 && remaining_users == 0 {
                break 'runs;
            }
            match continued_successor(&data.terminator.kind, continued) {
                Some(next) => block = next,
                None => break,
            }
        }
    }
    scratch.lend_clock = now;
    for local in touched.drain(..) {
        temp_state[local.0 as usize] = 0;
    }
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

/// Whether `place` is a lent argument or a lent static/unowning framed closure local whose
/// move into an owned position must take a share (`Rvalue::Share`).
fn is_lent_share_place(body: &Body, closure_locals: &[FrameClosureKind], place: &Place) -> bool {
    if place.projections.contains(&Projection::Deref) {
        return false;
    }
    if is_lent_argument(body, place.local) {
        return true;
    }
    place.projections.is_empty()
        && matches!(
            closure_locals
                .get(place.local.0 as usize)
                .copied()
                .unwrap_or(FrameClosureKind::None),
            FrameClosureKind::Static | FrameClosureKind::DescribedUnowning | FrameClosureKind::Kept
        )
}

/// Whether `place` is a framed described closure local that owns counted captures
/// (`FrameClosureKind::DescribedOwning`): moving it into an owned position (other than
/// `KeepValue`) promotes via `Rvalue::Share` and discards the frame closure via `Drop`.
fn is_owning_frame_closure_place(closure_locals: &[FrameClosureKind], place: &Place) -> bool {
    place.projections.is_empty()
        && closure_locals
            .get(place.local.0 as usize)
            .copied()
            .unwrap_or(FrameClosureKind::None)
            == FrameClosureKind::DescribedOwning
}

/// Writes the conventions of D3 and D4 (and D3 of `shared-function-values`) into `body`,
/// whose lent arguments and lent closure locals are marked: what the backend does when it
/// lowers the composed body with the pass's `BodyCounts`.
///
/// - **Callee / frame closures**: a drop of a lent local is deleted, a move of a lent
///   argument or lent closure into an owned position is a move of a share of it, and a move
///   of an owning framed closure into an owned position (other than `KeepValue`) shares it and
///   drops the frame closure.
/// - **Caller**: an argument a call lends is passed as an uncounted copy; what the caller
///   owned of it (a temporary's share, an owned result, an owning framed closure) is dropped
///   once the call returned, in blocks of their own on the call's return edge. A lent local
///   passed on, and a literal, hold no count to drop.
fn apply_conventions(body: &mut Body, types: &TypeTable, closure_locals: &[FrameClosureKind]) {
    // The locals from here on are the shares this function makes.
    let first_share = body.locals.len();
    let original_blocks = body.blocks.len();
    for index in 0..original_blocks {
        let mut block = BlockId(index as u32);
        // Callee: drops of lent arguments and lent closure locals.
        if let TerminatorKind::Drop { place, target } = &body.blocks[block].terminator.kind {
            if place.projections.is_empty() && body.is_lent(place.local) {
                body.blocks[block].terminator.kind = TerminatorKind::Goto(*target);
            }
        }
        // Callee / frame closures: moves into owned positions in statements.
        let mut statement = 0;
        while statement < body.blocks[block].statements.len() {
            let span = body.blocks[block].statements[statement].span;
            let mut moved_lent: Vec<Place> = Vec::new();
            let mut moved_owning_frame: Vec<Place> = Vec::new();
            let stmt_raises =
                raise::statement_raises(body, types, &body.blocks[block].statements[statement]);
            if let StatementKind::Assign(_, rvalue) = &body.blocks[block].statements[statement].kind
            {
                if let Rvalue::Use(Operand::Move(place, _)) = &**rvalue {
                    if is_lent_share_place(body, closure_locals, place) {
                        let place = place.clone();
                        if let StatementKind::Assign(_, rvalue) =
                            &mut body.blocks[block].statements[statement].kind
                        {
                            **rvalue = Rvalue::Share(place);
                        }
                        statement += 1;
                        continue;
                    }
                    if is_owning_frame_closure_place(closure_locals, place) && !stmt_raises {
                        let place = place.clone();
                        if let StatementKind::Assign(_, rvalue) =
                            &mut body.blocks[block].statements[statement].kind
                        {
                            **rvalue = Rvalue::Share(place.clone());
                        }
                        // Drop the owning frame closure right after the share statement so its
                        // shadow record agrees with composed MIR.
                        let rest_statements =
                            body.blocks[block].statements.split_off(statement + 1);
                        let original_terminator = std::mem::replace(
                            &mut body.blocks[block].terminator,
                            Terminator {
                                kind: TerminatorKind::Unreachable,
                                span,
                            },
                        );
                        let rest_block = body.blocks.alloc(BasicBlock {
                            statements: rest_statements,
                            terminator: original_terminator,
                        });
                        body.blocks[block].terminator = Terminator {
                            kind: TerminatorKind::Drop {
                                place,
                                target: rest_block,
                            },
                            span,
                        };
                        block = rest_block;
                        statement = 0;
                        continue;
                    }
                }
                for place in rvalue_moves(rvalue) {
                    if is_lent_share_place(body, closure_locals, place) {
                        moved_lent.push(place.clone());
                    } else if is_owning_frame_closure_place(closure_locals, place) {
                        moved_owning_frame.push(place.clone());
                    }
                }
            } else if let StatementKind::WriteOut {
                value: Operand::Move(place, _),
                ..
            } = &body.blocks[block].statements[statement].kind
            {
                if is_lent_share_place(body, closure_locals, place) {
                    moved_lent.push(place.clone());
                } else if is_owning_frame_closure_place(closure_locals, place) {
                    moved_owning_frame.push(place.clone());
                }
            }
            for place in moved_lent {
                let share = share_of(body, types, &place, span);
                match &mut body.blocks[block].statements[statement].kind {
                    StatementKind::Assign(_, rvalue) => replace_move(rvalue, &place, share),
                    StatementKind::WriteOut {
                        value: operand @ Operand::Move(..),
                        ..
                    } => {
                        if let Operand::Move(moved, read) = operand {
                            if moved == &place {
                                *operand = Operand::Move(Place::local(share), *read);
                            }
                        }
                    }
                    _ => {}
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
            if !moved_owning_frame.is_empty() {
                for place in &moved_owning_frame {
                    let share = share_of(body, types, place, span);
                    match &mut body.blocks[block].statements[statement].kind {
                        StatementKind::Assign(_, rvalue) => replace_move(rvalue, place, share),
                        StatementKind::WriteOut {
                            value: operand @ Operand::Move(..),
                            ..
                        } => {
                            if let Operand::Move(moved, read) = operand {
                                if moved == place {
                                    *operand = Operand::Move(Place::local(share), *read);
                                }
                            }
                        }
                        _ => {}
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
                                Box::new(Rvalue::Share(place.clone())),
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
                // Place the owning frame closures' drops before the statement when it cannot
                // raise (so they do not cross anything they did not cross in composed MIR),
                // or right after it (+ its share StorageDeads) when it can raise.
                let split_at = if !stmt_raises {
                    statement
                } else {
                    let mut after = statement + 1;
                    while matches!(
                        body.blocks[block].statements.get(after),
                        Some(Statement {
                            kind: StatementKind::StorageDead(local),
                            ..
                        }) if local.0 as usize >= first_share
                    ) {
                        after += 1;
                    }
                    after
                };
                let rest_statements = body.blocks[block].statements.split_off(split_at);
                let original_terminator = std::mem::replace(
                    &mut body.blocks[block].terminator,
                    Terminator {
                        kind: TerminatorKind::Unreachable,
                        span,
                    },
                );
                let rest_block = body.blocks.alloc(BasicBlock {
                    statements: rest_statements,
                    terminator: original_terminator,
                });
                let mut next_target = rest_block;
                for place in moved_owning_frame.iter().skip(1).rev() {
                    next_target = body.blocks.alloc(BasicBlock {
                        statements: Vec::new(),
                        terminator: Terminator {
                            kind: TerminatorKind::Drop {
                                place: place.clone(),
                                target: next_target,
                            },
                            span,
                        },
                    });
                }
                body.blocks[block].terminator = Terminator {
                    kind: TerminatorKind::Drop {
                        place: moved_owning_frame[0].clone(),
                        target: next_target,
                    },
                    span,
                };
                block = rest_block;
                if !stmt_raises {
                    // Advance past the statement (now at index 0 of `rest_block`) and its
                    // share `StorageDead`s.
                    statement = 1;
                    while matches!(
                        body.blocks[block].statements.get(statement),
                        Some(Statement {
                            kind: StatementKind::StorageDead(local),
                            ..
                        }) if local.0 as usize >= first_share
                    ) {
                        statement += 1;
                    }
                } else {
                    statement = 0;
                }
                continue;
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
        // The call: what it lends, and what it moves of lent arguments or frame closures into
        // owned positions.
        let span = body.blocks[block].terminator.span;
        let call_term_raises = raise::terminator_raises(&body.blocks[block].terminator);
        let mut held: Vec<Place> = Vec::new();
        let mut shared: Vec<(usize, Place)> = Vec::new();
        let mut pre_dropped_frames: Vec<Place> = Vec::new();
        let mut keep_value_copy_arg1 = false;
        if let call @ TerminatorKind::Call {
            callee, arguments, ..
        } = &body.blocks[block].terminator.kind
        {
            let is_keep_value = matches!(callee, Callee::Composer(ComposerOperation::KeepValue(_)));
            for (position, argument) in arguments.iter().enumerate() {
                let Operand::Move(place, _) = argument else {
                    continue;
                };
                // `KeepValue` compares a framed closure in-frame and promotes only on
                // mismatch: pass an unowning framed closure as an uncounted copy, and leave
                // an owning framed closure moved directly into `KeepValue`.
                if is_keep_value && position == 1 && place.projections.is_empty() {
                    match closure_locals
                        .get(place.local.0 as usize)
                        .copied()
                        .unwrap_or(FrameClosureKind::None)
                    {
                        FrameClosureKind::DescribedUnowning => {
                            keep_value_copy_arg1 = true;
                            continue;
                        }
                        FrameClosureKind::DescribedOwning => continue,
                        _ => {}
                    }
                }
                if lends_argument(call, position) {
                    if !(body.is_lent(place.local)
                        && !place.projections.contains(&Projection::Deref))
                    {
                        held.push(place.clone());
                    }
                } else if is_lent_share_place(body, closure_locals, place) {
                    shared.push((position, place.clone()));
                } else if is_owning_frame_closure_place(closure_locals, place) {
                    shared.push((position, place.clone()));
                    if call_term_raises {
                        held.push(place.clone());
                    } else {
                        pre_dropped_frames.push(place.clone());
                    }
                }
            }
        } else {
            continue;
        }
        let mut call_shares: Vec<LocalId> = Vec::new();
        for (position, place) in shared {
            let share = share_of(body, types, &place, span);
            call_shares.push(share);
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
        if !pre_dropped_frames.is_empty() {
            let call_terminator = std::mem::replace(
                &mut body.blocks[block].terminator,
                Terminator {
                    kind: TerminatorKind::Unreachable,
                    span,
                },
            );
            let call_block = body.blocks.alloc(BasicBlock {
                statements: Vec::new(),
                terminator: call_terminator,
            });
            let mut next_target = call_block;
            for place in pre_dropped_frames.iter().skip(1).rev() {
                next_target = body.blocks.alloc(BasicBlock {
                    statements: Vec::new(),
                    terminator: Terminator {
                        kind: TerminatorKind::Drop {
                            place: place.clone(),
                            target: next_target,
                        },
                        span,
                    },
                });
            }
            body.blocks[block].terminator = Terminator {
                kind: TerminatorKind::Drop {
                    place: pre_dropped_frames[0].clone(),
                    target: next_target,
                },
                span,
            };
            block = call_block;
        }
        // The drops of what the call was lent, and `StorageDead` for any shares created for
        // its owned arguments, on its return edge.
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
            if !call_shares.is_empty() {
                let statements = call_shares
                    .into_iter()
                    .rev()
                    .map(|share| Statement {
                        kind: StatementKind::StorageDead(share),
                        span,
                    })
                    .collect();
                entry = body.blocks.alloc(BasicBlock {
                    statements,
                    terminator: Terminator {
                        kind: TerminatorKind::Goto(entry),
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
                    if let (true, Operand::Move(place, read)) = (
                        lends[position] || (keep_value_copy_arg1 && position == 1),
                        &*argument,
                    ) {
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
        Rvalue::TakeNullable(place) => return vec![place],
        Rvalue::Borrow { .. }
        | Rvalue::Discriminant(_)
        | Rvalue::Share(_)
        | Rvalue::WeakMake(_)
        | Rvalue::WeakRead(_)
        | Rvalue::TryResult
        | Rvalue::CaughtError
        | Rvalue::ErrorMatches(..)
        | Rvalue::ErrorIsFatal(_) => {}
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
        is_cell: false,
        is_weak: false,
        name: None,
        binding: None,
        is_inline_parameter: false,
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
/// copy (none for an immediate or an element), the block whose drop of it goes, and its direct
/// alias parent for R3's `alias_roots`.
#[derive(Clone, Copy)]
struct Fusion {
    local: LocalId,
    share: Option<(BlockId, usize)>,
    drop: BlockId,
    parent: LocalId,
}

/// A temporary whose window is open in the current run.
#[derive(Clone, Copy)]
struct Candidate {
    local: LocalId,
    origin: Origin,
    /// Its last use was the operand of a built-in that reads first, then releases: only its
    /// drop may follow.
    finished: bool,
    /// Where it was written: a statement (`written_stmt != u32::MAX`), or the terminator of
    /// `written_block` (`written_stmt == u32::MAX`).
    written_block: BlockId,
    written_stmt: u32,
    /// Its mentions in the run so far, its write included.
    seen: u32,
    /// Head of the singly-linked list of borrow aliases in [`Windows::aliases`] (`u32::MAX`
    /// for none).
    first_alias: u32,
    /// Direct alias parent local for R3's `alias_roots`.
    parent: LocalId,
}

/// Whether `ty` is a scalar a word holds as an immediate: at most 32 bits (D6 of
/// `uniform-words`).
#[inline]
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
        Rvalue::Box(Operand::Constant(constant)) => matches!(
            constant,
            Constant::Null(_)
                | Constant::Byte(_)
                | Constant::Short(_)
                | Constant::Int(_)
                | Constant::Float(_)
                | Constant::Bool(_)
                | Constant::Char(_)
        ),
        Rvalue::Box(Operand::Copy(place, _) | Operand::Move(place, _)) => {
            if place.projections.is_empty() {
                is_immediate_scalar(&body.locals[place.local].ty)
            } else {
                place
                    .try_ty(body, types)
                    .is_some_and(|ty| is_immediate_scalar(&ty))
            }
        }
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
    scratch: &mut CountScratch,
) {
    let types = &file.types;
    let count = body.locals.len();
    let allow_fusion = mode.enables(Rule::Fusion);
    let allow_immediates = mode.enables(Rule::Immediates);
    let ignores_calls = mode.fault() == Some(Fault::FusionIgnoresCalls);
    let locals = &scratch.locals;
    let table = &mut scratch.windows;
    table.prepare(count);
    let operands = &mut scratch.operands;
    let fused = &mut scratch.fused;
    // Each run: a block that is not continued, then the blocks continued into it, followed
    // in place as `crossing_locals` follows them, with no list of runs built.
    for first in 0..body.blocks.len() {
        if continued[first] {
            continue;
        }
        table.close_all();
        let mut next = Some(BlockId(first as u32));
        while let Some(block) = next {
            let data = &body.blocks[block];
            next = continued_successor(&data.terminator.kind, continued);
            for (index, statement) in data.statements.iter().enumerate() {
                if table.open_count > 0 {
                    match &statement.kind {
                        StatementKind::StorageLive(_)
                        | StatementKind::StorageDead(_)
                        | StatementKind::GroupStart(_)
                        | StatementKind::GroupEnd(_)
                        | StatementKind::AccessDepth { .. }
                        | StatementKind::EndAccesses { .. } => continue,
                        _ => {}
                    }
                    visit_statement_touches(statement, |local, touch| {
                        table.use_one(local, touch, |alias| {
                            statement_keeps_alias(statement, alias)
                        });
                    });
                }
                if let StatementKind::Assign(place, rvalue) = &statement.kind {
                    if let Some(destination) = place.as_local() {
                        let info = locals[destination.0 as usize];
                        match &**rvalue {
                            Rvalue::Share(of) if allow_fusion && info.is_fuse_candidate() => {
                                table.open(
                                    destination,
                                    Origin::Share,
                                    block,
                                    index as u32,
                                    if of.local != destination {
                                        of.local
                                    } else {
                                        NO_LOCAL
                                    },
                                );
                            }
                            rvalue
                                if allow_immediates
                                    && info.is_fuse_candidate()
                                    && is_known_immediate(body, types, rvalue) =>
                            {
                                table.open(
                                    destination,
                                    Origin::Immediate,
                                    block,
                                    index as u32,
                                    box_alias_parent(rvalue, destination),
                                );
                            }
                            Rvalue::Borrow {
                                place: borrowed, ..
                            } if table.open_count > 0 && info.is_temp() && info.writes() == 1 => {
                                table.borrow(destination, borrowed.local);
                            }
                            _ => {}
                        }
                    }
                    if table.open_count > 0 && rvalue_releases(rvalue) {
                        table.close_all();
                    }
                }
            }
            let terminator = &data.terminator.kind;
            match terminator {
                TerminatorKind::Drop { place, .. } if place.projections.is_empty() => {
                    if table.open_count > 0 {
                        let local = place.local;
                        match table.take(local) {
                            Some(mut candidate) => {
                                candidate.seen += 1;
                                let whole = candidate.seen == locals[local.0 as usize].total
                                    && table.aliases_seen(candidate.first_alias, locals);
                                let rule = match candidate.origin {
                                    Origin::Immediate => Rule::Immediates,
                                    Origin::Share | Origin::Element => Rule::Fusion,
                                };
                                let written = (
                                    candidate.written_block,
                                    (candidate.written_stmt != u32::MAX)
                                        .then_some(candidate.written_stmt as usize),
                                );
                                let decided = whole
                                    && decisions
                                        .decide(mode, rule, || describe(file, id, body, written));
                                if decided {
                                    fused.push(Fusion {
                                        local,
                                        share: match (candidate.origin, written) {
                                            (Origin::Share, (block, Some(index))) => {
                                                Some((block, index))
                                            }
                                            _ => None,
                                        },
                                        drop: block,
                                        parent: candidate.parent,
                                    });
                                    if table.open_count == 0 {
                                        table.close_all();
                                    }
                                } else {
                                    table.close_all();
                                }
                            }
                            None => {
                                table.use_one(local, Touch::Move, |_| false);
                                table.close_all();
                            }
                        }
                    }
                }
                TerminatorKind::Call {
                    callee,
                    arguments,
                    destination,
                    ..
                } => {
                    if table.open_count > 0 {
                        let effect = match callee {
                            Callee::Builtin(_) => callee_effect(callee),
                            _ if ignores_calls => BuiltinEffect::RunsNoCode,
                            callee => callee_effect(callee),
                        };
                        let record_operands = effect == BuiltinEffect::ReadsThenReleases;
                        if record_operands {
                            operands.clear();
                        }
                        if let Callee::Value(place, _) = callee {
                            if record_operands {
                                operands.push(table.root(place.local));
                            }
                            table.use_one(place.local, Touch::Use, |_| false);
                        }
                        for argument in arguments {
                            visit_operand(argument, &mut |local, touch| {
                                if record_operands {
                                    operands.push(table.root(local));
                                }
                                table.use_one(local, touch, |_| false);
                            });
                        }
                        if !destination.projections.is_empty() {
                            if record_operands {
                                operands.push(table.root(destination.local));
                            }
                            table.use_one(destination.local, Touch::Use, |_| false);
                        }
                        match effect {
                            BuiltinEffect::RunsNoCode => {}
                            BuiltinEffect::ReadsThenReleases => table.finish_all_but(operands),
                            BuiltinEffect::RunsCode => table.close_all(),
                        }
                        if destination.projections.is_empty() && table.open_count > 0 {
                            table.use_one(destination.local, Touch::Write, |_| false);
                        }
                    }
                    if allow_fusion {
                        if let (Callee::Builtin(builtin), Some(result)) =
                            (callee, destination.as_local())
                        {
                            if shares_out_an_element(*builtin)
                                && locals[result.0 as usize].is_fuse_candidate()
                            {
                                let parent = match arguments.first() {
                                    Some(Operand::Copy(list, _) | Operand::Move(list, _))
                                        if list.local != result =>
                                    {
                                        list.local
                                    }
                                    _ => NO_LOCAL,
                                };
                                table.open(result, Origin::Element, block, u32::MAX, parent);
                            }
                        }
                    }
                }
                TerminatorKind::Remembered { .. }
                | TerminatorKind::Drop { .. }
                | TerminatorKind::ProtectedCall { .. } => {
                    if table.open_count > 0 {
                        visit_all_terminator_touches(terminator, |local, touch| {
                            table.use_one(local, touch, |_| false);
                        });
                        table.close_all();
                    }
                }
                TerminatorKind::Goto(_)
                | TerminatorKind::SwitchInt { .. }
                | TerminatorKind::Return
                | TerminatorKind::Unreachable => {
                    if table.open_count > 0 {
                        visit_all_terminator_touches(terminator, |local, touch| {
                            table.use_one(local, touch, |_| false);
                        });
                    }
                }
            }
        }
    }
    table.close_all();
}

/// Whether `statement` keeps the borrow alias `local` (copied/moved whole into a place or
/// captured by a closure). Only called when `local` is an active borrow alias of an open
/// fusion candidate.
#[inline]
fn statement_keeps_alias(statement: &Statement, local: LocalId) -> bool {
    match &statement.kind {
        StatementKind::Assign(_, rvalue) => match &**rvalue {
            Rvalue::Closure { .. } => true,
            Rvalue::Use(operand)
            | Rvalue::WrapNullable(operand)
            | Rvalue::Subtype(operand)
            | Rvalue::Keep(operand)
            | Rvalue::Box(operand) => operand_is_whole(operand, local),
            Rvalue::Aggregate(_, parts) => parts.iter().any(|part| operand_is_whole(part, local)),
            _ => false,
        },
        _ => false,
    }
}

/// A decided last-use move (R3 of D6): the share `t = share L` at `share` (writing `target`,
/// written once in the body) made `t = move L`, and the drop of `L` that ends the block `drop`
/// made a goto.
#[derive(Clone, Copy)]
pub struct HandOn {
    share: (BlockId, usize),
    target: LocalId,
    drop: BlockId,
}

/// A share of a whole owned local that may become its last use: where, the temporary it writes,
/// and whether that temporary (or one it was handed to whole) was consumed since.
#[derive(Clone, Copy)]
struct PendingHandOn {
    share: (BlockId, usize),
    root: LocalId,
    target: LocalId,
    consumed: bool,
}

/// The root a lent local reaches: the local `local` is an alias of (a lent copy of a place
/// rooted at it, an element lent out of a list it lends), or `local` itself.
#[inline]
fn alias_root(roots: &[u32], local: LocalId) -> LocalId {
    match roots[local.0 as usize] {
        0 => local,
        root => LocalId(root - 1),
    }
}

/// Path-compresses the single-write lent parent links in `roots` for every index in `indices`
/// with a cycle guard of `max_hops`, resolving multi-hop chains regardless of block order in
/// O(|indices|).
fn compress_alias_chains(
    roots: &mut [u32],
    chain: &mut Vec<usize>,
    indices: impl IntoIterator<Item = usize>,
    max_hops: usize,
) {
    for index in indices {
        if roots[index] == 0 {
            continue;
        }
        chain.clear();
        let mut cursor = index;
        while let Some(next) = roots[cursor].checked_sub(1) {
            let next = next as usize;
            if next == cursor || chain.len() >= max_hops {
                cursor = next;
                break;
            }
            chain.push(cursor);
            cursor = next;
        }
        for &node in chain.iter() {
            roots[node] = if cursor == node { 0 } else { cursor as u32 + 1 };
        }
    }
}

/// Test helper preserving the direct body-scan form of [`alias_roots`] for unit tests.
#[cfg(test)]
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
                        if let Capture::Borrowed(of) = capture {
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
        } else if let TerminatorKind::ProtectedCall {
            captures,
            result_slot,
            return_slot,
            ..
        } = &data.terminator.kind
        {
            for capture in captures {
                blocked[capture.local.0 as usize] = true;
            }
            if let Some(slot) = result_slot {
                blocked[slot.0 as usize] = true;
            }
            if let Some(slot) = return_slot {
                blocked[slot.0 as usize] = true;
            }
        }
    }
    let mut chain = Vec::new();
    compress_alias_chains(&mut roots, &mut chain, 0..count, count);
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
/// without either local becoming lent, with the source whole-dropped and not directly borrowed.
fn may_hand_on(mode: &Mode, scratch: &CountScratch) -> bool {
    if !mode.enables(Rule::LastUse) || mode.is_naive() || scratch.whole_shares.is_empty() {
        return false;
    }
    scratch.whole_shares.iter().any(|&(target, source)| {
        let t = scratch.locals[target.0 as usize];
        let s = scratch.locals[source.0 as usize];
        t.writes() == 1
            && !t.is_lent()
            && !s.is_lent()
            && !s.is_borrowed()
            && !s.is_frame_closure()
            && s.is_dropped()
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
    has_any_borrow: bool,
    scratch: &mut CountScratch,
) {
    let count = body.locals.len();
    let lent_count = scratch.fused.len() + scratch.lendings.len();
    let has_roots = lent_count > 0;
    if has_roots {
        if scratch.roots.len() < count {
            scratch.roots.resize(count, 0);
        }
        let mut has_multi_hop = false;
        for fusion in &scratch.fused {
            if fusion.parent != NO_LOCAL && fusion.parent != fusion.local {
                scratch.roots[fusion.local.0 as usize] = fusion.parent.0 + 1;
                if scratch.locals[fusion.parent.0 as usize].is_lent() {
                    has_multi_hop = true;
                }
            }
        }
        for lending in &scratch.lendings {
            if lending.parent != NO_LOCAL && lending.parent != lending.local {
                scratch.roots[lending.local.0 as usize] = lending.parent.0 + 1;
                if scratch.locals[lending.parent.0 as usize].is_lent() {
                    has_multi_hop = true;
                }
            }
        }
        if has_multi_hop {
            compress_alias_chains(
                &mut scratch.roots,
                &mut scratch.chain,
                scratch
                    .fused
                    .iter()
                    .map(|f| f.local.0 as usize)
                    .chain(scratch.lendings.iter().map(|l| l.local.0 as usize)),
                lent_count.min(count),
            );
        }
        // Any borrow or capture of a lent alias also blocks its root from R3 hand-on.
        if has_any_borrow {
            for fusion in &scratch.fused {
                if scratch.locals[fusion.local.0 as usize].is_borrowed() {
                    let root = alias_root(&scratch.roots, fusion.local);
                    scratch.locals[root.0 as usize].flags |= FLAG_BORROWED;
                }
            }
            for lending in &scratch.lendings {
                if scratch.locals[lending.local.0 as usize].is_borrowed() {
                    let root = alias_root(&scratch.roots, lending.local);
                    scratch.locals[root.0 as usize].flags |= FLAG_BORROWED;
                }
            }
        }
    }

    let mut remaining_shares = 0u32;
    for &(target, source) in &scratch.whole_shares {
        let t = scratch.locals[target.0 as usize];
        let s = scratch.locals[source.0 as usize];
        if t.writes() == 1
            && !t.is_lent()
            && !s.is_lent()
            && !s.is_borrowed()
            && !s.is_frame_closure()
            && s.is_dropped()
        {
            remaining_shares += 1;
        }
    }
    if remaining_shares == 0 {
        if has_roots {
            for fusion in &scratch.fused {
                scratch.roots[fusion.local.0 as usize] = 0;
            }
            for lending in &scratch.lendings {
                scratch.roots[lending.local.0 as usize] = 0;
            }
        }
        return;
    }

    if scratch.pending_slot.len() < count {
        scratch.pending_slot.resize(count, 0);
    }
    if scratch.shared_by.len() < count {
        scratch.shared_by.resize(count, 0);
    }
    scratch.pending_pool.clear();
    scratch.opened.clear();
    scratch.marked.clear();
    scratch.consumed_roots.clear();

    let locals = &scratch.locals;
    let roots = &scratch.roots;
    let pending_slot = &mut scratch.pending_slot;
    let shared_by = &mut scratch.shared_by;
    let pending_pool = &mut scratch.pending_pool;
    let opened = &mut scratch.opened;
    let marked = &mut scratch.marked;
    let consumed_roots = &mut scratch.consumed_roots;
    let handed = &mut scratch.handed;

    let mut open_pending = 0u32;

    let reset_run = |pending_slot: &mut [u32],
                     shared_by: &mut [u32],
                     pending_pool: &mut Vec<PendingHandOn>,
                     opened: &mut Vec<LocalId>,
                     marked: &mut Vec<LocalId>,
                     consumed_roots: &mut Vec<LocalId>,
                     open_pending: &mut u32| {
        for local in opened.drain(..) {
            pending_slot[local.0 as usize] = 0;
        }
        for temporary in marked.drain(..) {
            shared_by[temporary.0 as usize] = 0;
        }
        pending_pool.clear();
        consumed_roots.clear();
        *open_pending = 0;
    };

    // A mention of `local` (other than by the share or the decided drop) cancels a pending
    // share of it, and of the root it aliases.
    let cancel = |pending_slot: &mut [u32], open_pending: &mut u32, local: LocalId| {
        if pending_slot[local.0 as usize] != 0 {
            pending_slot[local.0 as usize] = 0;
            *open_pending -= 1;
        }
        if has_roots {
            let root = alias_root(roots, local);
            if root != local && pending_slot[root.0 as usize] != 0 {
                pending_slot[root.0 as usize] = 0;
                *open_pending -= 1;
            }
        }
    };

    // Any call, weak read, or drop that may run a drop hook after a share has been consumed
    // (and before `Drop(root)`) could observe `root`'s early death through a `@Weak` reference,
    // `WeakReference`, or drop hook: cancel already-consumed pending hand-ons so `root` stays
    // alive until its scope drop, matching naive semantics.
    let cancel_consumed =
        |pending_slot: &mut [u32], open_pending: &mut u32, consumed_roots: &mut Vec<LocalId>| {
            for root in consumed_roots.drain(..) {
                if pending_slot[root.0 as usize] != 0 {
                    pending_slot[root.0 as usize] = 0;
                    *open_pending -= 1;
                }
            }
        };

    let consume = |pending_slot: &[u32],
                   pending_pool: &mut [PendingHandOn],
                   shared_by: &[u32],
                   consumed_roots: &mut Vec<LocalId>,
                   temporary: LocalId| {
        let slot = shared_by[temporary.0 as usize];
        if slot != 0 {
            let entry = &mut pending_pool[(slot - 1) as usize];
            if pending_slot[entry.root.0 as usize] == slot && !entry.consumed {
                entry.consumed = true;
                consumed_roots.push(entry.root);
            }
        }
    };

    let is_r3_source = |info: LocalScan| {
        info.is_user_or_temp()
            && !info.is_lent()
            && !info.is_borrowed()
            && !info.is_frame_closure()
            && info.is_counted()
            && info.is_dropped()
    };

    'runs: for first in 0..body.blocks.len() {
        if continued[first] {
            continue;
        }
        if !opened.is_empty() || !marked.is_empty() {
            reset_run(
                pending_slot,
                shared_by,
                pending_pool,
                opened,
                marked,
                consumed_roots,
                &mut open_pending,
            );
        }
        if remaining_shares == 0 {
            break;
        }
        let mut next = Some(BlockId(first as u32));
        while let Some(block) = next {
            let data = &body.blocks[block];
            next = continued_successor(&data.terminator.kind, continued);
            for (index, statement) in data.statements.iter().enumerate() {
                if open_pending == 0 {
                    if remaining_shares == 0 {
                        break 'runs;
                    }
                    if !marked.is_empty() {
                        reset_run(
                            pending_slot,
                            shared_by,
                            pending_pool,
                            opened,
                            marked,
                            consumed_roots,
                            &mut open_pending,
                        );
                    }
                    if let StatementKind::Assign(place, rvalue) = &statement.kind {
                        if let (Some(t), Rvalue::Share(of)) = (place.as_local(), &**rvalue) {
                            if of.projections.is_empty() {
                                let t_info = locals[t.0 as usize];
                                if t_info.is_temp()
                                    && t_info.writes() == 1
                                    && !t_info.is_lent()
                                    && is_r3_source(locals[of.local.0 as usize])
                                {
                                    let slot = pending_pool.len() as u32 + 1;
                                    pending_pool.push(PendingHandOn {
                                        share: (block, index),
                                        root: of.local,
                                        target: t,
                                        consumed: false,
                                    });
                                    pending_slot[of.local.0 as usize] = slot;
                                    opened.push(of.local);
                                    open_pending = 1;
                                    shared_by[t.0 as usize] = slot;
                                    marked.push(t);
                                    remaining_shares = remaining_shares.saturating_sub(1);
                                }
                            }
                        }
                    }
                    continue;
                }
                match &statement.kind {
                    StatementKind::StorageLive(_)
                    | StatementKind::StorageDead(_)
                    | StatementKind::GroupStart(_)
                    | StatementKind::GroupEnd(_)
                    | StatementKind::AccessDepth { .. }
                    | StatementKind::EndAccesses { .. } => continue,
                    StatementKind::Assign(_, rvalue)
                        if matches!(&**rvalue, Rvalue::WeakRead(_))
                            && !consumed_roots.is_empty() =>
                    {
                        cancel_consumed(pending_slot, &mut open_pending, consumed_roots);
                    }
                    _ => {}
                }
                // A move into a temporary hands the count on rather than consuming it.
                let hands_to_temporary = matches!(&statement.kind,
                StatementKind::Assign(place, rvalue)
                    if place.as_local().is_some_and(|destination| {
                        locals[destination.0 as usize].is_temp()
                    }) && match &**rvalue {
                        Rvalue::Use(_) | Rvalue::Subtype(_) | Rvalue::WrapNullable(_) => true,
                        Rvalue::Box(Operand::Move(from, _)) => from.as_local().is_some_and(|local| {
                            locals[local.0 as usize].is_counted()
                                && !body.locals[local].ty.is_function_value()
                        }),
                        _ => false,
                    });
                visit_statement_touches(statement, |local, touch| {
                    if touch == Touch::Move && !hands_to_temporary {
                        consume(pending_slot, pending_pool, shared_by, consumed_roots, local);
                    }
                    // Unconditionally cancel any pending share of `local` (even when `local` is
                    // itself the target temporary of an earlier share, so `Temporary` R3 sources
                    // are still cancelled when later read). Since non-lent temporaries never
                    // appear in `roots`, cancelling `local` never cancels an ancestor's pending
                    // share.
                    cancel(pending_slot, &mut open_pending, local);
                });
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
                        if from.projections.is_empty()
                            && locals[to.0 as usize].writes() == 1
                            && !locals[to.0 as usize].is_lent()
                        {
                            let from_slot = shared_by[from.local.0 as usize];
                            if from_slot != 0 {
                                if shared_by[to.0 as usize] == 0 {
                                    marked.push(to);
                                }
                                shared_by[to.0 as usize] = from_slot;
                            }
                        }
                    }
                    if let (Some(t), Rvalue::Share(of)) = (place.as_local(), &**rvalue) {
                        if of.projections.is_empty() {
                            let t_info = locals[t.0 as usize];
                            if t_info.is_temp()
                                && t_info.writes() == 1
                                && !t_info.is_lent()
                                && is_r3_source(locals[of.local.0 as usize])
                            {
                                let slot = pending_pool.len() as u32 + 1;
                                pending_pool.push(PendingHandOn {
                                    share: (block, index),
                                    root: of.local,
                                    target: t,
                                    consumed: false,
                                });
                                if pending_slot[of.local.0 as usize] == 0 {
                                    open_pending += 1;
                                    opened.push(of.local);
                                }
                                pending_slot[of.local.0 as usize] = slot;
                                if shared_by[t.0 as usize] == 0 {
                                    marked.push(t);
                                }
                                shared_by[t.0 as usize] = slot;
                                remaining_shares = remaining_shares.saturating_sub(1);
                            }
                        }
                    }
                }
            }
            if open_pending == 0 {
                if remaining_shares == 0 {
                    break 'runs;
                }
                continue;
            }
            let terminator = &data.terminator.kind;
            match terminator {
                TerminatorKind::Drop { place, .. } => {
                    let local = place.local;
                    let decided = if place.projections.is_empty() {
                        let slot = pending_slot[local.0 as usize];
                        if slot != 0 {
                            pending_slot[local.0 as usize] = 0;
                            open_pending -= 1;
                            let share = pending_pool[(slot - 1) as usize];
                            if share.consumed {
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
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if !decided {
                        // A drop releases: what it frees may be an alias's object, and a drop
                        // hook (directly or behind `Any`, interfaces, open/imported classes,
                        // collections, or closures) can observe previously-consumed hand-ons
                        // through weak references.
                        if !consumed_roots.is_empty()
                            && file.types.may_run_drop_hook(&body.locals[local].ty)
                        {
                            cancel_consumed(pending_slot, &mut open_pending, consumed_roots);
                        }
                        cancel(pending_slot, &mut open_pending, local);
                    }
                }
                TerminatorKind::Call {
                    callee,
                    arguments,
                    destination,
                    ..
                } => {
                    if !consumed_roots.is_empty() {
                        cancel_consumed(pending_slot, &mut open_pending, consumed_roots);
                    }
                    if let Callee::Value(place, _) = callee {
                        cancel(pending_slot, &mut open_pending, place.local);
                    }
                    for (argument_index, argument) in arguments.iter().enumerate() {
                        // Use the true argument index in `arguments`, not an index into a
                        // flattened touches list (which omits `Operand::Constant`).
                        let lent_argument = lends_argument(terminator, argument_index);
                        visit_operand(argument, &mut |local, touch| {
                            if touch == Touch::Move && !lent_argument {
                                consume(
                                    pending_slot,
                                    pending_pool,
                                    shared_by,
                                    consumed_roots,
                                    local,
                                );
                            }
                            cancel(pending_slot, &mut open_pending, local);
                        });
                    }
                    cancel(pending_slot, &mut open_pending, destination.local);
                }
                _ => {
                    visit_all_terminator_touches(terminator, |local, touch| {
                        if touch == Touch::Move {
                            consume(pending_slot, pending_pool, shared_by, consumed_roots, local);
                        }
                        cancel(pending_slot, &mut open_pending, local);
                    });
                }
            }
        }
    }
    reset_run(
        pending_slot,
        shared_by,
        pending_pool,
        opened,
        marked,
        consumed_roots,
        &mut open_pending,
    );
    if has_roots {
        for fusion in &scratch.fused {
            scratch.roots[fusion.local.0 as usize] = 0;
        }
        for lending in &scratch.lendings {
            scratch.roots[lending.local.0 as usize] = 0;
        }
    }
}

/// Whether `operand` is the whole local `local`, copied or moved.
fn operand_is_whole(operand: &Operand, local: LocalId) -> bool {
    matches!(operand, Operand::Copy(place, _) | Operand::Move(place, _)
        if place.local == local && place.projections.is_empty())
}

/// Tag bit on [`Windows::slot`] distinguishing a borrow alias from an open candidate.
const ALIAS_TAG: u32 = 1 << 31;

/// One temporary borrow of an open fusion candidate, linked on its root candidate.
#[derive(Clone, Copy)]
struct AliasEntry {
    local: LocalId,
    root: LocalId,
    seen: u32,
    next_of_root: u32,
}

/// The open windows of the R2 walk, by local: one 4-byte-per-local sparse index (`slot`,
/// kept all-zero between runs and bodies) indexing compact dense pools of active candidates
/// and borrow aliases, so every step is constant time and the working set stays 20x smaller
/// than per-local option/vector tables (keeping `string-fields-4096` inside cache).
#[derive(Default)]
struct Windows {
    /// Per local: `0` = inactive, `idx + 1` = open candidate in `pool[idx]`,
    /// `ALIAS_TAG | idx` = borrow alias in `aliases[idx]`.
    slot: Vec<u32>,
    pool: Vec<Candidate>,
    open_count: u32,
    aliases: Vec<AliasEntry>,
}

impl Windows {
    fn prepare(&mut self, count: usize) {
        if self.slot.len() < count {
            self.slot.resize(count, 0);
        }
        self.pool.clear();
        self.aliases.clear();
        self.open_count = 0;
    }

    fn open(
        &mut self,
        local: LocalId,
        origin: Origin,
        written_block: BlockId,
        written_stmt: u32,
        parent: LocalId,
    ) {
        let index = self.pool.len() as u32;
        self.pool.push(Candidate {
            local,
            origin,
            finished: false,
            written_block,
            written_stmt,
            seen: 1,
            first_alias: u32::MAX,
            parent,
        });
        self.slot[local.0 as usize] = index + 1;
        self.open_count += 1;
    }

    /// A code point or run end: every window closes and every borrow alias is forgotten.
    fn close_all(&mut self) {
        if self.pool.is_empty() && self.aliases.is_empty() {
            return;
        }
        for candidate in self.pool.drain(..) {
            self.slot[candidate.local.0 as usize] = 0;
        }
        for alias in self.aliases.drain(..) {
            self.slot[alias.local.0 as usize] = 0;
        }
        self.open_count = 0;
    }

    /// A built-in that reads `operands` first, then releases: the candidates among its
    /// operands may only be dropped from now on, every other window closes.
    fn finish_all_but(&mut self, operands: &[LocalId]) {
        for candidate in &mut self.pool {
            let slot = &mut self.slot[candidate.local.0 as usize];
            if *slot == 0 {
                continue;
            }
            if operands.contains(&candidate.local) {
                candidate.finished = true;
            } else {
                *slot = 0;
                self.open_count -= 1;
            }
        }
        if self.open_count == 0 {
            self.close_all();
        }
    }

    /// The candidate `local` stands for: itself, or the candidate it borrows.
    #[inline]
    fn root(&self, local: LocalId) -> LocalId {
        let entry = self.slot[local.0 as usize];
        if entry & ALIAS_TAG != 0 {
            self.aliases[(entry & !ALIAS_TAG) as usize].root
        } else {
            local
        }
    }

    fn borrow(&mut self, alias: LocalId, borrowed: LocalId) {
        let root = self.root(borrowed);
        let root_entry = self.slot[root.0 as usize];
        if root_entry == 0 || (root_entry & ALIAS_TAG != 0) || self.slot[alias.0 as usize] != 0 {
            return;
        }
        let root_candidate = &mut self.pool[(root_entry - 1) as usize];
        let alias_index = self.aliases.len() as u32;
        self.aliases.push(AliasEntry {
            local: alias,
            root,
            seen: 1,
            next_of_root: root_candidate.first_alias,
        });
        root_candidate.first_alias = alias_index;
        self.slot[alias.0 as usize] = ALIAS_TAG | alias_index;
    }

    /// Removes the candidate `local` from the table, at its drop.
    #[inline]
    fn take(&mut self, local: LocalId) -> Option<Candidate> {
        let entry = self.slot[local.0 as usize];
        if entry == 0 || (entry & ALIAS_TAG != 0) {
            return None;
        }
        self.slot[local.0 as usize] = 0;
        self.open_count -= 1;
        Some(self.pool[(entry - 1) as usize])
    }

    /// Whether every borrow of a candidate was mentioned in the run as often as in the body.
    #[inline]
    fn aliases_seen(&self, first_alias: u32, locals: &[LocalScan]) -> bool {
        let mut cursor = first_alias;
        while cursor != u32::MAX {
            let alias = &self.aliases[cursor as usize];
            if alias.seen != locals[alias.local.0 as usize].total {
                return false;
            }
            cursor = alias.next_of_root;
        }
        true
    }

    /// Applies one local touch to the open windows: a candidate used after the last use a
    /// built-in that reads first allowed, moved whole, written again, or kept through a borrow
    /// (`keeps` says whether this statement keeps the borrow) leaves the table; each mention is
    /// counted.
    #[inline]
    fn use_one(&mut self, local: LocalId, touch: Touch, keeps: impl FnOnce(LocalId) -> bool) {
        let entry = self.slot[local.0 as usize];
        if entry == 0 {
            return;
        }
        if entry & ALIAS_TAG != 0 {
            let alias = &mut self.aliases[(entry & !ALIAS_TAG) as usize];
            alias.seen += 1;
            let root = alias.root;
            let root_entry = self.slot[root.0 as usize];
            if root_entry == 0 || (root_entry & ALIAS_TAG != 0) {
                return;
            }
            let candidate = &self.pool[(root_entry - 1) as usize];
            if candidate.finished || keeps(local) {
                self.slot[root.0 as usize] = 0;
                self.open_count -= 1;
            }
        } else {
            let candidate = &mut self.pool[(entry - 1) as usize];
            candidate.seen += 1;
            if candidate.finished || touch != Touch::Use {
                self.slot[local.0 as usize] = 0;
                self.open_count -= 1;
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

#[inline]
fn visit_operand(operand: &Operand, visit: &mut impl FnMut(LocalId, Touch)) {
    match operand {
        Operand::Copy(place, _) => visit(place.local, Touch::Use),
        // A move through a reference moves nothing of the local's own.
        Operand::Move(place, _) if place.projections.contains(&Projection::Deref) => {
            visit(place.local, Touch::Use);
        }
        Operand::Move(place, _) => visit(place.local, Touch::Move),
        Operand::Constant(_) => {}
    }
}

#[inline]
fn visit_operand_move(operand: &Operand, visit: &mut impl FnMut(LocalId)) {
    if let Operand::Move(place, _) = operand {
        if !place.projections.contains(&Projection::Deref) {
            visit(place.local);
        }
    }
}

#[inline]
fn visit_rvalue(rvalue: &Rvalue, mut visit: impl FnMut(LocalId, Touch)) {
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
        | Rvalue::Keep(operand) => visit_operand(operand, &mut visit),
        Rvalue::Binary(_, left, right) | Rvalue::Bits(_, left, right) => {
            visit_operand(left, &mut visit);
            visit_operand(right, &mut visit);
        }
        Rvalue::Aggregate(_, parts) => {
            for part in parts {
                visit_operand(part, &mut visit);
            }
        }
        Rvalue::Template(parts) => {
            for part in parts {
                if let TemplatePart::Value(operand) = part {
                    visit_operand(operand, &mut visit);
                }
            }
        }
        Rvalue::Closure { captures, .. } => {
            for capture in captures {
                match capture {
                    Capture::Owned(operand) => visit_operand(operand, &mut visit),
                    Capture::Borrowed(place) => {
                        visit(place.local, Touch::Use);
                    }
                }
            }
        }
        Rvalue::Borrow { place, .. }
        | Rvalue::Discriminant(place)
        | Rvalue::Share(place)
        | Rvalue::WeakMake(place)
        | Rvalue::WeakRead(place)
        | Rvalue::ErrorMatches(place, _)
        | Rvalue::ErrorIsFatal(place) => {
            visit(place.local, Touch::Use);
        }
        Rvalue::TakeNullable(place) => {
            visit(place.local, Touch::Use);
            visit(place.local, Touch::Write);
        }
        Rvalue::TryResult | Rvalue::CaughtError => {}
    }
}

/// Calls `visit` with every local moved out of (whole or in part, not behind a `Deref`) by
/// `rvalue`.
#[inline]
fn visit_rvalue_moves(rvalue: &Rvalue, mut visit: impl FnMut(LocalId)) {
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
        | Rvalue::Keep(operand) => visit_operand_move(operand, &mut visit),
        Rvalue::Binary(_, left, right) | Rvalue::Bits(_, left, right) => {
            visit_operand_move(left, &mut visit);
            visit_operand_move(right, &mut visit);
        }
        Rvalue::Aggregate(_, parts) => {
            for part in parts {
                visit_operand_move(part, &mut visit);
            }
        }
        Rvalue::Template(parts) => {
            for part in parts {
                if let TemplatePart::Value(operand) = part {
                    visit_operand_move(operand, &mut visit);
                }
            }
        }
        Rvalue::Closure { captures, .. } => {
            for capture in captures {
                if let Capture::Owned(operand) = capture {
                    visit_operand_move(operand, &mut visit);
                }
            }
        }
        Rvalue::TakeNullable(place) => visit(place.local),
        Rvalue::Borrow { .. }
        | Rvalue::Discriminant(_)
        | Rvalue::Share(_)
        | Rvalue::WeakMake(_)
        | Rvalue::WeakRead(_)
        | Rvalue::TryResult
        | Rvalue::CaughtError
        | Rvalue::ErrorMatches(..)
        | Rvalue::ErrorIsFatal(_) => {}
    }
}

/// The written place of an assignment or a call: a whole write of a local, or a use of the
/// local the place is reached through.
#[inline]
fn visit_destination(place: &Place, visit: &mut impl FnMut(LocalId, Touch)) {
    if place.projections.is_empty() {
        visit(place.local, Touch::Write);
    } else {
        visit(place.local, Touch::Use);
    }
}

/// Visits every local touch of `statement` in order (reads/moves, then writes) without
/// allocating a scratch vector.
#[inline]
fn visit_statement_touches(statement: &Statement, mut visit: impl FnMut(LocalId, Touch)) {
    match &statement.kind {
        StatementKind::Assign(place, rvalue) => {
            visit_rvalue(rvalue, &mut visit);
            match &**rvalue {
                Rvalue::Use(Operand::Constant(Constant::Null(_)))
                    if place.projections.is_empty() =>
                {
                    visit(place.local, Touch::WriteNull);
                }
                _ => visit_destination(place, &mut visit),
            }
        }
        StatementKind::Read(place)
        | StatementKind::KeepShare(place)
        | StatementKind::CheckInitialized { place, .. }
        | StatementKind::BeginAccess { place, .. } => visit(place.local, Touch::Use),
        StatementKind::Destructure { source, parts, .. } => {
            visit(*source, Touch::Move);
            for (_, part) in parts {
                visit(*part, Touch::Write);
            }
        }
        StatementKind::WriteOut { value, .. } => visit_operand(value, &mut visit),
        StatementKind::StorageLive(_)
        | StatementKind::StorageDead(_)
        | StatementKind::GroupStart(_)
        | StatementKind::GroupEnd(_)
        | StatementKind::AccessDepth { .. }
        | StatementKind::EndAccesses { .. } => {}
    }
}

/// Visits every local touch of `terminator` before it transfers control (a drop's release is
/// apart).
#[inline]
fn visit_terminator_touches(terminator: &TerminatorKind, mut visit: impl FnMut(LocalId, Touch)) {
    match terminator {
        TerminatorKind::SwitchInt { value, .. } => visit_operand(value, &mut visit),
        TerminatorKind::Call {
            callee,
            arguments,
            destination,
            ..
        } => {
            if let Callee::Value(place, _) = callee {
                visit(place.local, Touch::Use);
            }
            for argument in arguments {
                visit_operand(argument, &mut visit);
            }
            visit_destination(destination, &mut visit);
        }
        TerminatorKind::Remembered {
            composer,
            destination,
            ..
        } => {
            visit_operand(composer, &mut visit);
            visit_destination(destination, &mut visit);
        }
        TerminatorKind::ProtectedCall { captures, .. } => {
            for capture in captures {
                visit(capture.local, Touch::Use);
            }
        }
        TerminatorKind::Drop { place, .. } if !place.projections.is_empty() => {
            visit(place.local, Touch::Use);
        }
        TerminatorKind::Drop { .. }
        | TerminatorKind::Goto(_)
        | TerminatorKind::Return
        | TerminatorKind::Unreachable => {}
    }
}

/// Visits the touches of `terminator`, its whole drop's place included.
#[inline]
fn visit_all_terminator_touches(
    terminator: &TerminatorKind,
    mut visit: impl FnMut(LocalId, Touch),
) {
    visit_terminator_touches(terminator, &mut visit);
    if let TerminatorKind::Drop { place, .. } = terminator {
        if place.projections.is_empty() {
            visit(place.local, Touch::Move);
        }
    }
}

/// How `statement` touches locals, in order: what it reads and moves, then what it writes.
fn statement_touches(statement: &Statement) -> Vec<(LocalId, Touch)> {
    let mut touches = Vec::new();
    visit_statement_touches(statement, |local, touch| touches.push((local, touch)));
    touches
}

/// How `terminator` touches locals before it transfers control (a drop's release is apart).
fn terminator_touches(terminator: &TerminatorKind) -> Vec<(LocalId, Touch)> {
    let mut touches = Vec::new();
    visit_terminator_touches(terminator, |local, touch| touches.push((local, touch)));
    touches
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
                        Capture::Borrowed(place) => {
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
            TerminatorKind::ProtectedCall {
                body: callee_id,
                captures,
                ..
            } => {
                let touches = terminator_touches(&terminator.kind);
                self.apply(state, &touches, &at, &mut report);
                let callee_modes = self
                    .file
                    .bodies
                    .get(*callee_id)
                    .map(|b| b.capture_modes.as_slice())
                    .unwrap_or(&[]);
                for (i, capture) in captures.iter().enumerate() {
                    if callee_modes.get(i) == Some(&CaptureMode::Mutable)
                        && !capture.projections.contains(&Projection::Deref)
                    {
                        let idx = capture.local.0 as usize;
                        if self.tracked[idx] && state.holdings[idx] & !MAY_BE_EMPTY != 0 {
                            state.holdings[idx] |= filled(state.holdings[idx]);
                        }
                        kill_aliases(&mut state.aliases, capture.local);
                    }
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
        // `Remembered` writes `destination` only along `found`; along `missing` nothing was
        // stored there yet (so `compute` may write it without overwriting a live reference).
        if let TerminatorKind::Remembered {
            destination,
            found,
            missing,
            ..
        } = &self.body.blocks[block].terminator.kind
        {
            if successor == *missing && successor != *found {
                if let Some(dest) = destination.as_local() {
                    let index = dest.0 as usize;
                    if self.tracked[index] {
                        state.holdings[index] = emptied(state.holdings[index]);
                    }
                }
            }
        }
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
    violations.extend(check_function_values(file, body));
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
        StatementKind::WriteOut { value, .. } => {
            matches!(value, Operand::Move(place, _) if rooted(place))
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
        TerminatorKind::ProtectedCall {
            captures,
            result_slot,
            return_slot,
            ..
        } => {
            captures.iter().any(rooted)
                || *result_slot == Some(local)
                || *return_slot == Some(local)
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
            None => {
                // A single-write lent closure local (including a memoized closure from
                // `KeepValue`) is a stable root of its own (handled below), not a chain hop
                // through a fused temporary.
                let is_closure = body.blocks.iter().any(|(_, data)| {
                    data.statements.iter().any(|statement| {
                        matches!(
                            &statement.kind,
                            StatementKind::Assign(place, rvalue)
                                if place.as_local() == Some(from)
                                    && matches!(&**rvalue, Rvalue::Closure { .. })
                        )
                    }) || matches!(
                        &data.terminator.kind,
                        TerminatorKind::Call {
                            callee: Callee::Composer(ComposerOperation::KeepValue(_)),
                            destination,
                            ..
                        } if destination.as_local() == Some(from)
                            && matches!(body.locals[from].ty, Type::Fn { .. })
                    )
                });
                if is_closure {
                    break;
                }
                return false;
            }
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
    let exposed =
        body.blocks.iter().any(|(_, data)| {
            matches!(
                &data.terminator.kind,
                TerminatorKind::ProtectedCall {
                    captures,
                    result_slot,
                    return_slot,
                    ..
                } if captures.iter().any(|place| place.local == root)
                    || *result_slot == Some(root)
                    || *return_slot == Some(root)
            ) || data.statements.iter().any(|statement| {
                match &statement.kind {
                StatementKind::Assign(_, rvalue) => match &**rvalue {
                    Rvalue::Borrow {
                        mutable: true,
                        place,
                        ..
                    } => place.local == root,
                    Rvalue::Closure { captures, .. } => captures.iter().any(|capture| {
                        matches!(capture, Capture::Borrowed(place) if place.local == root)
                    }),
                    _ => false,
                },
                _ => false,
            }
            })
        });
    if exposed {
        return false;
    }
    // A lent root must itself live for the whole body, as a copy of a place that does or a
    // single-write lent closure local: a fused temporary's window ends at the first code point.
    if body.is_lent(root) {
        let mut closure_write = body.blocks.iter().any(|(_, data)| {
            matches!(
                &data.terminator.kind,
                TerminatorKind::Call {
                    callee: Callee::Composer(ComposerOperation::KeepValue(_)),
                    destination,
                    ..
                } if destination.as_local() == Some(root)
                    && matches!(body.locals[root].ty, Type::Fn { .. })
            )
        });
        let writes: Vec<&Place> = body
            .blocks
            .iter()
            .flat_map(|(_, data)| data.statements.iter())
            .filter_map(|statement| match &statement.kind {
                StatementKind::Assign(place, rvalue) if place.as_local() == Some(root) => {
                    match &**rvalue {
                        Rvalue::Use(Operand::Copy(copied, _))
                        | Rvalue::Subtype(Operand::Copy(copied, _)) => Some(copied),
                        Rvalue::Closure { .. } => {
                            closure_write = true;
                            None
                        }
                        _ => None,
                    }
                }
                _ => None,
            })
            .collect();
        let written_elsewhere = mentions(body, root)
            .iter()
            .filter(|(_, _, touch)| matches!(touch, Touch::Write | Touch::WriteNull))
            .count()
            != 1;
        if closure_write {
            if written_elsewhere {
                return false;
            }
        } else {
            let [copied] = writes.as_slice() else {
                return false;
            };
            if written_elsewhere
                || !simply_stable_path(file, body, copied)
                || !simply_lives_for_the_body(body, copied.local)
            {
                return false;
            }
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
        call @ TerminatorKind::Call {
            callee, arguments, ..
        } => {
            let as_callee = matches!(
                callee,
                Callee::Value(place, _) if place.as_local() == Some(local)
            ) && arguments
                .iter()
                .all(|argument| argument.place().is_none_or(|place| place.local != local));
            as_callee
                || (arguments.iter().enumerate().any(|(position, argument)| {
                    matches!(argument, Operand::Copy(place, _) if place.as_local() == Some(local))
                        && lends_argument(call, position)
                }) && arguments
                    .iter()
                    .filter(|argument| argument.place().is_some_and(|place| place.local == local))
                    .count()
                    == 1)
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
            if let Some(Statement {
                kind: StatementKind::Assign(_, rvalue),
                ..
            }) = body.blocks[*block].statements.get(*index)
            {
                let mutably_aliased = match &**rvalue {
                    Rvalue::Borrow {
                        mutable: true,
                        place,
                        ..
                    } => place.local == local && place.projections.is_empty(),
                    Rvalue::Closure {
                        body: closure,
                        captures,
                    } => captures.iter().enumerate().any(|(cap_idx, capture)| {
                        matches!(capture, Capture::Borrowed(place)
                            if place.local == local && place.projections.is_empty())
                            && file.bodies[*closure]
                                .capture_modes
                                .get(cap_idx)
                                .is_none_or(|mode| *mode == crate::CaptureMode::Mutable)
                    }),
                    _ => false,
                };
                if mutably_aliased {
                    violations.push(format!(
                        "bb{}[{}] mutably borrows or captures the lent {}, which could overwrite it without a drop",
                        block.0, index, name
                    ));
                }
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
        // An uncounted copy (a fused share), a known immediate, a lent closure value (static,
        // borrowing, or unowning framed), or the element of a built-in that gives it without a
        // count.
        let lent_closure_write = match body.blocks[*write_block].statements.get(*write_index) {
            Some(Statement {
                kind: StatementKind::Assign(_, rvalue),
                ..
            }) => matches!(
                &**rvalue,
                Rvalue::Closure { body: closure, .. }
                    if matches!(
                        closure_place(file, *closure),
                        ClosurePlace::Static
                            | ClosurePlace::Borrowing
                            | ClosurePlace::Described { counts: false }
                    )
            ),
            None => matches!(
                &body.blocks[*write_block].terminator.kind,
                TerminatorKind::Call {
                    callee: Callee::Composer(ComposerOperation::KeepValue(_)),
                    destination,
                    ..
                } if destination.as_local() == Some(local)
                    && matches!(body.locals[local].ty, Type::Fn { .. })
            ),
            _ => false,
        };
        let written = lent_closure_write
            || match body.blocks[*write_block].statements.get(*write_index) {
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
                "bb{}[{}] writes the lent {} other than by an uncounted copy, an immediate, a lent closure or a lent element",
                write_block.0, write_index, name
            ));
            continue;
        }
        if lent_closure_write {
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

/// Whether `place` reads directly from a local holding a borrowing closure or inline parameter:
/// without `Deref`, or through `Deref` (and optional `Payload`) of an inline parameter in a
/// default-argument generator (where earlier parameters arrive as `&Fn`).
pub fn is_direct_borrowing_place(body: &Body, place: &Place) -> bool {
    if !place.projections.contains(&Projection::Deref) {
        return true;
    }
    body.locals[place.local].is_inline_parameter
        && matches!(
            place.projections.as_slice(),
            [Projection::Deref] | [Projection::Deref, Projection::Payload]
        )
}

/// Computes the transitive set of locals in `body` that may hold a borrowing closure:
/// every local written a `ClosurePlace::Borrowing` closure, every inline parameter argument
/// (`decl.is_inline_parameter`), and every non-return local that receives one through a
/// frame-local share or simple transfer (`Use`, `Subtype`, `WrapNullable`). Empty when the body
/// has no seeds.
///
/// Linear in the body's locals and statements: one scan collects seeds and edges, then a
/// worklist propagates through edges in O(|locals| + |edges|).
pub fn borrowing_function_locals(
    file: &MirFile,
    body: &Body,
    closure_locals: &[FrameClosureKind],
) -> Vec<bool> {
    // Fast path: check whether the body has any function-typed or inline-parameter local at all.
    let has_fn = !closure_locals.is_empty()
        || body
            .locals
            .iter()
            .any(|(_, decl)| decl.ty.is_function_value() || decl.is_inline_parameter);
    if !has_fn {
        return Vec::new();
    }
    let mut borrowing: Vec<bool> = Vec::new();
    let mut seed_queue: Vec<LocalId> = Vec::new();
    for (local, decl) in body.locals.iter() {
        if (decl.kind == LocalKind::Argument
            || (body.owner.is_try() && decl.kind == LocalKind::Capture))
            && decl.is_inline_parameter
        {
            if borrowing.is_empty() {
                borrowing.resize(body.locals.len(), false);
            }
            borrowing[local.0 as usize] = true;
            seed_queue.push(local);
        }
    }
    for (_, data) in body.blocks.iter() {
        for statement in &data.statements {
            if let StatementKind::Assign(place, rvalue) = &statement.kind {
                if place.projections.is_empty() {
                    if let Rvalue::Closure { body: closure, .. } = &**rvalue {
                        if closure_place(file, *closure) == ClosurePlace::Borrowing {
                            if borrowing.is_empty() {
                                borrowing.resize(body.locals.len(), false);
                            }
                            if !borrowing[place.local.0 as usize] {
                                borrowing[place.local.0 as usize] = true;
                                seed_queue.push(place.local);
                            }
                        }
                    }
                }
            }
        }
    }
    if borrowing.is_empty() {
        return borrowing;
    }
    // Propagate along frame-local copies/shares so `val g = f; val h = g` is recognized
    // uniformly in both `all` and `naive` counting modes (and checked by `check_function_values`).
    let mut edges: Vec<Vec<LocalId>> = vec![Vec::new(); body.locals.len()];
    for (_, data) in body.blocks.iter() {
        for statement in &data.statements {
            let StatementKind::Assign(place, rvalue) = &statement.kind else {
                continue;
            };
            if !place.projections.is_empty() || place.local == LocalId::RETURN {
                continue;
            }
            if !body.locals[place.local].ty.is_function_value() {
                continue;
            }
            let source = match &**rvalue {
                Rvalue::Share(of) if is_direct_borrowing_place(body, of) => Some(of.local),
                Rvalue::Use(operand) | Rvalue::Subtype(operand) | Rvalue::WrapNullable(operand) => {
                    operand
                        .place()
                        .filter(|of| is_direct_borrowing_place(body, of))
                        .map(|of| of.local)
                }
                _ => None,
            };
            if let Some(src) = source {
                if src != place.local {
                    edges[src.0 as usize].push(place.local);
                }
            }
        }
    }
    while let Some(local) = seed_queue.pop() {
        for &target in &edges[local.0 as usize] {
            if !borrowing[target.0 as usize] {
                borrowing[target.0 as usize] = true;
                seed_queue.push(target);
            }
        }
    }
    borrowing
}

/// Identifies temporary function-typed locals written once by `Rvalue::Share` and read solely as
/// `Callee::Value(local)` (plus whole `Drop` / storage markers): a synchronous callee hold that
/// never escapes this frame, so codegen retains heap closures inline without promoting frame or
/// borrowing closures.
pub fn callee_hold_function_locals(body: &Body) -> Vec<bool> {
    let has_fn_temp = body.locals.iter().any(|(_, declaration)| {
        declaration.kind == LocalKind::Temporary && declaration.ty.is_function_value()
    });
    if !has_fn_temp {
        return Vec::new();
    }
    const BIT_SHARE_WRITE: u8 = 1 << 0;
    const BIT_CALLEE_USE: u8 = 1 << 1;
    const BIT_INELIGIBLE: u8 = 1 << 2;
    let mut states = vec![0u8; body.locals.len()];
    for (local, declaration) in body.locals.iter() {
        if !(declaration.kind == LocalKind::Temporary && declaration.ty.is_function_value()) {
            states[local.0 as usize] = BIT_INELIGIBLE;
        }
    }
    let mut any_callee = false;
    for (_, data) in body.blocks.iter() {
        for statement in &data.statements {
            match &statement.kind {
                StatementKind::Assign(place, rvalue) => {
                    visit_rvalue(rvalue, |local, _| {
                        states[local.0 as usize] |= BIT_INELIGIBLE
                    });
                    if let Some(local) = place.as_local() {
                        let slot = &mut states[local.0 as usize];
                        if matches!(&**rvalue, Rvalue::Share(_)) && (*slot & BIT_SHARE_WRITE) == 0 {
                            *slot |= BIT_SHARE_WRITE;
                        } else {
                            *slot |= BIT_INELIGIBLE;
                        }
                    } else {
                        states[place.local.0 as usize] |= BIT_INELIGIBLE;
                    }
                }
                StatementKind::Destructure { source, parts, .. } => {
                    states[source.0 as usize] |= BIT_INELIGIBLE;
                    for (_, target) in parts {
                        states[target.0 as usize] |= BIT_INELIGIBLE;
                    }
                }
                StatementKind::Read(place)
                | StatementKind::KeepShare(place)
                | StatementKind::CheckInitialized { place, .. } => {
                    states[place.local.0 as usize] |= BIT_INELIGIBLE;
                }
                StatementKind::BeginAccess { place, holder, .. } => {
                    states[place.local.0 as usize] |= BIT_INELIGIBLE;
                    if let Some(holder) = holder {
                        states[holder.0 as usize] |= BIT_INELIGIBLE;
                    }
                }
                StatementKind::AccessDepth { holder, .. } => {
                    if let Some(holder) = holder {
                        states[holder.0 as usize] |= BIT_INELIGIBLE;
                    }
                }
                StatementKind::WriteOut { value, .. } => {
                    visit_operand(value, &mut |local, _| {
                        states[local.0 as usize] |= BIT_INELIGIBLE;
                    });
                }
                StatementKind::StorageLive(_)
                | StatementKind::StorageDead(_)
                | StatementKind::GroupStart(_)
                | StatementKind::GroupEnd(_)
                | StatementKind::EndAccesses { .. } => {}
            }
        }
        match &data.terminator.kind {
            TerminatorKind::Call {
                callee,
                arguments,
                destination,
                ..
            } => {
                for argument in arguments {
                    visit_operand(argument, &mut |local, _| {
                        states[local.0 as usize] |= BIT_INELIGIBLE;
                    });
                }
                states[destination.local.0 as usize] |= BIT_INELIGIBLE;
                if let Callee::Value(place, _) = callee {
                    if place.projections.is_empty() {
                        let slot = &mut states[place.local.0 as usize];
                        if (*slot & BIT_CALLEE_USE) == 0 {
                            *slot |= BIT_CALLEE_USE;
                            any_callee = true;
                        } else {
                            *slot |= BIT_INELIGIBLE;
                        }
                    } else {
                        states[place.local.0 as usize] |= BIT_INELIGIBLE;
                    }
                }
            }
            TerminatorKind::ProtectedCall {
                captures,
                result_slot,
                return_slot,
                ..
            } => {
                for capture in captures {
                    states[capture.local.0 as usize] |= BIT_INELIGIBLE;
                }
                if let Some(slot) = result_slot {
                    states[slot.0 as usize] |= BIT_INELIGIBLE;
                }
                if let Some(slot) = return_slot {
                    states[slot.0 as usize] |= BIT_INELIGIBLE;
                }
            }
            TerminatorKind::Drop { place, .. } => {
                if !place.projections.is_empty() {
                    states[place.local.0 as usize] |= BIT_INELIGIBLE;
                }
            }
            TerminatorKind::SwitchInt { value, .. } => {
                visit_operand(value, &mut |local, _| {
                    states[local.0 as usize] |= BIT_INELIGIBLE;
                });
            }
            TerminatorKind::Remembered {
                composer,
                destination,
                ..
            } => {
                visit_operand(composer, &mut |local, _| {
                    states[local.0 as usize] |= BIT_INELIGIBLE;
                });
                states[destination.local.0 as usize] |= BIT_INELIGIBLE;
            }
            TerminatorKind::Goto(_) | TerminatorKind::Return | TerminatorKind::Unreachable => {}
        }
    }
    if !any_callee {
        return Vec::new();
    }
    const ELIGIBLE: u8 = BIT_SHARE_WRITE | BIT_CALLEE_USE;
    let holds: Vec<bool> = states.into_iter().map(|s| s == ELIGIBLE).collect();
    if holds.iter().any(|&v| v) {
        holds
    } else {
        Vec::new()
    }
}

pub(crate) fn check_function_values(file: &MirFile, body: &Body) -> Vec<String> {
    let has_fn = body.locals.iter().any(|(_, declaration)| {
        declaration.ty.is_function_value() || declaration.is_inline_parameter
    });
    if !has_fn {
        return Vec::new();
    }
    let closure_kinds = classify_closure_locals(file, body);
    let is_framed = |local: LocalId| {
        closure_kinds
            .get(local.0 as usize)
            .is_some_and(|kind| kind.is_described_framed())
    };
    let is_lent_or_framed_fn = |local: LocalId| {
        body.locals[local].ty.is_function_value() && (body.is_lent(local) || is_framed(local))
    };

    // Any local that may hold a borrowing closure (`ClosurePlace::Borrowing` or an inline
    // parameter, directly or via a frame-local copy/share) must never reach an owned/escaping
    // position, a non-inline call parameter, or `KeepValue`.
    let borrowing_locals = borrowing_function_locals(file, body, &closure_kinds);
    let is_borrowing = |local: LocalId| {
        borrowing_locals
            .get(local.0 as usize)
            .copied()
            .unwrap_or(false)
    };
    let direct_local = |place: &Place| -> Option<LocalId> {
        is_direct_borrowing_place(body, place).then_some(place.local)
    };
    let is_unpromoted_fn = |local: LocalId| is_lent_or_framed_fn(local) || is_borrowing(local);

    let mut violations = Vec::new();
    for (block, data) in body.blocks.iter() {
        for (index, statement) in data.statements.iter().enumerate() {
            if let StatementKind::WriteOut { value, .. } = &statement.kind {
                if let Some(local) = value.place().and_then(direct_local) {
                    if is_unpromoted_fn(local) {
                        violations.push(format!(
                            "bb{}[{}]: writes the lent, frame, or borrowing function value _{} to a try out-slot without a promoting share",
                            block.0, index, local.0
                        ));
                    }
                }
                continue;
            }
            let StatementKind::Assign(place, rvalue) = &statement.kind else {
                continue;
            };
            let is_simple_local_transfer = matches!(
                &**rvalue,
                Rvalue::Use(_) | Rvalue::Subtype(_) | Rvalue::WrapNullable(_)
            ) && place.projections.is_empty()
                && place.local != LocalId::RETURN;
            let is_frame_local_share = place.projections.is_empty()
                && place.local != LocalId::RETURN
                && matches!(
                    body.locals[place.local].kind,
                    LocalKind::User | LocalKind::Temporary
                );
            match &**rvalue {
                Rvalue::Share(of) => {
                    if !is_frame_local_share && direct_local(of).is_some_and(is_borrowing) {
                        violations.push(format!(
                            "bb{}[{}]: shares the borrowing closure _{} into a non-local place, which must never be promoted",
                            block.0, index, of.local.0
                        ));
                    }
                }
                Rvalue::Box(operand) => {
                    if let Some(local) = operand.place().and_then(direct_local) {
                        if is_unpromoted_fn(local) {
                            violations.push(format!(
                                "bb{}[{}]: boxes the lent, frame, or borrowing function value _{} without a promoting share",
                                block.0, index, local.0
                            ));
                        }
                    }
                }
                Rvalue::Aggregate(_, parts) => {
                    for part in parts {
                        if let Operand::Copy(of, _) = part {
                            if direct_local(of).is_some_and(is_unpromoted_fn) {
                                violations.push(format!(
                                    "bb{}[{}]: stores the lent, frame, or borrowing function value _{} into an aggregate without a promoting share",
                                    block.0, index, of.local.0
                                ));
                            }
                        }
                    }
                }
                Rvalue::Closure { captures, .. } => {
                    for capture in captures {
                        if let Capture::Owned(Operand::Copy(of, _)) = capture {
                            if direct_local(of).is_some_and(is_unpromoted_fn) {
                                violations.push(format!(
                                    "bb{}[{}]: captures the lent, frame, or borrowing function value _{} by copy without a promoting share",
                                    block.0, index, of.local.0
                                ));
                            }
                        }
                    }
                }
                Rvalue::Keep(Operand::Copy(of, _))
                    if direct_local(of).is_some_and(is_unpromoted_fn) =>
                {
                    violations.push(format!(
                        "bb{}[{}]: keeps the lent, frame, or borrowing function value _{} without a promoting share",
                        block.0, index, of.local.0
                    ));
                }
                _ => {}
            }
            for moved in rvalue_moves(rvalue) {
                let Some(local) = direct_local(moved) else {
                    continue;
                };
                if is_lent_or_framed_fn(local) {
                    violations.push(format!(
                        "bb{}[{}]: moves the lent or frame function value _{} into an owned position without a promoting share",
                        block.0, index, local.0
                    ));
                } else if is_borrowing(local) && !is_simple_local_transfer {
                    violations.push(format!(
                        "bb{}[{}]: moves the borrowing closure _{} into an owned position without a promoting share",
                        block.0, index, local.0
                    ));
                }
            }
            if !place.projections.is_empty() || !body.is_lent(place.local) {
                if let Rvalue::Use(Operand::Copy(of, _))
                | Rvalue::Subtype(Operand::Copy(of, _))
                | Rvalue::WrapNullable(Operand::Copy(of, _)) = &**rvalue
                {
                    if direct_local(of).is_some_and(is_unpromoted_fn) {
                        violations.push(format!(
                            "bb{}[{}]: stores the lent, frame, or borrowing function value _{} without a promoting share",
                            block.0, index, of.local.0
                        ));
                    }
                }
            }
        }
        if let call @ TerminatorKind::Call {
            callee,
            arguments,
            inline_parameters,
            ..
        } = &data.terminator.kind
        {
            let is_keep_value = matches!(callee, Callee::Composer(ComposerOperation::KeepValue(_)));
            for (position, argument) in arguments.iter().enumerate() {
                if is_keep_value && position == 1 {
                    if let Some(local) = argument.place().and_then(direct_local) {
                        if is_borrowing(local) {
                            violations.push(format!(
                                "bb{}: passes the borrowing closure _{} to KeepValue",
                                block.0, local.0
                            ));
                        }
                    }
                    continue;
                }
                if let Some(local) = argument.place().and_then(direct_local) {
                    if is_borrowing(local) && !inline_parameters.is_inline(position) {
                        violations.push(format!(
                            "bb{}: passes the borrowing closure or inline parameter _{} to a non-inline parameter",
                            block.0, local.0
                        ));
                        continue;
                    }
                }
                if lends_argument(call, position) {
                    continue;
                }
                match argument {
                    Operand::Move(moved, _) => {
                        if let Some(local) = direct_local(moved) {
                            if is_lent_or_framed_fn(local) || is_borrowing(local) {
                                violations.push(format!(
                                    "bb{}: passes the lent, frame, or borrowing function value _{} to an owned parameter without a promoting share",
                                    block.0, local.0
                                ));
                            }
                        }
                    }
                    Operand::Copy(copied, _) => {
                        if let Some(local) = direct_local(copied) {
                            if is_unpromoted_fn(local) {
                                violations.push(format!(
                                    "bb{}: passes the lent, frame, or borrowing function value _{} to an owned parameter without a promoting share",
                                    block.0, local.0
                                ));
                            }
                        }
                    }
                    Operand::Constant(_) => {}
                }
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

    #[test]
    fn scratch_tables_reset_cleanly_between_bodies() {
        let mut file = small_file();
        file.phase = MirPhase::Composed;
        let body = &mut file.bodies[BodyId(0)];
        let owner = body
            .locals
            .alloc(local(Type::String, LocalKind::User, None));
        let share_tmp = body
            .locals
            .alloc(local(Type::String, LocalKind::Temporary, None));
        let borrow_tmp = body.locals.alloc(local(
            Type::Reference {
                mutable: false,
                inner: Box::new(Type::String),
            },
            LocalKind::Temporary,
            None,
        ));
        body.blocks = Default::default();
        // bb0: share_tmp = share owner; borrow_tmp = &share_tmp; drop share_tmp -> bb1
        body.blocks.alloc(BasicBlock {
            statements: vec![
                statement(StatementKind::Assign(
                    Place::local(owner),
                    Box::new(Rvalue::Use(Operand::Constant(Constant::String(
                        "a".to_string(),
                    )))),
                )),
                statement(StatementKind::Assign(
                    Place::local(share_tmp),
                    Box::new(Rvalue::Share(Place::local(owner))),
                )),
                statement(StatementKind::Assign(
                    Place::local(borrow_tmp),
                    Box::new(Rvalue::Borrow {
                        mutable: false,
                        origin: crate::mir::BorrowOrigin::Written,
                        place: Place::local(share_tmp),
                    }),
                )),
                statement(StatementKind::Read(Place::local(borrow_tmp))),
            ],
            terminator: terminator(TerminatorKind::Drop {
                place: Place::local(share_tmp),
                target: BlockId(1),
            }),
        });
        body.blocks.alloc(BasicBlock {
            statements: Vec::new(),
            terminator: terminator(TerminatorKind::Drop {
                place: Place::local(owner),
                target: BlockId(2),
            }),
        });
        body.blocks.alloc(BasicBlock {
            statements: Vec::new(),
            terminator: terminator(TerminatorKind::Return),
        });
        let continued = continued_blocks(&file.bodies[BodyId(0)]);
        let mut scratch = CountScratch::default();
        let mode = Mode::all();
        let decisions = Decisions::default();
        analyze_body(
            &file,
            BodyId(0),
            &continued,
            &[],
            &mode,
            &decisions,
            &mut scratch,
        );
        assert_eq!(scratch.fused.len(), 1);
        assert!(scratch.windows.slot.iter().all(|&v| v == 0));
        assert!(scratch.temp_state.iter().all(|&v| v == 0));
        assert!(scratch.roots.iter().all(|&v| v == 0));
        assert!(scratch.pending_slot.iter().all(|&v| v == 0));
        assert!(scratch.shared_by.iter().all(|&v| v == 0));
    }

    #[test]
    fn with_scratch_resets_cleanly_after_caught_panic() {
        let panicked = std::panic::catch_unwind(|| {
            with_scratch(|scratch| {
                scratch.pending_slot.resize(4, 99);
                scratch.shared_by.resize(4, 77);
                panic!("simulated panic mid-pass");
            });
        });
        assert!(panicked.is_err());
        with_scratch(|scratch| {
            assert!(scratch.pending_slot.iter().all(|&v| v == 0));
            assert!(scratch.shared_by.iter().all(|&v| v == 0));
            assert!(scratch.windows.slot.iter().all(|&v| v == 0));
            assert!(scratch.temp_state.iter().all(|&v| v == 0));
            assert!(scratch.roots.iter().all(|&v| v == 0));
        });
    }

    /// Regression for the `shared_by` / `cancel` bug on `Temporary` R3 sources: when `_2 = share
    /// _1` sets `shared_by[_2]`, `_3 = share _2` opens a pending hand-on on `_2`, `drop _1`
    /// releases `_1`, `Dropper(move _3)` consumes `_3`, and `_0 = copy (*_2).id` reads `_2`
    /// before `drop _2`, `cancel(_2)` must run unconditionally so `_3 = share _2` stays a share
    /// rather than moving `_2` before its read.
    #[test]
    fn r3_cancels_temporary_source_after_earlier_share_and_passes_verify_counted() {
        let mut file = small_file();
        file.phase = MirPhase::Composed;
        let boxed_id = prism_typed_tree::NominalId::new("main", "Boxed");
        file.types.insert_definition(
            boxed_id.clone(),
            prism_typed_tree::TypeDef::Struct {
                parameters: Vec::new(),
                fields: vec![("id".to_string(), false, Type::Int)],
            },
        );
        file.types.insert_marker(boxed_id.clone(), None, Vec::new());
        let rc_boxed = Type::Rc(Box::new(Type::plain_struct(boxed_id)));
        let body = &mut file.bodies[BodyId(0)];
        body.argument_count = 0;
        body.locals = prism_typed_tree::Arena::new();
        let ret = body.locals.alloc(local(Type::Int, LocalKind::Return, None));
        let l1 = body
            .locals
            .alloc(local(rc_boxed.clone(), LocalKind::User, Some("l1")));
        let t2 = body
            .locals
            .alloc(local(rc_boxed.clone(), LocalKind::Temporary, None));
        let t3 = body
            .locals
            .alloc(local(rc_boxed.clone(), LocalKind::Temporary, None));
        let dropped_res = body
            .locals
            .alloc(local(Type::Unit, LocalKind::Temporary, None));
        assert_eq!(ret, LocalId(0));
        assert_eq!(l1, LocalId(1));
        assert_eq!(t2, LocalId(2));
        assert_eq!(t3, LocalId(3));

        body.blocks = prism_typed_tree::Arena::new();
        // bb0: storage_live _1; _1 = call main::makeBoxed() -> bb1
        body.blocks.alloc(BasicBlock {
            statements: vec![statement(StatementKind::StorageLive(l1))],
            terminator: terminator(TerminatorKind::Call {
                callee: Callee::Function(DeclarationPath::new("main", "makeBoxed")),
                arguments: Vec::new(),
                parameters: Vec::new(),
                inline_parameters: crate::InlineParameters::NONE,
                type_arguments: Vec::new(),
                destination: Place::local(l1),
                target: Some(BlockId(1)),
                is_compose: false,
                owned_parameters: OwnedParameters::None,
            }),
        });
        // bb1: _2 = share _1; _3 = share _2; drop _1 -> bb2
        body.blocks.alloc(BasicBlock {
            statements: vec![
                statement(StatementKind::StorageLive(t2)),
                statement(StatementKind::Assign(
                    Place::local(t2),
                    Box::new(Rvalue::Share(Place::local(l1))),
                )),
                statement(StatementKind::StorageLive(t3)),
                statement(StatementKind::Assign(
                    Place::local(t3),
                    Box::new(Rvalue::Share(Place::local(t2))),
                )),
            ],
            terminator: terminator(TerminatorKind::Drop {
                place: Place::local(l1),
                target: BlockId(2),
            }),
        });
        // bb2: storage_dead _1; _4 = call main::Dropper(move _3) -> bb3
        body.blocks.alloc(BasicBlock {
            statements: vec![
                statement(StatementKind::StorageDead(l1)),
                statement(StatementKind::StorageLive(dropped_res)),
            ],
            terminator: terminator(TerminatorKind::Call {
                callee: Callee::Function(DeclarationPath::new("main", "Dropper")),
                arguments: vec![Operand::Move(Place::local(t3), Span::default())],
                parameters: vec![rc_boxed],
                inline_parameters: crate::InlineParameters::NONE,
                type_arguments: Vec::new(),
                destination: Place::local(dropped_res),
                target: Some(BlockId(3)),
                is_compose: false,
                owned_parameters: OwnedParameters::All,
            }),
        });
        // bb3: storage_dead _4; storage_dead _3; _0 = copy (*_2).id; drop _2 -> bb4
        body.blocks.alloc(BasicBlock {
            statements: vec![
                statement(StatementKind::StorageDead(dropped_res)),
                statement(StatementKind::StorageDead(t3)),
                statement(StatementKind::Assign(
                    Place::local(ret),
                    Box::new(Rvalue::Use(Operand::Copy(
                        Place::local(t2)
                            .project(Projection::Deref)
                            .project(Projection::Field(0)),
                        Span::default(),
                    ))),
                )),
            ],
            terminator: terminator(TerminatorKind::Drop {
                place: Place::local(t2),
                target: BlockId(4),
            }),
        });
        // bb4: storage_dead _2; return
        body.blocks.alloc(BasicBlock {
            statements: vec![statement(StatementKind::StorageDead(t2))],
            terminator: terminator(TerminatorKind::Return),
        });

        let mode = Mode::all();
        let continued = continued_blocks(&file.bodies[BodyId(0)]);
        let in_place = body_counts_in(&file, BodyId(0), &continued, &mode, &Decisions::default());
        assert!(
            !in_place.is_handed_share(t3),
            "R3 must not move _2 into _3 while _2 is still read after Dropper(move _3)"
        );
        assert!(
            !in_place.skips_drop(BlockId(3)),
            "R3 must keep drop _2 after _0 = copy (*_2).id"
        );

        let counted = count_file(&file, &mode, &Decisions::default());
        let none = |_: &DeclarationPath| false;
        let violations = verify_counted(&counted, BodyId(0), None, &none);
        assert!(
            violations.is_empty(),
            "counted MIR must verify cleanly:\n{}\n{}",
            violations.join("\n"),
            counted.dump()
        );
        // Confirm `_3 = share _2` stayed a share and `drop _2` stayed in bb3.
        assert!(
            matches!(
                &counted.bodies[BodyId(0)].blocks[BlockId(1)].statements[3].kind,
                StatementKind::Assign(place, rvalue)
                    if place.as_local() == Some(t3)
                        && matches!(&**rvalue, Rvalue::Share(of) if of.as_local() == Some(t2))
            ),
            "_3 = share _2 must stay a share:\n{}",
            counted.dump()
        );
        assert!(
            matches!(
                &counted.bodies[BodyId(0)].blocks[BlockId(3)].terminator.kind,
                TerminatorKind::Drop { place, .. } if place.as_local() == Some(t2)
            ),
            "drop _2 must stay in bb3:\n{}",
            counted.dump()
        );
    }

    /// Helper: builds a `MirPhase::Counted` file with `BodyId(0)` as the caller and `BodyId(1)`
    /// as a closure body (`borrowing` chooses `CaptureMode::Shared` vs `CaptureMode::Owned` of
    /// `Int`), returning the file, function type, and closure body id.
    fn counted_closure_file(borrowing: bool) -> (MirFile, Type, BodyId) {
        let mut file = small_file();
        file.phase = MirPhase::Counted;
        let fn_ty = Type::function(false, Vec::new(), Type::Int);
        let mut closure_locals = prism_typed_tree::Arena::new();
        let ret = closure_locals.alloc(local(Type::Int, LocalKind::Return, None));
        closure_locals.alloc(local(Type::Int, LocalKind::Capture, Some("a")));
        let mut closure_blocks = prism_typed_tree::Arena::new();
        closure_blocks.alloc(BasicBlock {
            statements: vec![statement(StatementKind::Assign(
                Place::local(ret),
                Box::new(Rvalue::Use(Operand::Constant(Constant::Int(1)))),
            ))],
            terminator: terminator(TerminatorKind::Return),
        });
        let closure_id = file.bodies.alloc(Body {
            owner: BodyOwner::Closure {
                parent: BodyId(0),
                index: 0,
            },
            is_compose: false,
            is_part: false,
            is_function_adapter: false,
            explicit_groups: false,
            type_parameters: Vec::new(),
            type_arguments: Vec::new(),
            locals: closure_locals,
            argument_count: 0,
            capture_count: 1,
            capture_modes: vec![if borrowing {
                crate::CaptureMode::Shared
            } else {
                crate::CaptureMode::Owned
            }],
            ownership_reason: None,
            capture_widenings: Vec::new(),
            blocks: closure_blocks,
            groups: prism_typed_tree::Arena::new(),
            origin: None,
            body_key: None,
            requests_instances: false,
            lent_locals: Vec::new(),
            owned_arguments: OwnedParameters::None,
            caller_location: false,
            written_signature: None,
            try_result_type: None,
            try_return_type: None,
            try_exits: None,
            span: Span::default(),
        });
        (file, fn_ty, closure_id)
    }

    #[test]
    fn verify_counted_and_validate_reject_unshared_frame_closure_and_borrowing_share() {
        let none = |_: &DeclarationPath| false;

        // 1. Returning a frame closure without a promoting share (`_0 = move _2`).
        {
            let (mut file, fn_ty, closure_id) = counted_closure_file(false);
            let body = &mut file.bodies[BodyId(0)];
            body.argument_count = 1;
            body.locals = prism_typed_tree::Arena::new();
            let ret = body
                .locals
                .alloc(local(fn_ty.clone(), LocalKind::Return, None));
            let arg = body
                .locals
                .alloc(local(Type::Int, LocalKind::Argument, Some("a")));
            let closure = body
                .locals
                .alloc(local(fn_ty, LocalKind::Temporary, Some("f")));
            body.lent_locals = vec![false, false, true];
            body.blocks = prism_typed_tree::Arena::new();
            body.blocks.alloc(BasicBlock {
                statements: vec![
                    statement(StatementKind::StorageLive(closure)),
                    statement(StatementKind::Assign(
                        Place::local(closure),
                        Box::new(Rvalue::Closure {
                            body: closure_id,
                            captures: vec![Capture::Owned(Operand::Copy(
                                Place::local(arg),
                                Span::default(),
                            ))],
                        }),
                    )),
                    statement(StatementKind::Assign(
                        Place::local(ret),
                        Box::new(Rvalue::Use(Operand::Move(
                            Place::local(closure),
                            Span::default(),
                        ))),
                    )),
                    statement(StatementKind::StorageDead(closure)),
                ],
                terminator: terminator(TerminatorKind::Return),
            });
            let violations = verify_counted(&file, BodyId(0), None, &none);
            assert!(
                violations
                    .iter()
                    .any(|v| v.contains("moves the lent or frame function value _2")),
                "expected frame closure move rejection, got: {:?}",
                violations
            );
            assert!(
                !file.validate().is_empty(),
                "MirFile::validate must reject unshared frame closure return"
            );
        }

        // 2. Storing a frame closure into a field projection without a promoting share.
        {
            let (mut file, fn_ty, closure_id) = counted_closure_file(false);
            let holder_id = prism_typed_tree::NominalId::new("main", "Holder");
            file.types.insert_definition(
                holder_id.clone(),
                prism_typed_tree::TypeDef::Struct {
                    parameters: Vec::new(),
                    fields: vec![("f".to_string(), true, fn_ty.clone())],
                },
            );
            file.types
                .insert_marker(holder_id.clone(), None, Vec::new());
            let holder_ref = Type::Reference {
                mutable: true,
                inner: Box::new(Type::plain_struct(holder_id)),
            };
            let body = &mut file.bodies[BodyId(0)];
            body.argument_count = 2;
            body.locals = prism_typed_tree::Arena::new();
            body.locals
                .alloc(local(Type::Unit, LocalKind::Return, None));
            let holder = body
                .locals
                .alloc(local(holder_ref, LocalKind::Argument, Some("h")));
            let arg = body
                .locals
                .alloc(local(Type::Int, LocalKind::Argument, Some("a")));
            let closure = body
                .locals
                .alloc(local(fn_ty, LocalKind::Temporary, Some("f")));
            body.lent_locals = vec![false, false, false, true];
            body.blocks = prism_typed_tree::Arena::new();
            body.blocks.alloc(BasicBlock {
                statements: vec![
                    statement(StatementKind::StorageLive(closure)),
                    statement(StatementKind::Assign(
                        Place::local(closure),
                        Box::new(Rvalue::Closure {
                            body: closure_id,
                            captures: vec![Capture::Owned(Operand::Copy(
                                Place::local(arg),
                                Span::default(),
                            ))],
                        }),
                    )),
                    statement(StatementKind::Assign(
                        Place::local(holder)
                            .project(Projection::Deref)
                            .project(Projection::Field(0)),
                        Box::new(Rvalue::Use(Operand::Copy(
                            Place::local(closure),
                            Span::default(),
                        ))),
                    )),
                    statement(StatementKind::StorageDead(closure)),
                ],
                terminator: terminator(TerminatorKind::Return),
            });
            let violations = verify_counted(&file, BodyId(0), None, &none);
            assert!(
                violations
                    .iter()
                    .any(|v| v.contains("stores the lent, frame, or borrowing function value _3")),
                "expected field store rejection, got: {:?}",
                violations
            );
            assert!(!file.validate().is_empty());
        }

        // 3. Passing a frame closure to an owned parameter without a promoting share.
        {
            let (mut file, fn_ty, closure_id) = counted_closure_file(false);
            let body = &mut file.bodies[BodyId(0)];
            body.argument_count = 1;
            body.locals = prism_typed_tree::Arena::new();
            let ret = body
                .locals
                .alloc(local(Type::Unit, LocalKind::Return, None));
            let arg = body
                .locals
                .alloc(local(Type::Int, LocalKind::Argument, Some("a")));
            let closure = body
                .locals
                .alloc(local(fn_ty.clone(), LocalKind::Temporary, Some("f")));
            body.lent_locals = vec![false, false, true];
            body.blocks = prism_typed_tree::Arena::new();
            body.blocks.alloc(BasicBlock {
                statements: vec![
                    statement(StatementKind::StorageLive(closure)),
                    statement(StatementKind::Assign(
                        Place::local(closure),
                        Box::new(Rvalue::Closure {
                            body: closure_id,
                            captures: vec![Capture::Owned(Operand::Copy(
                                Place::local(arg),
                                Span::default(),
                            ))],
                        }),
                    )),
                ],
                terminator: terminator(TerminatorKind::Call {
                    callee: Callee::Function(DeclarationPath::new("main", "Holder")),
                    arguments: vec![Operand::Move(Place::local(closure), Span::default())],
                    parameters: vec![fn_ty],
                    inline_parameters: crate::InlineParameters::NONE,
                    type_arguments: Vec::new(),
                    destination: Place::local(ret),
                    target: Some(BlockId(1)),
                    is_compose: false,
                    owned_parameters: OwnedParameters::All,
                }),
            });
            body.blocks.alloc(BasicBlock {
                statements: vec![statement(StatementKind::StorageDead(closure))],
                terminator: terminator(TerminatorKind::Return),
            });
            let violations = verify_counted(&file, BodyId(0), None, &none);
            assert!(
                violations.iter().any(|v| v.contains(
                    "passes the lent, frame, or borrowing function value _2 to an owned parameter"
                )),
                "expected owned parameter rejection, got: {:?}",
                violations
            );
            assert!(!file.validate().is_empty());
        }

        // 4. Boxing a frame closure without a promoting share (`_0 = box move _2`).
        {
            let (mut file, fn_ty, closure_id) = counted_closure_file(false);
            let body = &mut file.bodies[BodyId(0)];
            body.argument_count = 1;
            body.locals = prism_typed_tree::Arena::new();
            let ret = body.locals.alloc(local(Type::Any, LocalKind::Return, None));
            let arg = body
                .locals
                .alloc(local(Type::Int, LocalKind::Argument, Some("a")));
            let closure = body
                .locals
                .alloc(local(fn_ty, LocalKind::Temporary, Some("f")));
            body.lent_locals = vec![false, false, true];
            body.blocks = prism_typed_tree::Arena::new();
            body.blocks.alloc(BasicBlock {
                statements: vec![
                    statement(StatementKind::StorageLive(closure)),
                    statement(StatementKind::Assign(
                        Place::local(closure),
                        Box::new(Rvalue::Closure {
                            body: closure_id,
                            captures: vec![Capture::Owned(Operand::Copy(
                                Place::local(arg),
                                Span::default(),
                            ))],
                        }),
                    )),
                    statement(StatementKind::Assign(
                        Place::local(ret),
                        Box::new(Rvalue::Box(Operand::Move(
                            Place::local(closure),
                            Span::default(),
                        ))),
                    )),
                    statement(StatementKind::StorageDead(closure)),
                ],
                terminator: terminator(TerminatorKind::Return),
            });
            let violations = verify_counted(&file, BodyId(0), None, &none);
            assert!(
                violations
                    .iter()
                    .any(|v| v.contains("boxes the lent, frame, or borrowing function value _2")),
                "expected box rejection, got: {:?}",
                violations
            );
            assert!(!file.validate().is_empty());
        }

        // 5. Sharing a borrowing closure (`Rvalue::Share`) must be rejected.
        {
            let (mut file, fn_ty, closure_id) = counted_closure_file(true);
            let body = &mut file.bodies[BodyId(0)];
            body.argument_count = 1;
            body.locals = prism_typed_tree::Arena::new();
            let ret = body
                .locals
                .alloc(local(fn_ty.clone(), LocalKind::Return, None));
            let arg = body
                .locals
                .alloc(local(Type::Int, LocalKind::Argument, Some("a")));
            let closure = body
                .locals
                .alloc(local(fn_ty, LocalKind::Temporary, Some("f")));
            body.lent_locals = vec![false, false, true];
            body.blocks = prism_typed_tree::Arena::new();
            body.blocks.alloc(BasicBlock {
                statements: vec![
                    statement(StatementKind::StorageLive(closure)),
                    statement(StatementKind::Assign(
                        Place::local(closure),
                        Box::new(Rvalue::Closure {
                            body: closure_id,
                            captures: vec![Capture::Borrowed(Place::local(arg))],
                        }),
                    )),
                    statement(StatementKind::Assign(
                        Place::local(ret),
                        Box::new(Rvalue::Share(Place::local(closure))),
                    )),
                    statement(StatementKind::StorageDead(closure)),
                ],
                terminator: terminator(TerminatorKind::Return),
            });
            let violations = verify_counted(&file, BodyId(0), None, &none);
            assert!(
                violations
                    .iter()
                    .any(|v| v.contains("shares the borrowing closure _2")),
                "expected borrowing share rejection, got: {:?}",
                violations
            );
            assert!(!file.validate().is_empty());
        }

        // 6. Moving a lent function argument directly into RETURN without a promoting share.
        {
            let mut file = small_file();
            file.phase = MirPhase::Counted;
            let fn_ty = Type::function(false, Vec::new(), Type::Int);
            let body = &mut file.bodies[BodyId(0)];
            body.argument_count = 1;
            body.locals = prism_typed_tree::Arena::new();
            let ret = body
                .locals
                .alloc(local(fn_ty.clone(), LocalKind::Return, None));
            let arg = body
                .locals
                .alloc(local(fn_ty, LocalKind::Argument, Some("f")));
            body.lent_locals = vec![false, true];
            body.blocks = prism_typed_tree::Arena::new();
            body.blocks.alloc(BasicBlock {
                statements: vec![statement(StatementKind::Assign(
                    Place::local(ret),
                    Box::new(Rvalue::Use(Operand::Move(
                        Place::local(arg),
                        Span::default(),
                    ))),
                ))],
                terminator: terminator(TerminatorKind::Return),
            });
            let violations = verify_counted(&file, BodyId(0), None, &none);
            assert!(
                violations
                    .iter()
                    .any(|v| v.contains("moves the lent or frame function value _1")),
                "expected lent function argument move rejection, got: {:?}",
                violations
            );
            assert!(!file.validate().is_empty());
        }

        // 7. Moving or copying a `Projection::Payload`-projected lent nullable function parameter
        //    into RETURN or an owned call parameter without a promoting share.
        for use_copy in [false, true] {
            let mut file = small_file();
            file.phase = MirPhase::Counted;
            let fn_ty = Type::function(false, Vec::new(), Type::Int);
            let nullable_fn = Type::Nullable(Box::new(fn_ty.clone()));
            let body = &mut file.bodies[BodyId(0)];
            body.argument_count = 1;
            body.locals = prism_typed_tree::Arena::new();
            let ret = body
                .locals
                .alloc(local(fn_ty.clone(), LocalKind::Return, None));
            let arg = body
                .locals
                .alloc(local(nullable_fn, LocalKind::Argument, Some("f")));
            body.lent_locals = vec![false, true];
            let payload = Place::local(arg).project(Projection::Payload);
            let operand = if use_copy {
                Operand::Copy(payload, Span::default())
            } else {
                Operand::Move(payload, Span::default())
            };
            body.blocks = prism_typed_tree::Arena::new();
            body.blocks.alloc(BasicBlock {
                statements: Vec::new(),
                terminator: terminator(TerminatorKind::Call {
                    callee: Callee::Function(DeclarationPath::new("main", "Holder")),
                    arguments: vec![operand],
                    parameters: vec![fn_ty],
                    inline_parameters: crate::InlineParameters::NONE,
                    type_arguments: Vec::new(),
                    destination: Place::local(ret),
                    target: Some(BlockId(1)),
                    is_compose: false,
                    owned_parameters: OwnedParameters::All,
                }),
            });
            body.blocks.alloc(BasicBlock {
                statements: Vec::new(),
                terminator: terminator(TerminatorKind::Return),
            });
            let violations = verify_counted(&file, BodyId(0), None, &none);
            assert!(
                violations.iter().any(|v| v.contains(
                    "passes the lent, frame, or borrowing function value _1 to an owned parameter"
                )),
                "expected payload-projected lent function rejection (copy={}): {:?}",
                use_copy,
                violations
            );
            assert!(!file.validate().is_empty());
        }

        // 8. Returning a borrowing closure (`_0 = move _2`, non-lent) or passing it to an owned
        //    parameter must be rejected.
        {
            let (mut file, fn_ty, closure_id) = counted_closure_file(true);
            let body = &mut file.bodies[BodyId(0)];
            body.argument_count = 1;
            body.locals = prism_typed_tree::Arena::new();
            let ret = body
                .locals
                .alloc(local(fn_ty.clone(), LocalKind::Return, None));
            let arg = body
                .locals
                .alloc(local(Type::Int, LocalKind::Argument, Some("a")));
            let closure = body
                .locals
                .alloc(local(fn_ty, LocalKind::Temporary, Some("f")));
            body.lent_locals = vec![false, false, false];
            body.blocks = prism_typed_tree::Arena::new();
            body.blocks.alloc(BasicBlock {
                statements: vec![
                    statement(StatementKind::StorageLive(closure)),
                    statement(StatementKind::Assign(
                        Place::local(closure),
                        Box::new(Rvalue::Closure {
                            body: closure_id,
                            captures: vec![Capture::Borrowed(Place::local(arg))],
                        }),
                    )),
                    statement(StatementKind::Assign(
                        Place::local(ret),
                        Box::new(Rvalue::Use(Operand::Move(
                            Place::local(closure),
                            Span::default(),
                        ))),
                    )),
                    statement(StatementKind::StorageDead(closure)),
                ],
                terminator: terminator(TerminatorKind::Return),
            });
            let violations = verify_counted(&file, BodyId(0), None, &none);
            assert!(
                violations
                    .iter()
                    .any(|v| v.contains("moves the borrowing closure _2")),
                "expected borrowing closure return rejection, got: {:?}",
                violations
            );
            assert!(!file.validate().is_empty());
        }

        // 9. Under `shared-function-values` D4/D5, a borrowing closure may ONLY be passed to a
        //    lent inline parameter; passing it to any non-inline function, constructor, or
        //    external must be rejected.
        for (case, callee, is_inline_param, owned_parameters, use_copy, expect_ok) in [
            (
                "inline-fn-move",
                Callee::Function(DeclarationPath::new("main", "runInline")),
                true,
                OwnedParameters::None,
                false,
                true,
            ),
            (
                "non-inline-fn-move",
                Callee::Function(DeclarationPath::new("main", "keepFn")),
                false,
                OwnedParameters::None,
                false,
                false,
            ),
            (
                "plain-ctor-move",
                Callee::Function(DeclarationPath::new("main", "Runner")),
                false,
                OwnedParameters::All,
                false,
                false,
            ),
            (
                "external-owned-move",
                Callee::External(DeclarationPath::new("main", "take_fn_owned")),
                false,
                OwnedParameters::All,
                false,
                false,
            ),
            (
                "plain-ctor-copy",
                Callee::Function(DeclarationPath::new("main", "Runner")),
                false,
                OwnedParameters::All,
                true,
                false,
            ),
        ] {
            let (mut file, fn_ty, closure_id) = counted_closure_file(true);
            let body = &mut file.bodies[BodyId(0)];
            body.argument_count = 1;
            body.locals = prism_typed_tree::Arena::new();
            let ret = body
                .locals
                .alloc(local(Type::Unit, LocalKind::Return, None));
            let arg = body
                .locals
                .alloc(local(Type::Int, LocalKind::Argument, Some("a")));
            let closure = body
                .locals
                .alloc(local(fn_ty.clone(), LocalKind::Temporary, Some("f")));
            body.lent_locals = vec![false, false, false];
            let operand = if use_copy {
                Operand::Copy(Place::local(closure), Span::default())
            } else {
                Operand::Move(Place::local(closure), Span::default())
            };
            let mut inline_parameters = crate::InlineParameters::NONE;
            if is_inline_param {
                inline_parameters.set(0);
            }
            body.blocks = prism_typed_tree::Arena::new();
            body.blocks.alloc(BasicBlock {
                statements: vec![
                    statement(StatementKind::StorageLive(closure)),
                    statement(StatementKind::Assign(
                        Place::local(closure),
                        Box::new(Rvalue::Closure {
                            body: closure_id,
                            captures: vec![Capture::Borrowed(Place::local(arg))],
                        }),
                    )),
                ],
                terminator: terminator(TerminatorKind::Call {
                    callee,
                    arguments: vec![operand],
                    parameters: vec![fn_ty],
                    inline_parameters,
                    type_arguments: Vec::new(),
                    destination: Place::local(ret),
                    target: Some(BlockId(1)),
                    is_compose: false,
                    owned_parameters,
                }),
            });
            body.blocks.alloc(BasicBlock {
                statements: vec![statement(StatementKind::StorageDead(closure))],
                terminator: terminator(TerminatorKind::Return),
            });
            let violations = verify_counted(&file, BodyId(0), None, &none);
            let validation = file.validate();
            if expect_ok {
                assert!(
                    violations.is_empty(),
                    "{}: expected clean check_function_values, got: {:?}",
                    case,
                    violations
                );
                assert!(
                    validation.is_empty(),
                    "{}: expected clean validate(), got: {:?}",
                    case,
                    validation
                );
            } else {
                assert!(
                    violations.iter().any(|v| v.contains(
                        "passes the borrowing closure or inline parameter _2 to a non-inline parameter"
                    )),
                    "{}: expected non-inline-parameter rejection, got: {:?}",
                    case,
                    violations
                );
                assert!(
                    !validation.is_empty(),
                    "{}: expected validate() to reject",
                    case
                );
            }
        }
    }
}
