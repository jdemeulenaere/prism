//! Which arguments of composables outlive them, and how (D1 to D6 and D12 of
//! `composable-arguments-outlive`).
//!
//! Whatever is passed to a composable outlives it: the callee may keep, capture and pass on its
//! reference parameters. The caller guarantees it at each reference argument, by where the
//! argument comes from, recorded on the call as the argument's keep kind:
//!
//! - a **durable** place, passed as a plain pointer: its root is a value `remember` lends, a
//!   top-level value, a shared-reference parameter of the enclosing composable or composable
//!   lambda, or a local a composition's content captures, and each step from it is a `val`
//!   field, a dereference, an element of a list or the contents of a box (D2);
//! - a place reached through an `Rc` after its last step that is not durable: the group open at
//!   the call keeps a share of that `Rc` (D3);
//! - a temporary or a whole owned local of the caller, moved into the composition (D4);
//! - anything else is `E4037` (D5).
//!
//! A closure written in a composable body for a function-reference parameter of any callee is
//! a temporary the composition keeps too (D12, Rule A), and a keeper given by value to a
//! composable holds only durable borrows (D12, Rule B).
//!
//! One walk of the body records a durability per local where it is declared (one test of its
//! initializer) and classifies each argument by one walk of its place's steps: linear in the
//! body. The closures the composition keeps take their captures by the same durability
//! (`captures`, D7).

use crate::error::TypeError;
use prism_ast::Span;
use prism_typed_tree::{
    Argument, ArgumentKeep, Body, BuiltinFunction, Callee, ExpressionId, ExpressionKind,
    ForIteration, LocalId, Pattern, StatementId, StatementKind, Type, TypeTable,
};
use prism_typed_tree::{BindingMode, DeclarationPath};
use std::collections::{HashMap, HashSet};

/// Where a local's value comes from, for the places it roots (D2).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Origin {
    /// A reference local whose referent is durable, or an owned local a composition's content
    /// captures, inside that content.
    Durable,
    /// An owned keeper local (a `Modifier`) whose borrows are durable: what it holds outlives
    /// the composable, but the local itself is in the frame, so a composable given it by
    /// reference is given a value moved into the composition, not a pointer to it.
    HoldsDurable,
    /// Not durable, with the step that is not.
    NotDurable(Step),
}

/// A step of a place that is not durable, which `E4037` labels.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Step {
    pub span: Span,
    pub kind: StepKind,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum StepKind {
    /// A `var` field, which any reference may replace.
    VariableField(String),
    /// A borrow a call returns.
    CallResult(String),
    /// A local of the composable, whose frame ends with its call.
    OwnedLocal(String),
    /// A local of an enclosing composable, which a composable lambda borrows.
    Capture(String),
    /// A `&mut` reference, used during the call only.
    MutableReference(String),
    /// A `var` local, which may be assigned another value.
    VariableLocal(String),
    /// A temporary of the statement.
    Temporary,
    /// Anything else the analysis does not follow.
    Other,
}

impl Step {
    fn new(span: Span, kind: StepKind) -> Self {
        Step { span, kind }
    }

    /// The label of `E4037`.
    pub(crate) fn label(&self) -> String {
        match &self.kind {
            StepKind::VariableField(name) => {
                format!(
                    "'{}' is a 'var' field, which any reference may replace",
                    name
                )
            }
            StepKind::CallResult(name) => format!("this is a borrow returned by '{}'", name),
            StepKind::OwnedLocal(name) => format!(
                "'{}' is a local of this composable, which ends with its call",
                name
            ),
            StepKind::Capture(name) => format!(
                "'{}' is a local of the enclosing composable, which this lambda only borrows",
                name
            ),
            StepKind::MutableReference(name) => format!(
                "'{}' is a mutable reference, used during the call only",
                name
            ),
            StepKind::VariableLocal(name) => {
                format!("'{}' is a 'var', which may be assigned another value", name)
            }
            StepKind::Temporary => "this is a temporary of the statement".to_string(),
            StepKind::Other => "the composition cannot keep this place".to_string(),
        }
    }

    /// The help of `E4037`, naming the fixes that apply (D5): `clone` is the argument as
    /// written when a clone of it would do (its type is `Clone` and it is an argument, not a
    /// capture or a keeper's borrow), empty when its text is unknown.
    pub(crate) fn help(&self, clone: Option<&str>) -> String {
        let clone = clone.map(|text| match text {
            "" => "a clone".to_string(),
            text => format!("a clone ('{}.clone()')", text.trim_start_matches('*')),
        });
        match (&self.kind, clone) {
            (StepKind::CallResult(_), Some(clone)) => format!(
                "share the items in an 'Rc' (as in 'List<Rc<T>>'), pass the object that holds it and read the part in the composable, or pass {}, which the composition keeps",
                clone
            ),
            (StepKind::CallResult(_), None) => "share the items in an 'Rc' (as in 'List<Rc<T>>'), or pass the object that holds it and read the part in the composable".to_string(),
            (StepKind::Other, Some(clone)) => format!(
                "pass the object that holds it and read the part in the composable, or pass {}, which the composition keeps",
                clone
            ),
            (StepKind::Other, None) => {
                "pass the object that holds it and read the part in the composable".to_string()
            }
            // A model's `var` field shown by a composable: writing it would not redraw, so the
            // field Compose code would write is a state, named first.
            (StepKind::VariableField(name), Some(clone)) => format!(
                "make '{}' a 'val' field holding a 'MutableState', whose writes redraw what reads it, or pass {}, which the composition keeps, or 'remember' the value",
                name, clone
            ),
            (StepKind::VariableField(name), None) => format!(
                "make '{}' a 'val' field holding a 'MutableState', whose writes redraw what reads it, or 'remember' the value, or share it in an 'Rc'",
                name
            ),
            (_, Some(clone)) => format!(
                "pass {}, which the composition keeps, or 'remember' the value, or share it in an 'Rc'",
                clone
            ),
            (_, None) => "'remember' the value, or share it in an 'Rc'".to_string(),
        }
    }
}

/// The help of `E4037` for a keeper given to a composable that holds a borrow that is not
/// durable (D12, Rule B).
pub(crate) const KEEPER_HELP: &str = "write the callback in the call that makes the value, where the composition keeps it, or take it as a function reference parameter ('onClick: &() -> Unit')";

/// How an argument outlives the composable it is given to.
#[derive(Debug, Clone, PartialEq)]
enum Outlives {
    Durable,
    Share(ExpressionId),
    Moved,
    Rejected(Step),
}

/// The durability of a body's locals, which the closures the composition keeps capture by
/// (D7).
pub(crate) struct Durability {
    pub origins: Vec<Origin>,
    /// The closures given by value to a function annotated `@DrivesComposition`: the content
    /// a composition owns (D13).
    pub content: HashSet<ExpressionId>,
}

impl Durability {
    /// Whether `local`'s origin is durable.
    pub(crate) fn is_durable(&self, local: LocalId) -> bool {
        matches!(self.origins.get(local.0 as usize), Some(Origin::Durable))
    }

    /// Whether the closure `id` is the content of a composition.
    pub(crate) fn is_content(&self, id: ExpressionId) -> bool {
        self.content.contains(&id)
    }

    /// Whether the borrows `local` holds are durable: a durable local, or a keeper local whose
    /// borrows are (D12, Rule B).
    pub(crate) fn holds_durable(&self, local: LocalId) -> bool {
        matches!(
            self.origins.get(local.0 as usize),
            Some(Origin::Durable | Origin::HoldsDurable)
        )
    }

    /// Why `local` is not durable, when it is not.
    pub(crate) fn reason(&self, local: LocalId) -> Option<&Step> {
        match self.origins.get(local.0 as usize) {
            Some(Origin::NotDurable(step)) => Some(step),
            _ => None,
        }
    }
}

/// One closure context of the walk: the body or a closure.
#[derive(Clone, Copy)]
struct Context {
    id: u32,
    composable: bool,
}

struct Walk<'a> {
    body: &'a Body,
    types: &'a TypeTable,
    drives: &'a HashSet<DeclarationPath>,
    /// The getters annotated `@ObservableRead`, whose results are durable roots (D13 of
    /// `library-state`).
    observable: &'a HashSet<DeclarationPath>,
    origins: Vec<Origin>,
    /// The context each local is declared in.
    declared_in: Vec<u32>,
    contexts: Vec<Context>,
    next_context: u32,
    /// The keeps of each call that keeps some of its arguments.
    keeps: Vec<(ExpressionId, Vec<Option<ArgumentKeep>>)>,
    /// The index in `keeps` of each call recorded there, for the calls an argument is made of.
    kept_calls: HashMap<ExpressionId, usize>,
    /// The content closures of compositions.
    content: HashSet<ExpressionId>,
    /// The locals each content closure captures, durable inside it only (D13).
    content_captures: HashMap<ExpressionId, Vec<LocalId>>,
    /// The borrows of whole owned locals moved into the composition, with the local's node.
    moved: Vec<(ExpressionId, ExpressionId)>,
    errors: Vec<TypeError>,
}

/// Decides how each argument of `body`'s composable calls outlives its callee, recording the
/// keep kinds on the calls and moving whole owned locals into temporaries, and gives the
/// durability of its locals and the `E4037` errors. `composable` says whether the body is a
/// composable function's; `drives` names the functions annotated `@DrivesComposition`, whose
/// content closures capture durable roots, and `observable` the getters annotated
/// `@ObservableRead`, whose results are durable roots.
pub(crate) fn decide_durability(
    body: &mut Body,
    types: &TypeTable,
    composable: bool,
    drives: &HashSet<DeclarationPath>,
    observable: &HashSet<DeclarationPath>,
) -> (Durability, Vec<TypeError>) {
    let (origins, content, keeps, moved, errors) = {
        let mut walk = Walk {
            body,
            types,
            drives,
            observable,
            origins: body
                .locals
                .iter()
                .map(|(_, local)| {
                    Origin::NotDurable(Step::new(
                        local.span,
                        StepKind::OwnedLocal(local.name.clone()),
                    ))
                })
                .collect(),
            declared_in: vec![0; body.locals.len()],
            contexts: vec![Context { id: 0, composable }],
            next_context: 1,
            keeps: Vec::new(),
            kept_calls: HashMap::new(),
            content: HashSet::new(),
            content_captures: HashMap::new(),
            moved: Vec::new(),
            errors: Vec::new(),
        };
        walk.mark_content_captures();
        for &parameter in &body.parameters {
            walk.declare_parameter(parameter, composable);
        }
        if let Some(value) = body.value {
            walk.expression(value);
        }
        (
            walk.origins,
            walk.content,
            walk.keeps,
            walk.moved,
            walk.errors,
        )
    };
    for (call, call_keeps) in keeps {
        if let ExpressionKind::Call(call) = &mut body.expressions[call].kind {
            call.keeps = call_keeps;
        }
    }
    // A whole owned local given to a composable is moved into the argument's temporary (D4).
    for (borrow, local) in moved {
        let ty = body.expressions[local].ty.clone();
        let span = body.expressions[local].span;
        let kind = if ty.is_shared_value() {
            ExpressionKind::Share { place: local }
        } else if types.is_copy(&ty) {
            ExpressionKind::Copy { place: local }
        } else {
            ExpressionKind::Move { place: local }
        };
        let value = body.expressions.alloc(prism_typed_tree::Expression {
            kind,
            ty: ty.clone(),
            span,
        });
        let temporary = body.expressions.alloc(prism_typed_tree::Expression {
            kind: ExpressionKind::Temporary { value },
            ty,
            span,
        });
        if let ExpressionKind::Borrow { place, .. } = &mut body.expressions[borrow].kind {
            *place = temporary;
        }
    }
    (Durability { origins, content }, errors)
}

/// Whether `ty` is a reference, shared or mutable, or a nullable of one.
fn is_reference(ty: &Type) -> bool {
    match ty {
        Type::Reference { .. } => true,
        Type::Nullable(inner) => is_reference(inner),
        _ => false,
    }
}

/// Whether `ty` is a shared reference, or a nullable of one.
fn is_shared_reference(ty: &Type) -> bool {
    match ty {
        Type::Reference { mutable, .. } => !mutable,
        Type::Nullable(inner) => is_shared_reference(inner),
        _ => false,
    }
}

/// Whether `ty` is a shared reference to a function type, or a nullable of one.
fn is_function_reference(ty: &Type) -> bool {
    match ty {
        Type::Reference {
            mutable: false,
            inner,
        } => matches!(**inner, Type::Fn { .. }),
        Type::Nullable(inner) => is_function_reference(inner),
        _ => false,
    }
}

/// The name a call's callee goes by in diagnostics.
fn callee_name(callee: &Callee) -> String {
    match callee {
        Callee::Function(path) | Callee::External(path) => path.name.clone(),
        Callee::Dispatched(dispatch) => dispatch.member.name.clone(),
        Callee::Builtin(builtin) => builtin.name().to_string(),
        Callee::Value(_) => "the composable lambda".to_string(),
    }
}

impl Walk<'_> {
    fn kind(&self, id: ExpressionId) -> &ExpressionKind {
        &self.body.expressions[id].kind
    }

    fn ty(&self, id: ExpressionId) -> &Type {
        &self.body.expressions[id].ty
    }

    fn span(&self, id: ExpressionId) -> Span {
        self.body.expressions[id].span
    }

    fn context(&self) -> Context {
        *self.contexts.last().expect("the body's context")
    }

    fn local_name(&self, local: LocalId) -> String {
        self.body.locals[local].name.clone()
    }

    /// Records the captures of every closure given by value to a function annotated
    /// `@DrivesComposition`, which are durable inside that closure: a composition owns its
    /// content, and holds what the content borrows while it is used (references, "Captures of a
    /// Composition's Content Are Durable"). Outside the content they keep their own origin, so
    /// a composable that starts a composition from a handler still moves its own locals.
    fn mark_content_captures(&mut self) {
        let body = self.body;
        for (_, expression) in body.expressions.iter() {
            let ExpressionKind::Call(call) = &expression.kind else {
                continue;
            };
            let Callee::Function(path) = &call.callee else {
                continue;
            };
            if !self.drives.contains(path) {
                continue;
            }
            for (index, argument) in call.arguments.iter().enumerate() {
                let Argument::Written(value) = argument else {
                    continue;
                };
                if !call
                    .parameter_type(index)
                    .is_some_and(|ty| matches!(ty, Type::Fn { .. }))
                {
                    continue;
                }
                let mut value = *value;
                loop {
                    match &body.expressions[value].kind {
                        ExpressionKind::Coerce { value: inner, .. }
                        | ExpressionKind::SmartCast { place: inner }
                        | ExpressionKind::Move { place: inner }
                        | ExpressionKind::Share { place: inner } => value = *inner,
                        ExpressionKind::Closure { captures, .. } => {
                            self.content_captures.insert(
                                value,
                                captures.iter().map(|capture| capture.local).collect(),
                            );
                            self.content.insert(value);
                            break;
                        }
                        _ => break,
                    }
                }
            }
        }
    }

    /// Declares a parameter of the body or of a closure in the current context: a shared
    /// reference, or a keeper by value, of a composable is durable (D1, D12).
    fn declare_parameter(&mut self, local: LocalId, composable: bool) {
        self.declared_in[local.0 as usize] = self.context().id;
        let declaration = &self.body.locals[local];
        let origin = match &declaration.ty {
            Type::Reference { mutable: true, .. } => Origin::NotDurable(Step::new(
                declaration.span,
                StepKind::MutableReference(declaration.name.clone()),
            )),
            ty if composable && is_shared_reference(ty) => Origin::Durable,
            ty if composable && ty.contains_keeper(self.types) => Origin::HoldsDurable,
            _ => return,
        };
        self.origins[local.0 as usize] = origin;
    }

    /// Declares a `val` or `var` local initialized by `initializer`.
    fn declare_let(&mut self, local: LocalId, initializer: ExpressionId) {
        self.declared_in[local.0 as usize] = self.context().id;
        let declaration = &self.body.locals[local];
        let (name, span, mutable) = (
            declaration.name.clone(),
            declaration.span,
            declaration.mutable,
        );
        let ty = declaration.ty.clone();
        let origin = if is_reference(&ty) {
            if mutable {
                Origin::NotDurable(Step::new(span, StepKind::VariableLocal(name)))
            } else {
                match self.value_origin(initializer) {
                    Ok(()) => Origin::Durable,
                    Err(step) => Origin::NotDurable(step),
                }
            }
        } else if ty.contains_keeper(self.types) {
            if mutable {
                Origin::NotDurable(Step::new(span, StepKind::VariableLocal(name)))
            } else {
                match self.held(initializer) {
                    Ok(()) => Origin::HoldsDurable,
                    Err(step) => Origin::NotDurable(step),
                }
            }
        } else {
            return;
        };
        self.origins[local.0 as usize] = origin;
    }

    /// Declares the bindings of `pattern`, matched against the place `subject`: a binding by
    /// reference of a durable place is durable.
    fn declare_pattern(&mut self, pattern: &Pattern, subject: Option<ExpressionId>) {
        let durable = subject.map(|subject| self.place(subject, false));
        for (local, mode) in pattern.bindings() {
            self.declared_in[local.0 as usize] = self.context().id;
            if mode != BindingMode::SharedBorrow {
                continue;
            }
            let origin = match &durable {
                Some(Outlives::Durable) => Origin::Durable,
                Some(Outlives::Rejected(step)) => Origin::NotDurable(step.clone()),
                _ => Origin::NotDurable(Step::new(self.body.locals[local].span, StepKind::Other)),
            };
            self.origins[local.0 as usize] = origin;
        }
    }

    /// Whether the reference value `id` points at a durable place: `Ok`, or the step that is
    /// not durable.
    fn value_origin(&self, id: ExpressionId) -> Result<(), Step> {
        match self.kind(id) {
            ExpressionKind::Coerce { value, .. } | ExpressionKind::Temporary { value } => {
                self.value_origin(*value)
            }
            ExpressionKind::Copy { place }
            | ExpressionKind::Move { place }
            | ExpressionKind::Share { place } => self.value_origin(*place),
            // A narrowed optional reference points where the nullable holding it does.
            ExpressionKind::SmartCast { place } => self.value_origin(*place),
            ExpressionKind::Literal(prism_ast::Literal::Null)
            | ExpressionKind::TopLevelValue(_) => Ok(()),
            ExpressionKind::Local(local) => match &self.origins[local.0 as usize] {
                Origin::Durable => Ok(()),
                Origin::HoldsDurable => Err(Step::new(
                    self.span(id),
                    StepKind::OwnedLocal(self.local_name(*local)),
                )),
                Origin::NotDurable(step) => Err(step.clone()),
            },
            ExpressionKind::Borrow { place, .. } => match self.place(*place, false) {
                Outlives::Durable => Ok(()),
                Outlives::Rejected(step) => Err(step),
                Outlives::Share(_) | Outlives::Moved => {
                    Err(Step::new(self.span(*place), StepKind::Temporary))
                }
            },
            ExpressionKind::Call(call) => match &call.callee {
                Callee::Builtin(BuiltinFunction::Remember) => Ok(()),
                // A getter annotated `@ObservableRead` lends a value that stays valid until the
                // compositions that read it have recomposed, whatever its receiver (D13 of
                // `library-state`).
                Callee::Function(path) if self.observable.contains(path) => Ok(()),
                callee => Err(Step::new(
                    self.span(id),
                    StepKind::CallResult(callee_name(callee)),
                )),
            },
            ExpressionKind::SafeNavigation { chain, .. } => self.value_origin(*chain),
            ExpressionKind::If {
                then_branch,
                else_branch,
                ..
            } => {
                self.value_origin(*then_branch)?;
                match else_branch {
                    Some(branch) => self.value_origin(*branch),
                    None => Ok(()),
                }
            }
            ExpressionKind::When { branches, .. } => {
                for branch in branches {
                    self.value_origin(branch.body)?;
                }
                Ok(())
            }
            ExpressionKind::Try { body, catches, .. } => {
                self.value_origin(*body)?;
                for clause in catches {
                    self.value_origin(clause.body)?;
                }
                Ok(())
            }
            ExpressionKind::Block { tail, .. } => match tail {
                Some(tail) => self.value_origin(*tail),
                None => Ok(()),
            },
            ExpressionKind::Elvis { nullable, fallback } => {
                self.value_origin(*nullable)?;
                self.value_origin(*fallback)
            }
            ExpressionKind::Return { .. }
            | ExpressionKind::Throw { .. }
            | ExpressionKind::Break { .. }
            | ExpressionKind::Continue { .. }
            | ExpressionKind::Error { .. } => Ok(()),
            _ => Err(Step::new(self.span(id), StepKind::Other)),
        }
    }

    /// How the argument `id`, of a reference type, outlives the composable it is given to.
    fn argument(&self, id: ExpressionId) -> Outlives {
        match self.kind(id) {
            ExpressionKind::Coerce { value, .. } => self.argument(*value),
            ExpressionKind::Borrow { place, .. } => self.place(*place, true),
            ExpressionKind::SafeNavigation { chain, .. } => self.argument(*chain),
            ExpressionKind::Error { .. } => Outlives::Durable,
            _ => match self.value_origin(id) {
                Ok(()) => Outlives::Durable,
                Err(step) => Outlives::Rejected(step),
            },
        }
    }

    /// How the place `id` outlives a composable it is lent to: durable, through a share, moved
    /// when `whole` and it is a temporary or a whole owned local of the current context, or
    /// rejected. A place that holds a class value is never rejected and never moved from:
    /// when it is not durable, the composition keeps another reference to the object (D22 of
    /// `classes`), a share moved into it.
    fn place(&self, id: ExpressionId, whole: bool) -> Outlives {
        let outlives = self.place_of(id, whole);
        if whole && self.ty(id).is_shared_value() && !matches!(outlives, Outlives::Durable) {
            return Outlives::Moved;
        }
        outlives
    }

    fn place_of(&self, id: ExpressionId, whole: bool) -> Outlives {
        if whole {
            match self.kind(id) {
                ExpressionKind::Temporary { .. } => return Outlives::Moved,
                ExpressionKind::Local(local) if !matches!(self.ty(id), Type::Reference { .. }) => {
                    if self.origins[local.0 as usize] == Origin::Durable {
                        return Outlives::Durable;
                    }
                    if self.declared_in[local.0 as usize] == self.context().id {
                        return Outlives::Moved;
                    }
                    return Outlives::Rejected(Step::new(
                        self.span(id),
                        StepKind::Capture(self.local_name(*local)),
                    ));
                }
                _ => {}
            }
        }
        // The steps from `id` inwards, then the root's durability.
        let mut steps: Vec<(Option<Step>, Option<ExpressionId>)> = Vec::new();
        let mut current = id;
        let root: Option<Step> = loop {
            match self.kind(current) {
                ExpressionKind::Field { base, index, name } => {
                    let variable = match self.ty(*base) {
                        Type::Struct { id: nominal, .. } => self
                            .types
                            .struct_fields(nominal)
                            .and_then(|fields| fields.get(*index))
                            .is_some_and(|(_, variable, _)| *variable),
                        _ => false,
                    };
                    let step = variable.then(|| {
                        Step::new(self.span(current), StepKind::VariableField(name.clone()))
                    });
                    steps.push((step, None));
                    current = *base;
                }
                ExpressionKind::NonNullPayload { nullable } => {
                    steps.push((None, None));
                    current = *nullable;
                }
                // A narrowed place is the payload of its nullable, a step like a payload's
                // (D10 of `smart-casts`).
                ExpressionKind::SmartCast { place } => {
                    steps.push((None, None));
                    current = *place;
                }
                // The value of a property stored in checked form is the payload of its
                // storage (D13 of `classes`).
                ExpressionKind::PropertyPayload { storage, .. } => {
                    steps.push((None, None));
                    current = *storage;
                }
                ExpressionKind::Deref { pointer } => match self.ty(*pointer) {
                    Type::Heap(_) => {
                        steps.push((None, None));
                        current = *pointer;
                    }
                    // An object is reached like the contents of a share (D4 of `classes`).
                    Type::Rc(_) | Type::Class { .. } => {
                        steps.push((None, Some(*pointer)));
                        current = *pointer;
                    }
                    _ => break self.value_origin(*pointer).err(),
                },
                ExpressionKind::Local(local) => {
                    break match &self.origins[local.0 as usize] {
                        Origin::Durable => None,
                        Origin::HoldsDurable | Origin::NotDurable(_) => Some(Step::new(
                            self.span(current),
                            if self.declared_in[local.0 as usize] == self.context().id {
                                StepKind::OwnedLocal(self.local_name(*local))
                            } else {
                                StepKind::Capture(self.local_name(*local))
                            },
                        )),
                    }
                }
                ExpressionKind::TopLevelValue(_) | ExpressionKind::Error { .. } => break None,
                ExpressionKind::Temporary { .. } => {
                    break Some(Step::new(self.span(current), StepKind::Temporary))
                }
                _ => break Some(Step::new(self.span(current), StepKind::Other)),
            }
        };
        // From the root outwards: the last step that is not durable, and the first share after
        // it.
        let mut last = root;
        let mut share = None;
        for (step, rc) in steps.into_iter().rev() {
            if let Some(step) = step {
                last = Some(step);
                share = None;
                continue;
            }
            if share.is_none() && last.is_some() {
                share = rc;
            }
        }
        match (last, share) {
            (None, _) => Outlives::Durable,
            (Some(_), Some(at)) => Outlives::Share(at),
            (Some(step), None) => Outlives::Rejected(step),
        }
    }

    /// Whether every borrow the keeper value `id` holds is durable (D12, Rule B): `Ok`, or the
    /// step that is not.
    fn held(&self, id: ExpressionId) -> Result<(), Step> {
        match self.kind(id) {
            ExpressionKind::Coerce { value, .. } | ExpressionKind::Temporary { value } => {
                self.held(*value)
            }
            ExpressionKind::Copy { place }
            | ExpressionKind::Move { place }
            | ExpressionKind::Share { place }
            | ExpressionKind::SmartCast { place } => self.held(*place),
            ExpressionKind::Local(local) => match &self.origins[local.0 as usize] {
                Origin::Durable | Origin::HoldsDurable => Ok(()),
                Origin::NotDurable(step) => Err(step.clone()),
            },
            ExpressionKind::Call(call) => {
                if !self.ty(id).contains_keeper(self.types) {
                    return Ok(());
                }
                // An argument the composition keeps, decided when the call was walked, holds no
                // borrow of the statement.
                // A function value called for a keeper may give it what it borrows.
                if let Callee::Value(callee) = call.callee {
                    self.held_function(callee)?;
                }
                let kept = self.kept_calls.get(&id).map(|&at| &self.keeps[at].1);
                for (index, argument) in call.arguments.iter().enumerate() {
                    if kept.is_some_and(|kept| kept.get(index).is_some_and(Option::is_some)) {
                        continue;
                    }
                    let Some(parameter) = call.parameter_type(index) else {
                        continue;
                    };
                    let Argument::Written(value) = argument else {
                        if is_reference(&parameter) {
                            return Err(Step::new(self.span(id), StepKind::Temporary));
                        }
                        continue;
                    };
                    if let Some(referent) = self.keeper_referent(*value, &parameter) {
                        // A keeper given by reference passes on the borrows it holds, not a
                        // borrow of itself.
                        self.held(referent)?;
                    } else if is_reference(&parameter) {
                        match self.argument(*value) {
                            Outlives::Durable => {}
                            Outlives::Rejected(step) => return Err(step),
                            Outlives::Share(_) | Outlives::Moved => {
                                return Err(self.lent_step(*value))
                            }
                        }
                    } else if parameter.contains_keeper(self.types) {
                        self.held(*value)?;
                    } else if parameter.is_function_value() {
                        self.held_function(*value)?;
                    }
                }
                Ok(())
            }
            ExpressionKind::If {
                then_branch,
                else_branch,
                ..
            } => {
                self.held(*then_branch)?;
                match else_branch {
                    Some(branch) => self.held(*branch),
                    None => Ok(()),
                }
            }
            ExpressionKind::When { branches, .. } => {
                for branch in branches {
                    self.held(branch.body)?;
                }
                Ok(())
            }
            ExpressionKind::Try { body, catches, .. } => {
                self.held(*body)?;
                for clause in catches {
                    self.held(clause.body)?;
                }
                Ok(())
            }
            ExpressionKind::Block {
                tail: Some(tail), ..
            } => self.held(*tail),
            ExpressionKind::Elvis { nullable, fallback } => {
                self.held(*nullable)?;
                self.held(*fallback)
            }
            _ => Ok(()),
        }
    }

    /// The keeper the argument `id` borrows for `parameter`, a reference to a keeper that is not
    /// a function type (`&Modifier`).
    /// The step a keeper's borrow of the argument `id` is not durable at, when the argument is
    /// lent for the call only: a local of the composable, or a temporary of the statement.
    fn lent_step(&self, id: ExpressionId) -> Step {
        let mut current = id;
        loop {
            match self.kind(current) {
                ExpressionKind::Coerce { value, .. } => current = *value,
                ExpressionKind::Borrow { place, .. } | ExpressionKind::SmartCast { place } => {
                    current = *place
                }
                ExpressionKind::Local(local) => {
                    return Step::new(
                        self.span(current),
                        StepKind::OwnedLocal(self.local_name(*local)),
                    )
                }
                _ => return Step::new(self.span(id), StepKind::Temporary),
            }
        }
    }

    /// Whether what the function value `id` borrows is durable, for a keeper it may give it to:
    /// a closure's captures, or the function value's own origin.
    fn held_function(&self, id: ExpressionId) -> Result<(), Step> {
        match self.kind(id) {
            ExpressionKind::Coerce { value, .. } | ExpressionKind::Temporary { value } => {
                self.held_function(*value)
            }
            ExpressionKind::Copy { place }
            | ExpressionKind::Move { place }
            | ExpressionKind::Share { place }
            | ExpressionKind::SmartCast { place } => self.held_function(*place),
            ExpressionKind::Closure { captures, .. } => {
                for capture in captures {
                    if let Origin::NotDurable(_) = &self.origins[capture.local.0 as usize] {
                        let name = self.local_name(capture.local);
                        let kind =
                            if self.declared_in[capture.local.0 as usize] == self.context().id {
                                StepKind::OwnedLocal(name)
                            } else {
                                StepKind::Capture(name)
                            };
                        return Err(Step::new(capture.span, kind));
                    }
                }
                Ok(())
            }
            ExpressionKind::FunctionReference(_) | ExpressionKind::VariantConstructor { .. } => {
                Ok(())
            }
            // A function reference with a durable referent: a closure the composition keeps,
            // whose captures outlive it (D7).
            ExpressionKind::Deref { pointer } => self.value_origin(*pointer),
            ExpressionKind::Local(local) => match &self.origins[local.0 as usize] {
                Origin::Durable | Origin::HoldsDurable => Ok(()),
                Origin::NotDurable(step) => Err(step.clone()),
            },
            _ if is_reference(self.ty(id)) => self.value_origin(id),
            _ => Err(Step::new(self.span(id), StepKind::Other)),
        }
    }

    fn keeper_referent(&self, id: ExpressionId, parameter: &Type) -> Option<ExpressionId> {
        let mut parameter = parameter;
        while let Type::Nullable(inner) = parameter {
            parameter = inner;
        }
        let Type::Reference { inner, .. } = parameter else {
            return None;
        };
        if matches!(**inner, Type::Fn { .. }) || !inner.contains_keeper(self.types) {
            return None;
        }
        let mut id = id;
        loop {
            match self.kind(id) {
                ExpressionKind::Coerce { value, .. } => id = *value,
                ExpressionKind::Borrow { place, .. } => return Some(*place),
                _ => return None,
            }
        }
    }

    /// Whether `id`, an argument for a function-reference parameter, is a closure, function
    /// name or variant constructor written there, borrowed from its temporary (D12, Rule A).
    fn is_written_function(&self, id: ExpressionId) -> bool {
        match self.kind(id) {
            ExpressionKind::Coerce { value, .. } => self.is_written_function(*value),
            ExpressionKind::Borrow { place, .. } => match self.kind(*place) {
                ExpressionKind::Temporary { value } => {
                    let mut value = *value;
                    loop {
                        match self.kind(value) {
                            ExpressionKind::Coerce { value: inner, .. } => value = *inner,
                            ExpressionKind::Closure { .. }
                            | ExpressionKind::FunctionReference(_)
                            | ExpressionKind::VariantConstructor { .. } => return true,
                            _ => return false,
                        }
                    }
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// The text of the argument `id`, a borrow of a path of locals and fields, for help.
    fn text(&self, id: ExpressionId) -> Option<String> {
        match self.kind(id) {
            ExpressionKind::Coerce { value, .. }
            | ExpressionKind::Borrow { place: value, .. }
            | ExpressionKind::Copy { place: value }
            | ExpressionKind::Move { place: value }
            | ExpressionKind::Share { place: value }
            | ExpressionKind::SmartCast { place: value }
            | ExpressionKind::Deref { pointer: value } => self.text(*value),
            ExpressionKind::Local(local) => Some(self.local_name(*local)),
            ExpressionKind::Field { base, name, .. } => {
                Some(format!("{}.{}", self.text(*base)?, name))
            }
            _ => None,
        }
    }

    /// Records how the arguments of the call `id` outlive it.
    fn call(&mut self, id: ExpressionId, call: &prism_typed_tree::Call) {
        let in_composable = self.context().composable;
        let composable_call = call.is_compose && !matches!(call.callee, Callee::Builtin(_));
        if !composable_call && !in_composable {
            return;
        }
        let mut keeps = vec![None; call.arguments.len()];
        let mut any = false;
        for (index, argument) in call.arguments.iter().enumerate() {
            let Some(parameter) = call.parameter_type(index) else {
                continue;
            };
            let Argument::Written(value) = argument else {
                // The default of a reference parameter is a temporary of the call (D4).
                if composable_call && is_shared_reference(&parameter) {
                    keeps[index] = Some(ArgumentKeep::Moved);
                    any = true;
                }
                continue;
            };
            let value = *value;
            if composable_call && is_shared_reference(&parameter) {
                // A reference to a place that holds a class value is never rejected: when the
                // place is not durable, the composition keeps another reference to the
                // object read through it (D22 of `classes`).
                let outlives = match self.argument(value) {
                    Outlives::Rejected(_)
                        if matches!(
                            self.ty(value),
                            Type::Reference { inner, .. } if inner.is_shared_value()
                        ) =>
                    {
                        Outlives::Moved
                    }
                    outlives => outlives,
                };
                let keep = match outlives {
                    Outlives::Durable => ArgumentKeep::Durable,
                    Outlives::Share(at) => ArgumentKeep::Share { at },
                    Outlives::Moved => {
                        // A keeper moved into the composition holds only durable borrows (D12,
                        // Rule B), as one given by value does.
                        if let Some(referent) = self.keeper_referent(value, &parameter) {
                            if let Err(step) = self.held(referent) {
                                let name = call
                                    .parameters
                                    .get(index)
                                    .and_then(|(name, _)| name.clone())
                                    .unwrap_or_else(|| format!("parameter {}", index + 1));
                                self.reject(
                                    format!("the argument for '{}'", name),
                                    format!("the composable '{}'", callee_name(&call.callee)),
                                    step,
                                    KEEPER_HELP.to_string(),
                                    self.span(value),
                                );
                            }
                        }
                        // A class value is not moved from its place: the composition is
                        // given another reference (D22 of `classes`).
                        let shared = matches!(
                            self.ty(value),
                            Type::Reference { inner, .. } if inner.is_shared_value()
                        );
                        if !shared {
                            self.record_moved_local(value);
                        }
                        ArgumentKeep::Moved
                    }
                    Outlives::Rejected(step) => {
                        let name = call
                            .parameters
                            .get(index)
                            .and_then(|(name, _)| name.clone())
                            .unwrap_or_else(|| format!("parameter {}", index + 1));
                        // A clone is suggested only for an argument whose type has one.
                        let clone = match self.ty(value) {
                            Type::Reference { inner, .. }
                                if !matches!(**inner, Type::Fn { .. })
                                    && self.types.is_clone(inner) =>
                            {
                                Some(self.text(value).unwrap_or_default())
                            }
                            _ => None,
                        };
                        let help = step.help(clone.as_deref());
                        self.reject(
                            format!("the argument for '{}'", name),
                            format!("the composable '{}'", callee_name(&call.callee)),
                            step,
                            help,
                            self.span(value),
                        );
                        ArgumentKeep::Durable
                    }
                };
                keeps[index] = Some(keep);
                any = true;
            } else if composable_call
                && !matches!(parameter, Type::Reference { .. })
                && parameter.contains_keeper(self.types)
            {
                // A keeper given to a composable holds durable borrows only (D12, Rule B).
                if let Err(step) = self.held(value) {
                    let name = call
                        .parameters
                        .get(index)
                        .and_then(|(name, _)| name.clone())
                        .unwrap_or_else(|| format!("parameter {}", index + 1));
                    self.reject(
                        format!("the argument for '{}'", name),
                        format!("the composable '{}'", callee_name(&call.callee)),
                        step,
                        KEEPER_HELP.to_string(),
                        self.span(value),
                    );
                }
            } else if in_composable
                && is_function_reference(&parameter)
                && call
                    .parameters
                    .get(index)
                    .is_some_and(|(_, declared)| is_function_reference(declared))
                && self.is_written_function(value)
            {
                // A closure written in a composable body for a function reference is a
                // temporary the composition keeps (D12, Rule A).
                keeps[index] = Some(ArgumentKeep::Moved);
                any = true;
            }
        }
        if any {
            self.kept_calls.insert(id, self.keeps.len());
            self.keeps.push((id, keeps));
        }
    }

    /// Records the argument `value` for moving when it is the borrow of a whole owned local.
    fn record_moved_local(&mut self, value: ExpressionId) {
        let mut value = value;
        loop {
            match self.kind(value) {
                ExpressionKind::Coerce { value: inner, .. } => value = *inner,
                ExpressionKind::Borrow { place, .. } => {
                    if matches!(self.kind(*place), ExpressionKind::Local(_)) {
                        self.moved.push((value, *place));
                    }
                    return;
                }
                _ => return,
            }
        }
    }

    fn reject(&mut self, what: String, owner: String, step: Step, help: String, span: Span) {
        self.errors
            .push(TypeError::ArgumentDoesNotOutliveComposable {
                what,
                owner,
                label: step.label(),
                label_span: step.span,
                help,
                span,
            });
    }

    fn expression(&mut self, id: ExpressionId) {
        let body = self.body;
        match &body.expressions[id].kind {
            ExpressionKind::Closure {
                parameters,
                body: closure_body,
                is_compose,
                ..
            } => {
                let context = Context {
                    id: self.next_context,
                    composable: *is_compose,
                };
                self.next_context += 1;
                self.contexts.push(context);
                // What a composition's content captures is durable inside the content only:
                // the composition holds those borrows, not the code around it.
                let saved: Vec<(LocalId, Origin)> = self
                    .content_captures
                    .get(&id)
                    .map(|locals| {
                        locals
                            .iter()
                            .map(|&local| {
                                let saved = std::mem::replace(
                                    &mut self.origins[local.0 as usize],
                                    Origin::Durable,
                                );
                                (local, saved)
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                for &parameter in parameters {
                    self.declare_parameter(parameter, *is_compose);
                }
                self.expression(*closure_body);
                for (local, origin) in saved {
                    self.origins[local.0 as usize] = origin;
                }
                self.contexts.pop();
            }
            ExpressionKind::Call(call) => {
                if let Callee::Value(callee) = call.callee {
                    self.expression(callee);
                }
                for argument in &call.arguments {
                    if let Argument::Written(value) = argument {
                        self.expression(*value);
                    }
                }
                self.call(id, call);
            }
            ExpressionKind::When {
                subject, branches, ..
            } => {
                if let Some(subject) = subject {
                    self.expression(*subject);
                }
                for branch in branches {
                    for pattern in &branch.patterns {
                        self.declare_pattern(pattern, *subject);
                        let mut children = Vec::new();
                        pattern.expressions(&mut children);
                        for child in children {
                            self.expression(child);
                        }
                    }
                    if let Some(guard) = branch.guard {
                        self.expression(guard);
                    }
                    self.expression(branch.body);
                }
            }
            ExpressionKind::Try {
                body: try_body,
                catches,
                finally,
            } => {
                self.expression(*try_body);
                for clause in catches {
                    self.declared_in[clause.local.0 as usize] = self.context().id;
                    self.expression(clause.body);
                }
                if let Some(finally) = finally {
                    self.expression(*finally);
                }
            }
            kind => {
                let mut statements = Vec::new();
                for child in kind.children(&mut statements) {
                    self.expression(child);
                }
                for statement in statements {
                    self.statement(statement);
                }
            }
        }
    }

    fn statement(&mut self, id: StatementId) {
        let body = self.body;
        match &body.statements[id].kind {
            StatementKind::Let { local, initializer } => {
                self.expression(*initializer);
                self.declare_let(*local, *initializer);
            }
            StatementKind::For {
                variable,
                iterable,
                iteration,
                body: loop_body,
            } => {
                self.expression(*iterable);
                // Kotlin's protocol holds the iterable and its iterator in locals of the loop
                // (D6 of `kotlin-collections`), declared as `val`s of their values.
                if let ForIteration::Protocol(protocol) = iteration {
                    self.declare_let(protocol.collection, *iterable);
                    self.expression(protocol.iterator_call);
                    self.declare_let(protocol.iterator, protocol.iterator_call);
                    self.expression(protocol.has_next);
                    self.expression(protocol.next);
                    // The index form's word, an `Any?` the MIR writes, then reads as the
                    // variable.
                    if let Some(array_list) = &protocol.array_list {
                        self.declare_let(array_list.word, array_list.element);
                        self.expression(array_list.element);
                    }
                }
                self.declared_in[variable.0 as usize] = self.context().id;
                if matches!(self.body.locals[*variable].ty, Type::Reference { .. }) {
                    // A cursor loop binds what `next` returns (D11 of `operator-conventions`):
                    // a borrow a call returns, such as an element of a state list, which changes
                    // in place.
                    let kind = match iteration {
                        ForIteration::Cursor { .. } => StepKind::CallResult("next".to_string()),
                        _ => StepKind::Other,
                    };
                    self.origins[variable.0 as usize] =
                        Origin::NotDurable(Step::new(self.span(*iterable), kind));
                }
                self.expression(*loop_body);
            }
            StatementKind::Destructure { pattern, value } => {
                self.expression(*value);
                self.declare_pattern(pattern, Some(*value));
            }
            kind => {
                for child in kind.children() {
                    self.expression(child);
                }
            }
        }
    }
}
