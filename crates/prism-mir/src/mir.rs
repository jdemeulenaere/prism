//! The MIR data model (D2 of `mir-lowering`): one control-flow graph per body, over typed locals
//! and places.
//!
//! The invariants a lowered file carries, checked by [`MirFile::validate`]:
//!
//! - **Locals** (D3). `_0` is the return place, `_1` to `_n` the arguments in parameter order
//!   (`this` first), then a closure's capture locals, then bindings and temporaries in order of
//!   creation. Every local is typed.
//! - **Blocks** (D9). `bb0` is the entry, every block is reachable from it and ends in a
//!   terminator; every jump targets a block of the body.
//! - **Types**. Every assignment's rvalue has its place's type, except [`Rvalue::Subtype`],
//!   whose operand's type differs from it; projections are well typed; a call's operands have
//!   its parameter types, and it has no successor exactly when its destination is `Nothing`.
//! - **Storage** (D6). Every local except the return place, the arguments, the captures and
//!   drop flags is marked live before its uses and dead on every path to the return, never live
//!   twice; only values whose type needs a drop ([`crate::needs_drop`]) are dropped.
//! - **Phase**. Lowering builds [`MirPhase::Built`] MIR; the borrow checker returns
//!   [`MirPhase::Elaborated`] MIR, whose drops are refined by moves and may be guarded by drop
//!   flags ([`LocalKind::DropFlag`]), and whose closure bodies record how they take each
//!   capture ([`Body::capture_modes`]), which only elaborated MIR has. Which captures a closure
//!   owns is already decided in MIR as lowered: the closure value moves or copies them
//!   ([`Capture::Owned`], D2 of `escaping-closures`).

use prism_ast::Span;
pub use prism_typed_tree::InlineParameters;
use prism_typed_tree::{
    define_id, Arena, BinaryOperator, BuiltinFunction, DeclarationPath, NominalId, OwnershipReason,
    Type, TypeParameter, TypeTable, UnaryOperator,
};

define_id!(
    /// A local of a body: `_0` is the return place.
    LocalId
);
define_id!(
    /// A basic block of a body: `bb0` is the entry.
    BlockId
);
define_id!(
    /// A body of a file.
    BodyId
);
define_id!(
    /// A region of a composable body that runs in a group of its own (D6 of
    /// `compose-transform`).
    GroupId
);

impl LocalId {
    /// The return place `_0`.
    pub const RETURN: LocalId = LocalId(0);
}

/// The MIR of one file: a body per function with a body, top-level `val`, parameter default
/// and closure (D3), in item order, each followed by the closures lowered inside it.
#[derive(Debug, Clone, PartialEq)]
pub struct MirFile {
    /// The file's module path (`app/main`).
    pub module: String,
    /// Whether the file's drops are as lowered or elaborated by the borrow checker.
    pub phase: MirPhase,
    /// The file's type table, in which the built-in `Range` also has the field `endInclusive`
    /// (D4).
    pub types: TypeTable,
    pub bodies: Arena<BodyId, Body>,
    /// The `external` functions the file declares, which have no body (D5 of
    /// `standard-library`).
    pub externals: Vec<ExternalDeclaration>,
}

/// An `external fun` a file declares: a runtime entry point named by the C symbol equal to the
/// name, with the Prism signature that gives its machine signature (D5 of `standard-library`).
#[derive(Debug, Clone, PartialEq)]
pub struct ExternalDeclaration {
    pub path: DeclarationPath,
    pub parameters: Vec<Type>,
    pub result: Type,
    /// Whether it is annotated `@TrackCaller`: its runtime entry takes the call's location as
    /// a last, pointer-sized argument (D6 of `library-state`).
    pub tracks_caller: bool,
    /// The declaration, where `E6005` points.
    pub span: Span,
}

/// The stage a file's MIR is at (D12 of `borrowck-moves`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirPhase {
    /// As lowered: every value whose type needs a drop is dropped where its scope ends, whether
    /// or not it was moved (D6 of `mir-lowering`).
    Built,
    /// Borrow-checked, with drops elaborated: a drop runs only where its value is present,
    /// statically or under a drop flag.
    Elaborated,
    /// Elaborated MIR the compose transform rewrote (D19 of `compose-transform`): composable
    /// bodies take the composer and their change words and run in groups, composable calls pass
    /// them, region markers became composer operations, and the compose runtime's intrinsics
    /// are composer operations too. What records, instances and the backend read.
    Composed,
    /// Composed MIR through the count pass (`count-optimizer`, [`crate::counts`]), one body at
    /// a time as the backend lowers it: the pass owns every retain and release of a counted
    /// reference, and a body's lent locals ([`Body::lent_locals`]) hold one without a count.
    /// Only `prism dump-mir --counted` and the tests' checker see a whole file of it.
    Counted,
}

impl MirPhase {
    /// Whether MIR of this phase went through the compose transform: composed and counted MIR.
    pub fn is_composed(self) -> bool {
        matches!(self, MirPhase::Composed | MirPhase::Counted)
    }
}

/// What a body is the code of.
#[derive(Debug, Clone, PartialEq)]
pub enum BodyOwner {
    /// A function or extension.
    Function(DeclarationPath),
    /// A top-level `val`'s initializer.
    Value(DeclarationPath),
    /// The generator of the default value of declared parameter `parameter` (counted without
    /// the receiver) of `function` (D11). `name` is the parameter's name.
    Default {
        function: DeclarationPath,
        parameter: usize,
        name: String,
    },
    /// The `index`-th closure lowered in the body `parent` (D13).
    Closure { parent: BodyId, index: usize },
    /// The `index`-th outlined `try` body lowered in the body `parent` (D3 of `exceptions-surface`).
    /// Never escapes and has no closure object: called through `prism_rt_protected_call` with a
    /// stack-allocated environment of pointers to captured places and optional out-slots.
    Try { parent: BodyId, index: usize },
    /// The restart function of the skippable composable `function`, a closure capturing
    /// nothing of type `(Int) -> Unit` that reads the kept arguments and calls the composable
    /// with the force bit (D10 of `compose-transform`).
    Restart { function: BodyId },
    /// A file-level function-form adapter closure shared by all conversions between one
    /// `(from_form, to_form)` pair in the unit (D13 of `shared-function-values`). `name` is the
    /// deterministic canonical key of the pair.
    FunctionAdapter { name: String },
}

impl BodyOwner {
    /// Whether the body's code is a closure's, called through a function value with its
    /// environment: a closure, a restart function, or a function-form adapter.
    pub fn is_closure(&self) -> bool {
        matches!(
            self,
            BodyOwner::Closure { .. }
                | BodyOwner::Restart { .. }
                | BodyOwner::FunctionAdapter { .. }
        )
    }

    /// Whether the body is a shared function-form adapter closure (D13 of
    /// `shared-function-values`).
    pub fn is_function_adapter(&self) -> bool {
        matches!(self, BodyOwner::FunctionAdapter { .. })
    }

    /// Whether the body's code is an outlined `try` body, called through a protected call.
    pub fn is_try(&self) -> bool {
        matches!(self, BodyOwner::Try { .. })
    }

    /// Whether the body's first argument is a receiver: exactly for the body of an extension,
    /// whose declaration path names its receiver type (D3 of `borrowck-elision`).
    pub fn has_receiver(&self) -> bool {
        matches!(self, BodyOwner::Function(path) if path.receiver.is_some())
    }

    /// Whether the body's first argument is a context parameter, which precedes the receiver
    /// (D9 of `receiver-lambdas`).
    pub fn has_context(&self) -> bool {
        matches!(self, BodyOwner::Function(path) if path.context.is_some())
    }
}

/// Which parameters of a function are owned by it (D3 of `count-optimizer`): the value
/// parameters of a class's constructors and initializers, which are stored. Every other counted
/// parameter of a Prism body, and every receiver, is lent by the caller. It is a fact of the
/// declaration's kind, never of a body: the MIR builder writes it on the body and on each call
/// of it, from the declaration the path names in the file's own type table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OwnedParameters {
    /// A function, a member, an accessor, a closure, a generator: nothing is owned.
    #[default]
    None,
    /// A constructor, the function named like its class: every parameter.
    All,
    /// An initializer `Class#init`: every parameter but the last, the object it initializes.
    AllButLast,
}

impl OwnedParameters {
    /// What the function `path` owns of its parameters, `types` being the table of the file
    /// that declares or calls it (which names the class of a constructor it declares or calls).
    pub fn of_function(types: &TypeTable, path: &DeclarationPath) -> Self {
        if path.receiver.is_some() {
            OwnedParameters::None
        } else if path.name.ends_with("#init") {
            OwnedParameters::AllButLast
        } else if types.is_class(&prism_typed_tree::NominalId::new(
            path.module.as_str(),
            path.name.as_str(),
        )) {
            OwnedParameters::All
        } else {
            OwnedParameters::None
        }
    }

    /// Whether parameter `index` of `count` is owned.
    pub fn owns(self, index: usize, count: usize) -> bool {
        match self {
            OwnedParameters::None => false,
            OwnedParameters::All => true,
            OwnedParameters::AllButLast => index + 1 < count,
        }
    }
}

/// The control-flow graph of one body.
#[derive(Debug, Clone, PartialEq)]
pub struct Body {
    pub owner: BodyOwner,
    /// Whether the body is a `compose fun` or a composable closure.
    pub is_compose: bool,
    /// Whether the body is a part closure (D11 of `shared-function-values`, D-024): allocated
    /// on the heap with `PART_BIT` + `PART_FLAG`, capture 0 being its uncounted owner.
    pub is_part: bool,
    /// Whether the body is a compiler-synthesized function-form adapter closure (D13 of
    /// `shared-function-values`), whether file-level (`BodyOwner::FunctionAdapter`) or per-body
    /// polymorphic (`BodyOwner::Closure` inside a generic function).
    pub is_function_adapter: bool,
    /// Whether the body is a composable annotated `@ExplicitGroupsComposable`, which the
    /// compose transform gives no group of its own, no kept parameters, no skipping and no
    /// restart function (D5 of `compose-library-in-prism`).
    pub explicit_groups: bool,
    /// The type parameters the body's types may mention: its function's, also for the
    /// function's default generators and closures, and none for a top-level `val`. A generic
    /// body is lowered once, polymorphically (D9 of `generics`).
    pub type_parameters: Vec<TypeParameter>,
    /// The type arguments of an instance of a generic body (D6 of `monomorphization`), which
    /// replace its type parameters: empty for every body lowered from source, and never
    /// together with type parameters.
    pub type_arguments: Vec<Type>,
    /// `_0` the return place, then the arguments, then the captures, then bindings and
    /// temporaries in order of creation.
    pub locals: Arena<LocalId, LocalDeclaration>,
    /// The number of arguments: they are `_1` to `_argument_count`.
    pub argument_count: usize,
    /// The number of capture locals, which follow the arguments. Zero outside closures.
    pub capture_count: usize,
    /// How the closure takes each capture local, in capture order: empty in MIR as lowered,
    /// which leaves how a borrowed capture is borrowed to the borrow checker, and one mode per
    /// capture local in elaborated MIR (D10 of `borrowck-exclusivity`): `Owned` for the captures
    /// the closure value moves or copies, as lowered.
    pub capture_modes: Vec<CaptureMode>,
    /// For a closure that owns some of its captures, why it does, as the typed tree records it
    /// (D2 of `escaping-closures`), for diagnostics.
    pub ownership_reason: Option<OwnershipReason>,
    /// For a closure, per capture local in capture order, the path an owned whole binding was
    /// widened from, as the typed tree records it (D10 of `path-captures`), for diagnostics.
    /// Empty when no capture was widened.
    pub capture_widenings: Vec<Option<prism_typed_tree::Widening>>,
    /// The blocks; `bb0` is the entry.
    pub blocks: Arena<BlockId, BasicBlock>,
    /// The regions of a composable body that contain composable calls, each run in a group of
    /// its own, which [`StatementKind::GroupStart`] and [`StatementKind::GroupEnd`] mark (D6 of
    /// `compose-transform`). Empty for every other body, and in composed MIR.
    pub groups: Arena<GroupId, GroupRegion>,
    /// For a composable closure, where it is written in its parent: the region and the step
    /// its group's key is derived from (D5 of `compose-transform`). `None` for every other
    /// body.
    pub origin: Option<ClosureOrigin>,
    /// The key of the body's own group, which the compose transform sets on every composable
    /// function and closure it composes: what a reload's affected bodies are named by (D5 of
    /// `compose-hot-reload`). `None` for every other body, and before composition.
    pub body_key: Option<u64>,
    /// Whether a call of the body requests an instance: a call of a function or a default
    /// generator with type arguments ([`crate::InstanceRequest::of_call`]). Recorded where the
    /// body is built, while its blocks are at hand, so that a file's summary visits only the
    /// bodies that request instances instead of every block of the file
    /// ([`Body::scan_requests_instances`]; the validator checks that they agree).
    pub requests_instances: bool,
    /// Whether the body is a function annotated `@TrackCaller` (D6 of `library-state`): its
    /// last argument is the location of the call running it, a word, which its located
    /// run-time errors and its calls of other such functions use instead of their own.
    pub caller_location: bool,
    /// The types of a function's arguments and result, of a top-level value, or of the
    /// locals a closure takes and captures, as the program wrote them, when one of them names
    /// a class or an interface: a slot contract
    /// covers them, since the lowered types forget an interface's identity and a class's type
    /// arguments (`hot-reload`, "Slots Record the Contract of Their Code"). `None` for any other
    /// body.
    pub written_signature: Option<Vec<Type>>,
    /// The locals that hold a counted reference without a count of their own, by local index
    /// (D2 of `count-optimizer`): set by the count pass alone, and empty before it, which every
    /// body built, decoded, instantiated or composed is. A lent local is never dropped, never
    /// recorded in a shadow frame and never moved into an owned position.
    pub lent_locals: Vec<bool>,
    /// Which of its arguments the body owns (D3 of `count-optimizer`): those of a constructor
    /// or an initializer of a class, from its declaration's kind.
    pub owned_arguments: OwnedParameters,
    /// For a [`BodyOwner::Try`] body, the type of the normal-completion out-slot written by
    /// [`StatementKind::WriteOut`] with [`TryOutSlot::Result`], when the `try` produces a
    /// non-`Unit`, non-`Nothing` value. `None` for all other bodies.
    pub try_result_type: Option<Type>,
    /// For a [`BodyOwner::Try`] body, the type of the enclosing function's return out-slot
    /// written by [`StatementKind::WriteOut`] with [`TryOutSlot::Return`], when a `return` inside
    /// the `try` returns a non-`Unit`, non-`Nothing` value. `None` for all other bodies.
    pub try_return_type: Option<Type>,
    /// For a [`BodyOwner::Try`] body, the exit-tag protocol shared with its caller's
    /// [`TerminatorKind::ProtectedCall`] (`has_normal` and the ordered 1-based exit tags), hashed
    /// into the hot-reload slot contract so exit-tag changes split the slot cleanly.
    pub try_exits: Option<TryExitProtocol>,
    pub span: Span,
}

/// The exit-tag protocol of an outlined [`BodyOwner::Try`] body (`exceptions-surface`, D3):
/// whether tag `0` (normal completion) is reachable and what each 1-based exit tag means.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TryExitProtocol {
    pub has_normal: bool,
    pub exits: Vec<TryExitKind>,
}

/// The meaning of a 1-based exit tag returned by a [`BodyOwner::Try`] body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TryExitKind {
    /// Return from the enclosing Prism function/closure.
    Return,
    /// `break` targeting the enclosing loop at the given depth (`0` = outermost enclosing loop).
    Break(u32),
    /// `continue` targeting the enclosing loop at the given depth (`0` = outermost enclosing loop).
    Continue(u32),
}

/// Which out-slot of an outlined [`BodyOwner::Try`] body's environment [`StatementKind::WriteOut`]
/// writes to (D3 of `exceptions-surface`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TryOutSlot {
    /// The `try` expression's normal-completion value slot in the enclosing frame.
    Result,
    /// The enclosing function's `return` value slot in the enclosing frame.
    Return,
}

/// A region of a composable body that runs in a replaceable group of its own: a branch, a
/// conditional operand, the part of a safe call after its test, or a loop around all its
/// iterations, containing a composable call (D5 and D6 of `compose-transform`).
#[derive(Debug, Clone, PartialEq)]
pub struct GroupRegion {
    /// The region it is written in, `None` for the body's own group.
    pub parent: Option<GroupId>,
    /// The construct that makes it a region, with its ordinal among the sibling constructs of
    /// that kind.
    pub step: GroupStep,
    pub span: Span,
    /// For a loop, whether a `continue` targets it. The composable calls and `remember`s made
    /// directly in such a loop's group then run in call-site groups of their own, since a
    /// `continue` can skip some of them in one iteration and not in another.
    pub continued: bool,
}

/// The construct of a region, with its ordinal among the regions of constructs of the same
/// kind in its parent region, in source order. A group's key hashes its parent's key and its
/// step, never a source position (D5 of `compose-transform`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GroupStep {
    /// Branch `branch` of an `if`: 0 for `then`, 1 for `else`.
    If { ordinal: u32, branch: u32 },
    /// Branch `branch` of a `when`, in branch order.
    When { ordinal: u32, branch: u32 },
    /// A whole `when` whose patterns or guards contain a composable call, around its tests and
    /// its branches' regions, so that the tests that run vary only inside it.
    WhenTests { ordinal: u32 },
    /// The right operand of `&&`.
    And { ordinal: u32 },
    /// The right operand of `||`.
    Or { ordinal: u32 },
    /// The fallback of `?:`.
    Elvis { ordinal: u32 },
    /// A `?.` chain.
    SafeCall { ordinal: u32 },
    /// A loop, around all its iterations.
    Loop { ordinal: u32 },
    /// Clause `clause` of a `try`'s `catch` chain in a composable body.
    Catch { ordinal: u32, clause: u32 },
    /// The `finally` block of a `try` in a composable body.
    Finally { ordinal: u32 },
}

impl GroupStep {
    /// The step as the dump prints it: `if 0 then`, `when 1 branch 2`, `loop 0`.
    pub fn describe(&self) -> String {
        match self {
            GroupStep::If { ordinal, branch } => {
                format!(
                    "if {} {}",
                    ordinal,
                    if *branch == 0 { "then" } else { "else" }
                )
            }
            GroupStep::When { ordinal, branch } => format!("when {} branch {}", ordinal, branch),
            GroupStep::WhenTests { ordinal } => format!("when {} tests", ordinal),
            GroupStep::And { ordinal } => format!("and {}", ordinal),
            GroupStep::Or { ordinal } => format!("or {}", ordinal),
            GroupStep::Elvis { ordinal } => format!("elvis {}", ordinal),
            GroupStep::SafeCall { ordinal } => format!("safe call {}", ordinal),
            GroupStep::Loop { ordinal } => format!("loop {}", ordinal),
            GroupStep::Catch { ordinal, clause } => format!("try {} catch {}", ordinal, clause),
            GroupStep::Finally { ordinal } => format!("try {} finally", ordinal),
        }
    }
}

/// Where a composable closure is written in its parent body (D5 of `compose-transform`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClosureOrigin {
    /// The parent's region it is written in, `None` at the parent's top level.
    pub region: Option<GroupId>,
    pub step: ClosureStep,
}

/// How a composable closure is reached from its region.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ClosureStep {
    /// Written as argument `parameter` of a call of `callee` (its declaration path, the
    /// built-in's name, or `<value>` for a function value), the `ordinal`-th such argument of
    /// that callee and parameter in the region.
    Argument {
        callee: String,
        ordinal: u32,
        parameter: u32,
    },
    /// Any other composable closure, the `ordinal`-th such one of the region.
    Value { ordinal: u32 },
}

impl ClosureStep {
    /// The step as the dump prints it.
    pub fn describe(&self) -> String {
        match self {
            ClosureStep::Argument {
                callee,
                ordinal,
                parameter,
            } => format!("argument {} of {} call {}", parameter, callee, ordinal),
            ClosureStep::Value { ordinal } => format!("value {}", ordinal),
        }
    }
}

impl Body {
    /// Whether `local` is lent: holds a counted reference without a count of its own (D2 of
    /// `count-optimizer`).
    pub fn is_lent(&self, local: LocalId) -> bool {
        self.lent_locals
            .get(local.0 as usize)
            .copied()
            .unwrap_or(false)
    }

    /// Whether the body requests an instance, scanned from its blocks: what
    /// [`Body::requests_instances`] records.
    pub fn scan_requests_instances(&self) -> bool {
        crate::InstanceRequest::of_body(self).next().is_some()
    }

    /// The type of the return place.
    pub fn return_type(&self) -> &Type {
        &self.locals[LocalId::RETURN].ty
    }

    /// The argument locals, in parameter order.
    pub fn arguments(&self) -> impl Iterator<Item = LocalId> {
        (1..=self.argument_count).map(|i| LocalId(i as u32))
    }

    /// Whether `local` is the return place, an argument, a capture or a drop flag, none of which
    /// has storage markers.
    pub fn is_unmarked(&self, local: LocalId) -> bool {
        self.locals.get(local).is_some_and(|declaration| {
            matches!(
                declaration.kind,
                LocalKind::Return
                    | LocalKind::Argument
                    | LocalKind::Capture
                    | LocalKind::DropFlag
                    | LocalKind::AccessRecord
            )
        })
    }
}

/// How a closure takes one of its captures: owned, as lowering decided it, or borrowed, as the
/// borrow checker infers it (D10 of `borrowck-exclusivity`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CaptureMode {
    /// A shared borrow: the closure only reads the binding.
    Shared,
    /// A mutable borrow: the closure writes the binding, writes through it, borrows it
    /// mutably, or holds a nested closure that captures it mutably.
    Mutable,
    /// The closure owns the binding's value, moved, copied, or shared into it when it was built.
    Owned,
}

/// A local of a body.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalDeclaration {
    pub ty: Type,
    pub kind: LocalKind,
    /// Whether the binding is a `var`.
    pub mutable: bool,
    /// Whether the local holds a shared 24-byte cell (`Rc<T>`) for a captured reassigned `var`
    /// (D6 of `shared-function-values`).
    pub is_cell: bool,
    /// Whether the local (or captured local) stores a weak cell pointer (`@Weak`, `weak-references`
    /// D2) rather than a strong object pointer: hashed into closure and `try` slot contracts so
    /// hot reload splits/restarts instead of repointing across strong/weak storage changes.
    pub is_weak: bool,
    /// The name of the binding the local stands for.
    pub name: Option<String>,
    /// The typed-tree binding the local stands for, if any.
    pub binding: Option<prism_typed_tree::LocalId>,
    /// Whether this argument is an inline parameter of an `inline fun` (`shared-function-values`
    /// D4): a function-typed parameter that is neither `noinline` nor `crossinline`.
    pub is_inline_parameter: bool,
    pub span: Span,
    /// The order in which the builder put the local into its scope, from 1, or 0 for a local
    /// no scope owns (a drop flag, a local the compose transform adds): a `return` drops the
    /// locals it drops in descending rank, so a raise releases records in that order (D5 of
    /// `error-unwinding`). Not printed by dumps.
    pub scope_rank: u32,
}

/// What a local is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalKind {
    /// `_0`, the return place.
    Return,
    /// An argument: a parameter, `this`, a closure parameter, or a default generator's input.
    Argument,
    /// A closure's capture local, which stands for the captured binding (D13).
    Capture,
    /// A local `val` or `var`, or a `for` loop's variable.
    User,
    /// A value the lowering introduced.
    Temporary,
    /// A `Bool` that drop elaboration introduced, true exactly when the local whose drop it
    /// guards holds a value (D12 of `borrowck-moves`). Only elaborated MIR has drop flags; they
    /// follow every other local and have no storage markers.
    DropFlag,
    /// An `Int` recording a field access's position on the access stack, or a depth (D8 of
    /// `mutable-fields-through-references`): `-1` from the body's entry and again once its
    /// accesses end, so a scope ending on a path that took none ends nothing. It has no storage
    /// markers.
    AccessRecord,
}

/// A basic block: straight-line statements, then one terminator.
#[derive(Debug, Clone, PartialEq)]
pub struct BasicBlock {
    pub statements: Vec<Statement>,
    pub terminator: Terminator,
}

/// A statement, with the span of the source it comes from.
#[derive(Debug, Clone, PartialEq)]
pub struct Statement {
    pub kind: StatementKind,
    pub span: Span,
}

/// What a statement does.
#[derive(Debug, Clone, PartialEq)]
pub enum StatementKind {
    /// Writes the rvalue's value to the place.
    Assign(Place, Box<Rvalue>),
    /// The local's storage starts.
    StorageLive(LocalId),
    /// The local's storage ends.
    StorageDead(LocalId),
    /// The place is read and its value discarded, so the borrow checker sees the use.
    Read(Place),
    /// Moves the whole local `source`, an enum holding variant `variant` or a struct (`None`),
    /// into one local per listed part, `(index, target)`: payload or field `index` goes to the
    /// whole local `target` (D15 of `payload-patterns`). Every non-`Copy` part is listed exactly
    /// once, so nothing is left behind; `Copy` parts may be listed or not. It is one whole-value
    /// move and one initialization per part, which is what the borrow checker sees.
    Destructure {
        source: LocalId,
        variant: Option<usize>,
        parts: Vec<(usize, LocalId)>,
    },
    /// The region `GroupId` of a composable body starts (D6 of `compose-transform`). It reads,
    /// writes, moves and drops nothing.
    GroupStart(GroupId),
    /// The region `GroupId` ends, on a path that leaves it: falling through, or by `return`,
    /// `break` or `continue`.
    GroupEnd(GroupId),
    /// Begins a run-time access to the memory of `place`, exclusive or shared, located at the
    /// statement's span (D3 and D8 of `mutable-fields-through-references`): a conflicting access
    /// another borrow holds ends the program with `field accessed while borrowed`. The `Int`
    /// local `record` receives the access's position on the per-thread access stack, which an
    /// [`StatementKind::EndAccesses`] of it ends. `holder`, when present, is the local whose
    /// value borrows through the access: the borrow checker keeps it tied to `record`, so a use
    /// of it after the access ended is `E5006`.
    BeginAccess {
        place: Place,
        exclusive: bool,
        record: LocalId,
        holder: Option<LocalId>,
    },
    /// Writes the depth of the access stack to the `Int` local `record`: before and after a
    /// call whose result can hold a borrow, which brackets the accesses its callee leaves held
    /// (D5 of `mutable-fields-through-references`). `holder`, on the depth after the call, is
    /// the call's destination, tied to `record` as [`StatementKind::BeginAccess`] ties its
    /// holder.
    AccessDepth {
        record: LocalId,
        holder: Option<LocalId>,
    },
    /// The group open at the call that follows keeps a share of the `Rc` at the place, an
    /// argument's way to outlive a composable it is lent to (D3 of
    /// `composable-arguments-outlive`): the borrow checker sees a read of the place. Only
    /// composable bodies have one, which the compose transform turns into a `keep share`
    /// operation.
    KeepShare(Place),
    /// Tests that the checked property stored at `place` is initialized (D13 of `classes`):
    /// `place` is a field of an object's contents, of the nullable of the property's type, and
    /// a `null` there ends the program with the uninitialized-property error for `property`
    /// of `class`, located at the statement's span. The place is read, and nothing else: the
    /// payload is read by what follows.
    CheckInitialized {
        place: Place,
        property: String,
        class: String,
    },
    /// Ends the accesses from the position `start` holds up to the depth `end` holds, or the
    /// one access at `start` without `end`. When `handed_over`, the body is returning a result
    /// that can hold a borrow: the accesses stay held for the caller, which ends them (D5 of
    /// `mutable-fields-through-references`), and the borrow checker unties their holders.
    EndAccesses {
        start: LocalId,
        end: Option<LocalId>,
        handed_over: bool,
    },
    /// Inside a [`BodyOwner::Try`] body, writes an owned/copied value into the parent frame's
    /// out-slot (`Result` or `Return`) without dropping old contents, right before returning the
    /// exit tag (D3 of `exceptions-surface`).
    WriteOut { slot: TryOutSlot, value: Operand },
}

impl StatementKind {
    /// The assignment of `rvalue` to `place`.
    pub fn assign(place: Place, rvalue: Rvalue) -> Self {
        StatementKind::Assign(place, Box::new(rvalue))
    }
}

/// The end of a block, with the span of the source it comes from.
#[derive(Debug, Clone, PartialEq)]
pub struct Terminator {
    pub kind: TerminatorKind,
    pub span: Span,
}

/// How a block ends.
#[derive(Debug, Clone, PartialEq)]
pub enum TerminatorKind {
    Goto(BlockId),
    /// Jumps to the target of the first value equal to `value`, else to `otherwise`. `value` is
    /// a `Bool` (`0` is `false`) or an `Int`.
    SwitchInt {
        value: Operand,
        targets: Vec<(u64, BlockId)>,
        otherwise: BlockId,
    },
    /// Calls `callee` with one operand per parameter, in parameter order (the receiver first),
    /// writes its result to `destination` and continues at `target`, or never returns when
    /// `target` is `None` (the callee returns `Nothing`).
    Call {
        callee: Callee,
        arguments: Vec<Operand>,
        /// The type of each parameter, as the callee declares it: it mentions a generic callee's
        /// type parameters. The operand of parameter `i` has the type `parameters[i]` with
        /// `type_arguments` substituted ([`TerminatorKind::parameter_type`]).
        parameters: Vec<Type>,
        /// Parameter positions of an `inline fun` callee that are inline parameters
        /// (`shared-function-values` D4): empty for every non-inline callee.
        inline_parameters: InlineParameters,
        /// The type arguments of a generic callee, in the order of its type parameters; empty
        /// for any other callee. Inside a generic body they may mention the body's own type
        /// parameters (D9 of `generics`).
        type_arguments: Vec<Type>,
        destination: Place,
        target: Option<BlockId>,
        is_compose: bool,
        /// Which parameters the callee owns (D3 of `count-optimizer`): those of a constructor
        /// or an initializer of a class, from the callee's declaration. What is passed for
        /// any other counted parameter of a Prism callee is lent to it.
        owned_parameters: OwnedParameters,
    },
    /// Drops the value of `place` and continues at `target`. As lowered, drops are not refined
    /// by moves (D6); in elaborated MIR a drop runs only where its value is present.
    Drop {
        place: Place,
        target: BlockId,
    },
    Return,
    Unreachable,
    /// Reads the slot at the composer's cursor (D19 of `compose-transform`): when it holds a
    /// value of `slot_type`, copies it to `destination`, moves the cursor past it and continues
    /// at `found`; otherwise continues at `missing`. Only in composed MIR. `slot_type` is the
    /// type as the program wrote it, its class types not lowered, so that its record's
    /// fingerprint covers an interface's identity and the type arguments; the value has its
    /// representation, [`Type::lowered_classes`] (`compose`, "State Whose Type Changed Is
    /// Reset").
    Remembered {
        composer: Operand,
        slot_type: Type,
        destination: Place,
        found: BlockId,
        missing: BlockId,
    },
    /// Calls the outlined [`BodyOwner::Try`] body `body` through `prism_rt_protected_call`
    /// (D3 of `exceptions-surface`). `captures` are borrowed places in the enclosing body;
    /// `result_slot` and `return_slot` are uninitialized stack locals in the enclosing body whose
    /// addresses are passed in the environment so `body` can initialize them via
    /// [`StatementKind::WriteOut`]. Return tag `0` jumps to `normal` (when reachable), tag
    /// `tag` in `exits` jumps to its exit block, and a non-zero raised `ErrorWord` jumps to
    /// `on_error`.
    ProtectedCall {
        body: BodyId,
        captures: Vec<Place>,
        result_slot: Option<LocalId>,
        return_slot: Option<LocalId>,
        normal: Option<BlockId>,
        exits: Vec<(u32, BlockId)>,
        on_error: BlockId,
    },
}

impl TerminatorKind {
    /// For a call, the type of the operand of parameter `index`: its declared type with the
    /// call's type arguments substituted.
    pub fn parameter_type(&self, index: usize) -> Option<Type> {
        match self {
            TerminatorKind::Call {
                parameters,
                type_arguments,
                ..
            } => parameters
                .get(index)
                .map(|ty| ty.substitute(type_arguments)),
            _ => None,
        }
    }

    /// The blocks this terminator may jump to, in order.
    pub fn successors(&self) -> Vec<BlockId> {
        match self {
            TerminatorKind::Goto(target) => vec![*target],
            TerminatorKind::SwitchInt {
                targets, otherwise, ..
            } => targets
                .iter()
                .map(|(_, target)| *target)
                .chain(std::iter::once(*otherwise))
                .collect(),
            TerminatorKind::Call { target, .. } => target.iter().copied().collect(),
            TerminatorKind::Drop { target, .. } => vec![*target],
            TerminatorKind::Remembered { found, missing, .. } => vec![*found, *missing],
            TerminatorKind::ProtectedCall {
                normal,
                exits,
                on_error,
                ..
            } => normal
                .iter()
                .copied()
                .chain(exits.iter().map(|(_, target)| *target))
                .chain(std::iter::once(*on_error))
                .collect(),
            TerminatorKind::Return | TerminatorKind::Unreachable => Vec::new(),
        }
    }

    /// The blocks this terminator may jump to, mutably, in the order of [`Self::successors`].
    pub fn successors_mut(&mut self) -> Vec<&mut BlockId> {
        match self {
            TerminatorKind::Goto(target) => vec![target],
            TerminatorKind::SwitchInt {
                targets, otherwise, ..
            } => targets
                .iter_mut()
                .map(|(_, target)| target)
                .chain(std::iter::once(otherwise))
                .collect(),
            TerminatorKind::Call { target, .. } => target.iter_mut().collect(),
            TerminatorKind::Drop { target, .. } => vec![target],
            TerminatorKind::Remembered { found, missing, .. } => vec![found, missing],
            TerminatorKind::ProtectedCall {
                normal,
                exits,
                on_error,
                ..
            } => normal
                .iter_mut()
                .chain(exits.iter_mut().map(|(_, target)| target))
                .chain(std::iter::once(on_error))
                .collect(),
            TerminatorKind::Return | TerminatorKind::Unreachable => Vec::new(),
        }
    }
}

/// A memory location: a local followed by projections.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Place {
    pub local: LocalId,
    pub projections: Vec<Projection>,
}

impl Place {
    /// The whole local `local`.
    pub fn local(local: LocalId) -> Self {
        Self {
            local,
            projections: Vec::new(),
        }
    }

    /// The return place `_0`.
    pub fn return_place() -> Self {
        Self::local(LocalId::RETURN)
    }

    /// This place followed by `projection`.
    pub fn project(&self, projection: Projection) -> Self {
        let mut place = self.clone();
        place.projections.push(projection);
        place
    }

    /// The local, when the place is a whole local.
    pub fn as_local(&self) -> Option<LocalId> {
        self.projections.is_empty().then_some(self.local)
    }
}

/// One step from a place to a part of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Projection {
    /// The referent of a `&T`, `&mut T` or `Heap<T>`.
    Deref,
    /// Field `index` of a struct, in declaration order.
    Field(usize),
    /// The payload of a nullable that is not `null`.
    Payload,
    /// Payload `field` of variant `variant` of an enum, typed with the enum's type arguments
    /// substituted (D15 of `payload-patterns`). Payloads of different variants share storage.
    VariantField { variant: usize, field: usize },
}

/// A value read by an rvalue or a terminator. An operand that reads a place records the span of
/// the source that reads it, so that the borrow checker can point at the operand rather than at
/// its whole statement (both `s` of `Pair(s, s)`).
#[derive(Debug, Clone, PartialEq)]
pub enum Operand {
    /// The place's value, copied out of it (its type is `Copy`).
    Copy(Place, Span),
    /// The place's value, moved out of it.
    Move(Place, Span),
    Constant(Constant),
}

/// A constant value.
#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    /// A `Byte`, `Short`, `Int` or `Long` (D13 of `numeric-tower`): each number type has its
    /// own constant, whose value is in its type's range.
    Byte(i8),
    Short(i16),
    Int(i64),
    Long(i64),
    Float(f32),
    Double(f64),
    Bool(bool),
    /// One UTF-16 unit (D8 of `strings-as-objects`).
    Char(u16),
    /// A string literal, which evaluates to a fresh owned `String`.
    String(String),
    /// A static `KProperty<*>` object emitted for a delegated declaration (D4 of
    /// `property-delegation`), identified uniquely by `(module, id)` with property name `name`.
    KProperty {
        module: String,
        id: u32,
        name: String,
    },
    Unit,
    /// `null`, of the nullable type it is used at.
    Null(Type),
    /// An entry of an enum class, by its ordinal (D9 of `data-enum-sealed`): of the type
    /// [`Type::EnumClass`] of `enum_id`.
    Entry {
        enum_id: NominalId,
        ordinal: u32,
    },
    /// A shared borrow `&T` of a top-level `val` (D5).
    TopLevelValue(DeclarationPath),
    /// The location of the call it is passed to, an `Int` word: in a body with a caller
    /// location, that body's own (forwarded), else the address of a static record of the
    /// call's file, line and column (D6 of `library-state`). Only the hidden last argument of
    /// a call of a function annotated `@TrackCaller` is one.
    CallerLocation,
}

/// A value computed by an assignment.
#[derive(Debug, Clone, PartialEq)]
pub enum Rvalue {
    Use(Operand),
    /// A borrow of the place, shared or mutable, and why it exists.
    Borrow {
        mutable: bool,
        origin: BorrowOrigin,
        place: Place,
    },
    /// An arithmetic or comparison operator; both operands have one type.
    Binary(BinaryOperator, Operand, Operand),
    Unary(UnaryOperator, Operand),
    /// The variant index of an enum place, or the tag of a nullable place (`0` for `null`, `1`
    /// otherwise), as an `Int`.
    Discriminant(Place),
    /// Another reference to the object the place refers to (D3 of `classes`): the place, a
    /// share or a nullable of one, is read and stays initialized, and the object's count grows
    /// by one unless the place holds `null`. It calls nothing and ends no block; the borrow
    /// checker sees a read of the place.
    Share(Place),
    /// Builds or retains a weak cell for the nullable class or interface value at `place`
    /// (`weak-references` D1, D2). Reads `place` without moving it and produces an owned
    /// nullable weak cell reference.
    WeakMake(Place),
    /// Reads the nullable weak cell at `place`, returning an owned strong reference to its
    /// target or `null` if the cell is null or cleared (`weak-references` D1, D2). Reads
    /// `place` without moving it.
    WeakRead(Place),
    /// A struct or variant built from its fields, in declaration order.
    Aggregate(AggregateKind, Vec<Operand>),
    /// `T` to `T?`: sets the tag.
    WrapNullable(Operand),
    /// Any other subtyping step, to the type of the assigned place (D2).
    Subtype(Operand),
    /// A value converted to a word, of the type of the assigned place, `Any` or `Any?` (D6 of
    /// `uniform-words`): the operand, a scalar, a share or a nullable of one, is consumed. A
    /// scalar of at most 32 bits becomes an immediate, a 64-bit number a box, a share is the
    /// word itself and `null` is 0.
    Box(Operand),
    /// A word converted to a value of the type of the assigned place, checked (D7 of
    /// `uniform-words`): a word that does not hold a value of that type ends the program with
    /// the class-cast error, at the statement's span. The operand is a shared borrow of the
    /// word when the type is `Copy`, and the word itself, moved, otherwise.
    Unbox(Operand),
    /// As [`Rvalue::Unbox`], to the nullable type of the assigned place: a word that does not
    /// hold a value of its payload type gives `null`, and is released when the operand was
    /// moved.
    UnboxOrNull(Operand),
    /// Whether the word the operand, a shared borrow, refers to holds a value of the type: a
    /// `Boolean` (D8 of `uniform-words`). The word is neither moved nor copied.
    IsType(Operand, Type),
    /// The value of the closure `body`, built from its captures in capture order (D13): the
    /// place of each binding it borrows, and a move or copy of each one it owns.
    Closure {
        body: BodyId,
        captures: Vec<Capture>,
    },
    /// A string template's `String`, built from its parts in order (D10 of
    /// `string-templates`): constant text, and values, each a `&String` (a shared `Operator`
    /// borrow) or an `Int`, `Double`, `Bool` or `Char`.
    Template(Vec<TemplatePart>),
    /// The number operand converted to the number type of the place assigned (D4 of
    /// `numeric-tower`): a written conversion (`n.toLong()`) or the operand of the lower rank of
    /// a mixed operation. It calls nothing and ends no block.
    Convert(Operand),
    /// A bitwise operation, without overflow checks: how composed MIR builds change words (D19
    /// of `compose-transform`), and what the bit functions lower to (D7 of `numeric-tower`).
    /// Its operands have the type of the place assigned, but for a shift's count, an `Int`.
    Bits(BitOperator, Operand, Operand),
    /// The value moved into the composition, which the group open at the call keeps, and a
    /// shared reference to where it is kept (D4 and D12 of `composable-arguments-outlive`): an
    /// argument of a composable that is a temporary or a whole owned local, or a closure written
    /// in a composable body for a function-reference parameter. The borrow checker sees a loan
    /// held by the result that lasts the whole body; only composable bodies make one, which the
    /// compose transform turns into a `keep value` operation.
    Keep(Operand),
    /// Marks a `ProtectedCall` out-slot (`result_slot` or `return_slot`) as initialized on the
    /// edge where the outlined `try` body wrote it via [`StatementKind::WriteOut`] (D3 of
    /// `exceptions-surface`). Emits no copy in codegen; sets the slot's shadow record.
    TryResult,
    /// Receives the owned `ErrorWord` (`Any`) on the `on_error` successor of a
    /// [`TerminatorKind::ProtectedCall`] (D3 of `exceptions-surface`).
    CaughtError,
    /// Tests whether the `ErrorWord` in `Place` (type `Any`, read in place) matches exception
    /// class `NominalId` — either a thrown object whose display contains the class or a catchable
    /// `RuntimeError` whose `PanicKind` maps to it or a subclass (D4 of `exceptions-surface`).
    ErrorMatches(Place, NominalId),
    /// Tests whether the `ErrorWord` in `Place` (type `Any`, read in place) is a fatal
    /// `RuntimeError` (`StackOverflow`, `OutOfMemory`, `MemoryLimit`, etc.) that must bypass
    /// `finally` as well as `catch` (D6 of `exceptions-surface`).
    ErrorIsFatal(Place),
    /// Atomically moves the value out of a captured nullable `try` move-slot (`Place` of type
    /// `T?`), clearing the slot to `null` without dropping the moved value (`exceptions-surface`, D3).
    TakeNullable(Place),
}

/// A bitwise operator of [`Rvalue::Bits`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BitOperator {
    And,
    Or,
    /// An exclusive or (D7 of `numeric-tower`): `xor`, and `inv()` with all bits set.
    Xor,
    ShiftLeft,
    /// A logical shift: zeros come in from the left (`ushr`).
    ShiftRight,
    /// An arithmetic shift: copies of the sign bit come in from the left (`shr`).
    ShiftRightArithmetic,
}

impl BitOperator {
    /// The operator as the dump prints it.
    pub fn as_str(self) -> &'static str {
        match self {
            BitOperator::And => "&",
            BitOperator::Or => "|",
            BitOperator::ShiftLeft => "<<",
            BitOperator::ShiftRight => ">>>",
            BitOperator::Xor => "^",
            BitOperator::ShiftRightArithmetic => ">>",
        }
    }
}

/// How a closure value takes one captured binding (D5 of `shared-function-values`).
#[derive(Debug, Clone, PartialEq)]
pub enum Capture {
    /// The place of a binding the closure borrows, shared or mutably as the borrow checker
    /// infers.
    Borrowed(Place),
    /// A move, copy, or share of a binding the closure owns.
    Owned(Operand),
}

impl Capture {
    /// The captured binding's place.
    pub fn place(&self) -> Option<&Place> {
        match self {
            Capture::Borrowed(place) => Some(place),
            Capture::Owned(Operand::Copy(place, _) | Operand::Move(place, _)) => Some(place),
            Capture::Owned(Operand::Constant(_)) => None,
        }
    }

    /// Whether the closure owns the captured value.
    pub fn is_owned(&self) -> bool {
        matches!(self, Capture::Owned(_))
    }
}

/// A part of an [`Rvalue::Template`].
#[derive(Debug, Clone, PartialEq)]
pub enum TemplatePart {
    /// Constant text.
    Text(String),
    /// A value inserted as its text: a `&String`, or a scalar.
    Value(Operand),
}

impl Rvalue {
    /// The value parts of a template rvalue, in order; none for any other rvalue.
    pub fn template_operands(&self) -> impl Iterator<Item = &Operand> {
        let parts: &[TemplatePart] = match self {
            Rvalue::Template(parts) => parts,
            _ => &[],
        };
        parts.iter().filter_map(|part| match part {
            TemplatePart::Value(operand) => Some(operand),
            TemplatePart::Text(_) => None,
        })
    }
}

/// What an aggregate builds, with the type arguments of a generic struct or enum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AggregateKind {
    Struct {
        id: NominalId,
        arguments: Vec<Type>,
    },
    Variant {
        enum_id: NominalId,
        index: usize,
        arguments: Vec<Type>,
    },
}

impl AggregateKind {
    /// The aggregate of the non-generic struct `id`.
    pub fn plain_struct(id: NominalId) -> Self {
        AggregateKind::Struct {
            id,
            arguments: Vec::new(),
        }
    }

    /// The type of the value the aggregate builds.
    pub fn ty(&self) -> Type {
        match self {
            AggregateKind::Struct { id, arguments } => Type::Struct {
                id: id.clone(),
                arguments: arguments.clone(),
            },
            AggregateKind::Variant {
                enum_id, arguments, ..
            } => Type::Enum {
                id: enum_id.clone(),
                arguments: arguments.clone(),
            },
        }
    }
}

/// What a call calls (D10).
#[derive(Debug, Clone, PartialEq)]
pub enum Callee {
    /// A top-level function or extension, of the file or of a direct import.
    Function(DeclarationPath),
    /// An `external fun` of the bundled library, called directly by the C symbol equal to its
    /// name (D5 of `standard-library`). It is never generic and never an extension.
    External(DeclarationPath),
    /// A function the compiler provides.
    Builtin(BuiltinFunction),
    /// A function-typed value, read in place, with the span of the source that names it.
    Value(Place, Span),
    /// The generator of the default value of declared parameter `parameter` (named `name`) of
    /// `function` (D11).
    Default {
        function: DeclarationPath,
        parameter: usize,
        name: String,
    },
    /// An operation of the composition protocol, a call of a compose runtime entry point (D19
    /// of `compose-transform`). Only in composed MIR.
    Composer(ComposerOperation),
    /// A member found in the receiver's tables (D9 of `interfaces-and-inheritance`): its first
    /// argument is the receiver, an object or a word.
    Dispatched(Box<prism_typed_tree::Dispatch>),
}

/// A group key: its 64-bit hash, and what it is the key of, for dumps (D5 of
/// `compose-transform`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GroupKey {
    pub hash: u64,
    /// `body main::Counter`, `if 0 then`, `key 0`.
    pub label: String,
}

/// An operation of the composition protocol (D19 of `compose-transform`). The composer is the
/// first operand of every operation of a pass; `keepable` and `duplicate` take a function
/// value instead.
#[derive(Debug, Clone, PartialEq)]
pub enum ComposerOperation {
    /// `(composer)`: starts the restart group of a skippable body.
    StartRestartGroup { key: GroupKey },
    /// `(composer)`: starts a replaceable group.
    StartGroup { key: GroupKey },
    /// `(composer, data key)`: starts the movable group of a `key` call.
    StartMovableGroup { key: GroupKey },
    /// `(composer)`: ends a replaceable or movable group.
    EndGroup,
    /// `(composer, restart function moved)`: ends a restart group, which keeps the function.
    EndRestartGroup,
    /// `(composer) -> Bool`: whether the innermost restart group may skip its body.
    Skipping,
    /// `(composer)`: keeps the rest of the innermost group as it is.
    SkipToGroupEnd,
    /// `(composer, value moved) -> Bool`: compares the value with the slot at the cursor,
    /// storing it when it differs.
    Changed(Type),
    /// `(composer, value moved)`: stores the value in the slot at the cursor; the slot's type
    /// as written, as [`TerminatorKind::Remembered`]'s.
    SetSlot(Type),
    /// `(composer, value moved, passed bits) -> Int`: keeps an argument of a skippable body in
    /// the slot at the cursor by the change bits its caller passed: compared when uncertain,
    /// stored when different, read past when same or static (stored when missing). Gives the
    /// bits the body now knows, plus 4 when the value changed (D8 of `compose-transform`). A
    /// reference, `&T` or `(&T)?`, is kept as its address and compared by it (D8 of
    /// `composable-arguments-outlive`).
    Keep(Type),
    /// `(composer) -> T`: during a restart, the value kept in slot `index` of the scope's
    /// group, copied out.
    KeptParameter { index: u32, ty: Type },
    /// `(composer, value moved) -> &T`: keeps a value a call is given in the slot at the cursor
    /// of the group open at the call, giving its address there, which never changes while it
    /// is kept (D10 of `composable-arguments-outlive`): an equal `Copy` value or closure keeps
    /// the old one, and the new value is dropped; any other value is stored in new storage, the
    /// old one released at the end of the pass.
    KeepValue(Type),
    /// `(composer, &Rc<T>)`: keeps a share of the `Rc` in the slot at the cursor of the group
    /// open at the call: the same share again keeps the slot as it is, another one is counted
    /// and stored, the old one released at the end of the pass (D3 of
    /// `composable-arguments-outlive`).
    KeepShare(Type),
    /// `(composer)`: before a `remember` calculation that runs, opens the window whose state
    /// cells belong to the slot the result is stored in (D11 of `state-handles`).
    BeginRemember,
    /// `(composer)`: after the result's slot is written, closes the window and attaches its
    /// cells to that slot.
    EndRemember,
}

impl ComposerOperation {
    /// The operation's name in dumps.
    pub fn name(&self) -> &'static str {
        match self {
            ComposerOperation::StartRestartGroup { .. } => "start_restart_group",
            ComposerOperation::StartGroup { .. } => "start_group",
            ComposerOperation::StartMovableGroup { .. } => "start_movable_group",
            ComposerOperation::EndGroup => "end_group",
            ComposerOperation::EndRestartGroup => "end_restart_group",
            ComposerOperation::Skipping => "skipping",
            ComposerOperation::SkipToGroupEnd => "skip_to_group_end",
            ComposerOperation::Changed(_) => "changed",
            ComposerOperation::SetSlot(_) => "set_slot",
            ComposerOperation::Keep(_) => "keep",
            ComposerOperation::KeptParameter { .. } => "kept_parameter",
            ComposerOperation::KeepValue(_) => "keep_value",
            ComposerOperation::KeepShare(_) => "keep_share",
            ComposerOperation::BeginRemember => "begin_remember",
            ComposerOperation::EndRemember => "end_remember",
        }
    }

    /// The slot type the operation names, if any.
    pub fn slot_type(&self) -> Option<&Type> {
        match self {
            ComposerOperation::Changed(ty)
            | ComposerOperation::SetSlot(ty)
            | ComposerOperation::Keep(ty)
            | ComposerOperation::KeptParameter { ty, .. }
            | ComposerOperation::KeepValue(ty)
            | ComposerOperation::KeepShare(ty) => Some(ty),
            _ => None,
        }
    }
}

impl Callee {
    /// Whether the call's first operand is a receiver: exactly for a call of an extension,
    /// whose declaration path names its receiver type, and of the built-in members: `clone`,
    /// `length` and `get` (a string's character), which take a shared receiver borrow (D3 of
    /// `borrowck-elision`), `toString`, which takes the receiver copied out, and `unbox`, which
    /// takes the box moved, and the list members, which borrow the list as their mode says (D16
    /// of `collections`). The arguments of `print`, `println`, `Heap` and `varargList` are not
    /// receivers. A function value is never an extension, since an extension cannot be named as
    /// a value.
    pub fn has_receiver(&self) -> bool {
        match self {
            Callee::Function(path) => path.receiver.is_some(),
            Callee::Dispatched(_) => true,
            Callee::Builtin(builtin) => builtin.has_receiver(),
            Callee::External(_)
            | Callee::Value(..)
            | Callee::Default { .. }
            | Callee::Composer(_) => false,
        }
    }

    /// Whether the call's first operand is a context argument, before the receiver: for a call
    /// of an extension with a context parameter (D9 of `receiver-lambdas`). A plain function's
    /// context is an ordinary input borrow.
    pub fn has_context(&self) -> bool {
        matches!(self, Callee::Function(path) if path.context.is_some())
    }
}

/// Why a borrow exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorrowOrigin {
    /// Written `&e` or `&mut e`.
    Written,
    /// Implied by a reference parameter, or a reborrow of an optional mutable borrow (D12).
    Argument,
    /// Implied by an extension's receiver mode, taken after the other arguments.
    Receiver,
    /// Made by a nullable conversion (`&(T?)` read as `(&T)?`).
    Conversion,
    /// An operand of an operator over a type that is not `Copy`, which reads it in place
    /// (D14): `==`, `!=` or string concatenation, or a `String` part of a string template (D10
    /// of `string-templates`); or the pinned target of a compound assignment whose value may
    /// re-point it (D5 of `compound-assignment`).
    Operator,
    /// An input of a default value's generator, or the slot it may fill (D11).
    Default,
    /// A pattern binding of a borrowed subject's part (D16 of `payload-patterns`).
    Pattern,
    /// The subject of a guarded pattern that takes it apart, held while the guard runs so that
    /// the guard cannot assign, move or mutably borrow what the branch then takes apart (D9 of
    /// `payload-patterns`).
    Guard,
    /// The borrow of the list a `for` loop iterates, and the borrows of its elements the loop
    /// variable takes (D16 of `collections`).
    Iteration,
}

impl From<prism_typed_tree::BorrowOrigin> for BorrowOrigin {
    fn from(origin: prism_typed_tree::BorrowOrigin) -> Self {
        match origin {
            prism_typed_tree::BorrowOrigin::Written => BorrowOrigin::Written,
            prism_typed_tree::BorrowOrigin::Argument => BorrowOrigin::Argument,
            prism_typed_tree::BorrowOrigin::Receiver => BorrowOrigin::Receiver,
            prism_typed_tree::BorrowOrigin::Conversion => BorrowOrigin::Conversion,
            prism_typed_tree::BorrowOrigin::Iteration => BorrowOrigin::Iteration,
        }
    }
}

impl BorrowOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            BorrowOrigin::Written => "written",
            BorrowOrigin::Argument => "argument",
            BorrowOrigin::Receiver => "receiver",
            BorrowOrigin::Conversion => "conversion",
            BorrowOrigin::Iteration => "iteration",
            BorrowOrigin::Operator => "operator",
            BorrowOrigin::Default => "default",
            BorrowOrigin::Pattern => "pattern",
            BorrowOrigin::Guard => "guard",
        }
    }
}
