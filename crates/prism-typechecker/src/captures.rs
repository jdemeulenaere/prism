//! Deciding which captures a closure owns (D1, D2 and D5 of `escaping-closures`).
//!
//! After a body is checked, one walk of its typed tree builds a *flow graph* whose nodes are the
//! body's local bindings and closure literals:
//!
//! - a node read at an *owning position* (returned, stored in a field, payload or box, written
//!   through a reference, assigned to a captured variable, passed for an `escaping` or generic
//!   parameter, the result of a function, closure or default value) is a *root*;
//! - a node at the top of the initializer of, or of a value assigned to, a binding `b` has a
//!   *source edge* to `b`, reaching through `if`, `when`, block results, `?:` and coercions;
//! - a closure has a *capture edge* to each binding it captures.
//!
//! A node is *escaping* when it reaches a root backwards along source edges, or is captured by
//! an escaping closure; an escaping closure owns every capture. A closure that is not escaping
//! owns each capture whose declaring block does not enclose every binding the closure may be
//! stored in, found over the strongly connected components of the source edges. A binding owned
//! that way becomes a root for one more search. Every step is linear in the body: one walk, one
//! component search, two graph searches, and a sort of the roots by position.
//!
//! The pass also reports `CannotCaptureByValue` (`E4028`) for a capture by value of a `var`, or
//! of a non-`Copy` binding the closure's builder does not own, and records such a capture as
//! borrowed.
//!
//! A closure whose owning roots are all arguments the composition keeps is *kept* (D7 and D12
//! of `composable-arguments-outlive`): the roots of that kind are searched after the others, so
//! the nodes the second search marks escape only through them. A kept closure takes each path
//! it captures by the first rule that applies: a `Copy` path of `val` fields is copied, the
//! longest durable prefix of a path whose binding is durable is a pointer, a path through an
//! `Rc` takes a share of the first one, an owned `val` local of the closure's author is moved
//! in; a `var` is `E4028` and anything else `E4037`. One more walk of each captured path's
//! steps.

use crate::durability::{Durability, Step, StepKind};
use crate::error::{CaptureRefusal, TypeError};
use prism_ast::Span;
use prism_typed_tree::{
    Argument, ArgumentKeep, BindingMode, Body, Callee, Capture, CaptureMode, CaptureProjection,
    CoercionKind, ExpressionId, ExpressionKind, ForIteration, LocalId, LocalKind, OwnershipReason,
    OwnershipReasonKind, Pattern, StatementId, StatementKind, Type, TypeTable, Widening,
    WideningReason,
};
use std::collections::{HashMap, HashSet};

/// What a body's value is, which names why a closure it returns owns its captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BodyKind {
    Function,
    TopLevelValue,
}

/// A node of the flow graph: locals first, then closures.
type Node = usize;

const NONE: u32 = u32::MAX;

struct ClosureInfo<'a> {
    expression: ExpressionId,
    /// The innermost closure enclosing this one, by index.
    parent: Option<usize>,
    /// Whether the closure is written in a default value, outside any other closure.
    in_default: bool,
    /// The bindings the closure captures, each once, in order of first use.
    captures: &'a [Capture],
}

struct Graph<'a> {
    body: &'a Body,
    types: &'a TypeTable,
    local_count: usize,
    /// The closure index of each closure expression, `NONE` for other expressions.
    closure_of: Vec<u32>,
    closures: Vec<ClosureInfo<'a>>,
    closure_stack: Vec<usize>,
    in_default: bool,
    /// Closure expressions written directly as the argument of an inline parameter
    /// (`shared-function-values` D5): the only closures that borrow their captures.
    borrowing_closures: HashSet<ExpressionId>,
    /// Closure expressions written directly to a function-typed property of a class `this`,
    /// mapped to that `this` binding (`shared-function-values` D11 / D-024): any non-borrowing,
    /// non-kept closure among these that captures that `this` by share becomes a part closure
    /// with `this` at capture index 0.
    part_closures: HashMap<ExpressionId, LocalId>,
    /// Source edges: (source, binding, the store's span), recorded only when `durability` is
    /// present (for legacy kept closures until Group 5/7 remove `CaptureMode::Pointer`).
    edges: Vec<(Node, LocalId, Span)>,
    /// Legacy kept-by-composition roots, recorded only when `durability` is present.
    roots: Vec<(Node, OwnershipReason)>,
    /// Ordinary (non-composition-kept) escaping roots, recorded only when `durability` is present:
    /// any closure/local reachable from here is treated as an ordinary owning closure even if it
    /// also flows into a composition-kept position (`store.cb = f; SideEffect(f)`).
    ordinary_roots: Vec<(Node, OwnershipReason)>,
    /// A buffer for [`Graph::tops`].
    scratch: Vec<(Node, Span)>,
    /// The bindings each closure writes, assigning them or a field of them or borrowing them
    /// mutably, itself or in a nested closure: (closure index, binding).
    writes: HashSet<(usize, LocalId)>,
    /// All local bindings assigned anywhere after declaration (in the enclosing body or in any
    /// closure), excluding mutations of properties of an object the binding refers to (D6 of
    /// `shared-function-values`).
    written_locals: HashSet<LocalId>,
    /// The closure each local is declared in, by index, `NONE` outside closures: a closure
    /// captures exactly the bindings it uses that are declared outside it.
    declared_in: Vec<u32>,
    /// Per local, its position among the captures of the closure being decided, `NONE`
    /// otherwise.
    position: Vec<u32>,
    /// Per local, the closure and the index in its `paths` of its last recorded whole use,
    /// which later whole uses in the same closure only update.
    whole_use: Vec<(u32, u32)>,
    /// The paths each closure's own body reads of the bindings it captures, in walk order, by
    /// closure index (D5 of `path-captures`).
    paths: Vec<Vec<PathEntry>>,
    /// A buffer for the nodes of a place chain.
    chain: Vec<ExpressionId>,
    /// The durability of the body's locals, which kept closures capture by (D7 of
    /// `composable-arguments-outlive`); `None` when nothing in the body is kept.
    durability: Option<&'a Durability>,
}

/// A captured path, as recorded or as decided (D1 to D3 of `path-captures`).
#[derive(Clone)]
struct PathEntry {
    local: LocalId,
    projections: Vec<CaptureProjection>,
    /// The first use of the path or of a path it covers.
    span: Span,
    /// The node the path ends at, whose type is the path's; `None` for a whole binding.
    node: Option<ExpressionId>,
    /// Whether the path dereferences a `&mut` reference.
    mutable_reference: bool,
    /// Whether the path reads a `var` field, which any reference may write (D7 of
    /// `mutable-fields-through-references`).
    variable_field: bool,
    /// For a path that stops before a guarded field reached through a shared reference, the
    /// path the use reads, up to that field (D7 of `mutable-fields-through-references`): what
    /// an owning closure would have to copy.
    cut: Option<Vec<CaptureProjection>>,
    /// For a whole binding a nested closure owns, the path it was widened from.
    widened: Option<Widening>,
    /// The path to the first `Rc` the use reads through, of which an owning closure takes a
    /// share (D4 of `shared-references`), when the use reads through one.
    share: Option<Vec<CaptureProjection>>,
    /// How the closure takes the path, once decided.
    mode: CaptureMode,
    /// For a kept closure, that the path can be taken only with its whole binding.
    needs_whole: bool,
}

/// Decides the captures of every closure of `body`, recording each capture's mode and each
/// owning closure's reason in the body, and returns the `E4028` and `E4037` errors. The checker
/// calls it only for bodies with closures; `durability` is the body's when it has one.
pub(crate) fn decide_captures(
    body: &mut Body,
    types: &TypeTable,
    kind: BodyKind,
    durability: Option<&Durability>,
) -> Vec<TypeError> {
    let (decisions, cells) = {
        let mut graph = Graph::new(body, types, durability);
        graph.walk_body(kind);
        graph.decide()
    };
    for local in cells {
        body.locals[local].is_cell = true;
    }
    let mut errors = Vec::new();
    for decision in decisions {
        errors.extend(decision.errors);
        if let ExpressionKind::Closure {
            is_borrowing,
            is_part,
            captures,
            ownership_reason,
            ..
        } = &mut body.expressions[decision.expression].kind
        {
            *is_borrowing = decision.is_borrowing;
            *is_part = decision.is_part;
            *captures = decision.captures;
            *ownership_reason = decision.reason;
        }
    }
    errors
}

struct Decision {
    expression: ExpressionId,
    is_borrowing: bool,
    is_part: bool,
    captures: Vec<Capture>,
    reason: Option<OwnershipReason>,
    errors: Vec<TypeError>,
}

fn reason(span: Span, kind: OwnershipReasonKind) -> OwnershipReason {
    OwnershipReason { span, kind }
}

impl<'a> Graph<'a> {
    fn new(body: &'a Body, types: &'a TypeTable, durability: Option<&'a Durability>) -> Self {
        let local_count = body.locals.len();
        Self {
            body,
            types,
            local_count,
            closure_of: vec![NONE; body.expressions.len()],
            closures: Vec::new(),
            closure_stack: Vec::new(),
            in_default: false,
            borrowing_closures: HashSet::new(),
            part_closures: HashMap::new(),
            edges: Vec::new(),
            roots: Vec::new(),
            ordinary_roots: Vec::new(),
            scratch: Vec::new(),
            writes: HashSet::new(),
            written_locals: HashSet::new(),
            declared_in: vec![NONE; local_count],
            position: vec![NONE; local_count],
            whole_use: vec![(NONE, NONE); local_count],
            paths: Vec::new(),
            chain: Vec::new(),
            durability,
        }
    }

    /// Records, for the innermost closure being walked, the path that the place chain topped by
    /// `id`, a field or dereference, reads (D1 and D5 of `path-captures`), when the chain bottoms
    /// at a binding the closure captures, and returns whether it did; the chain's interior holds
    /// nothing else to walk.
    fn record_chain(&mut self, id: ExpressionId) -> bool {
        let Some(&closure) = self.closure_stack.last() else {
            return false;
        };
        let body = self.body;
        let mut chain = std::mem::take(&mut self.chain);
        chain.clear();
        let mut current = id;
        let local = loop {
            match &body.expressions[current].kind {
                ExpressionKind::Field { base, .. } => {
                    chain.push(current);
                    current = *base;
                }
                ExpressionKind::Deref { pointer } => {
                    chain.push(current);
                    current = *pointer;
                }
                ExpressionKind::Local(local) if self.captures(closure, *local) => {
                    break Some(*local)
                }
                _ => break None,
            }
        };
        let Some(local) = local else {
            self.chain = chain;
            return false;
        };
        let binding = &body.locals[local];
        let mut entry = PathEntry {
            local,
            projections: Vec::with_capacity(chain.len()),
            span: body.expressions[current].span,
            node: None,
            mutable_reference: false,
            variable_field: false,
            cut: None,
            widened: None,
            share: None,
            mode: CaptureMode::Borrowed,
            needs_whole: false,
        };
        let mut through_shared_reference = false;
        // In a composable lambda, a path stops at the first `Rc` it reads through: a composable
        // call given a part of its contents keeps a share of that `Rc`, which the lambda must
        // reach (D3 of `composable-arguments-outlive`). The paths of closures nested in it
        // reach the lambda's capture as any nested path does.
        let stops_at_shares = matches!(
            body.expressions[self.closures[closure].expression].kind,
            ExpressionKind::Closure {
                is_compose: true,
                ..
            }
        );
        // A borrowing closure accessing a function-typed property of a class stops before the
        // class dereference so it captures `&obj` rather than `&(*obj).prop`: writing or dropping
        // the property inside the borrowing closure needs the holder reference `obj` for part
        // closures (D11 of `shared-function-values`).
        let reaches_function_property = chain.iter().any(|&node| {
            matches!(body.expressions[node].kind, ExpressionKind::Field { .. })
                && body.expressions[node].ty.is_function_value()
        });
        for &node in chain.iter().rev() {
            let projection = match &body.expressions[node].kind {
                ExpressionKind::Deref { pointer } => match &body.expressions[*pointer].ty {
                    Type::Heap(_) => CaptureProjection::Deref,
                    Type::Rc(_) | Type::Class { .. } if stops_at_shares => {
                        if entry.share.is_none() && !entry.variable_field {
                            entry.share = Some(entry.projections.clone());
                        }
                        break;
                    }
                    Type::Class { .. } if reaches_function_property => {
                        if entry.share.is_none() && !entry.variable_field {
                            entry.share = Some(entry.projections.clone());
                        }
                        break;
                    }
                    // A share's contents are read like a shared reference's referent; an owning
                    // closure takes a share of the first `Rc` on the path (D4 of
                    // `shared-references`).
                    // A share past a `var` field is not taken: the field may be re-pointed
                    // after the closure is built, which a share of its old value would not see,
                    // while a Kotlin lambda reads the field when it runs. An object of a
                    // class is shared the same way (D4 of `classes`).
                    Type::Rc(_) | Type::Class { .. } => {
                        if entry.share.is_none() && !entry.variable_field {
                            entry.share = Some(entry.projections.clone());
                        }
                        through_shared_reference = true;
                        CaptureProjection::Deref
                    }
                    // Only the binding's own first dereference, of a `val` reference: any other
                    // reference may be re-pointed while the closure lives (D1).
                    Type::Reference { mutable, .. }
                        if entry.projections.is_empty() && !binding.mutable =>
                    {
                        through_shared_reference = !*mutable;
                        entry.mutable_reference = *mutable;
                        CaptureProjection::Deref
                    }
                    _ => break,
                },
                ExpressionKind::Field { base, index, .. } => {
                    let Type::Struct { id: nominal, .. } = &body.expressions[*base].ty else {
                        break;
                    };
                    // A guarded field reached through a shared reference is read each time the
                    // closure runs, taking its access then, as a Kotlin lambda reads a property
                    // when it runs (D7 of `mutable-fields-through-references`).
                    if through_shared_reference && self.types.is_guarded_field(nominal, *index) {
                        let mut cut = entry.projections.clone();
                        cut.push(CaptureProjection::Field(*index));
                        entry.cut = Some(cut);
                        break;
                    }
                    // A `var` field may be written through any path, so a copy of it made where
                    // the closure is built could be stale (D7 of
                    // `mutable-fields-through-references`).
                    let variable = self
                        .types
                        .struct_fields(nominal)
                        .and_then(|fields| fields.get(*index))
                        .is_some_and(|(_, variable, _)| *variable);
                    entry.variable_field |= variable;
                    CaptureProjection::Field(*index)
                }
                _ => unreachable!("a place chain holds fields and dereferences"),
            };
            entry.projections.push(projection);
            entry.span = body.expressions[node].span;
            entry.node = Some(node);
        }
        self.paths[closure].push(entry);
        self.chain = chain;
        true
    }

    /// Records the innermost closure being walked as reading the whole binding `local`.
    fn record_whole(&mut self, local: LocalId, span: Span) {
        let Some(&closure) = self.closure_stack.last() else {
            return;
        };
        if !self.captures(closure, local) {
            return;
        }
        let (owner, last) = self.whole_use[local.0 as usize];
        if owner == closure as u32 {
            if let Some(entry) = self.paths[closure].get_mut(last as usize) {
                if span.start < entry.span.start {
                    entry.span = span;
                }
                return;
            }
        }
        let paths = &mut self.paths[closure];
        self.whole_use[local.0 as usize] = (closure as u32, paths.len() as u32);
        paths.push(PathEntry::whole(local, span));
    }

    /// Whether closure `closure` captures `local`, which it uses: whether `local` is declared
    /// outside it.
    fn captures(&self, closure: usize, local: LocalId) -> bool {
        self.declared_in
            .get(local.0 as usize)
            .is_some_and(|&declared| declared != closure as u32)
    }

    // --- Recording

    /// Records that the closures being walked write the binding at the root of `place`, when
    /// it is a binding or a field path of one.
    fn written(&mut self, place: ExpressionId) {
        let mut current = place;
        let local = loop {
            match &self.body.expressions[current].kind {
                ExpressionKind::Local(local) => break *local,
                ExpressionKind::Field { base, .. } => {
                    // Writing a property of a class/interface/`Rc` object mutates the object, not
                    // the binding holding the reference.
                    let base_ty = &self.body.expressions[*base].ty;
                    if base_ty.is_object_type() || matches!(base_ty, Type::Rc(_)) {
                        return;
                    }
                    current = *base;
                }
                // A compound assignment of a narrowed binding writes the binding.
                ExpressionKind::SmartCast { place: narrowed }
                | ExpressionKind::PropertyPayload {
                    storage: narrowed, ..
                }
                | ExpressionKind::NonNullPayload { nullable: narrowed } => current = *narrowed,
                _ => return,
            }
        };
        self.written_locals.insert(local);
        for &closure in &self.closure_stack {
            self.writes.insert((closure, local));
        }
    }

    /// Whether `local` is a `var` binding assigned anywhere after its declaration.
    fn is_written_var(&self, local: LocalId) -> bool {
        self.body.locals[local].mutable && self.written_locals.contains(&local)
    }

    /// Whether a written `var` of type `ty` can live in a shared 24-byte cell (D6 of
    /// `shared-function-values`): its type has a word form and can be copied or shared out of
    /// the cell without moving.
    fn can_be_cell(&self, ty: &Type) -> bool {
        !ty.contains_reference()
            && self.types.has_word_form(ty)
            && (self.types.is_copy(ty) || ty.is_shared_value())
    }

    /// Unwraps only a temporary or harmless nullable/subtype coercion wrapping a lambda written
    /// directly as an argument of an inline parameter (`shared-function-values` D5).
    fn direct_inline_closure(&self, mut id: ExpressionId) -> ExpressionId {
        loop {
            match &self.body.expressions[id].kind {
                ExpressionKind::Temporary { value } => id = *value,
                ExpressionKind::Coerce {
                    value,
                    kind: CoercionKind::WrapNullable | CoercionKind::Subtype,
                } => id = *value,
                _ => return id,
            }
        }
    }

    /// If `id` names the current class or user-interface `this` binding (peeling harmless
    /// coercions, shares, moves, copies, borrows, smart casts, and temporaries), returns its
    /// local id. Excludes `/prism/core/comparable::Comparable`, which scalars implement as
    /// narrow immediates rather than heap class objects.
    fn this_owner_local(&self, mut id: ExpressionId) -> Option<LocalId> {
        loop {
            match &self.body.expressions[id].kind {
                ExpressionKind::Temporary { value }
                | ExpressionKind::Move { place: value }
                | ExpressionKind::Copy { place: value }
                | ExpressionKind::Share { place: value }
                | ExpressionKind::SmartCast { place: value }
                | ExpressionKind::Borrow { place: value, .. } => id = *value,
                ExpressionKind::Coerce {
                    value,
                    kind: CoercionKind::Upcast | CoercionKind::Subtype | CoercionKind::Box,
                } => id = *value,
                ExpressionKind::Local(local) => {
                    let decl = &self.body.locals[*local];
                    let is_heap_owner = match &decl.ty {
                        Type::Class { .. } => true,
                        Type::Interface { id, .. } => {
                            !(id.module == "prism/core/comparable" && id.name == "Comparable")
                        }
                        _ => false,
                    };
                    return (decl.name == "this" && !decl.mutable && is_heap_owner)
                        .then_some(*local);
                }
                _ => return None,
            }
        }
    }

    /// Whether `setter_name` (`<prop>#set`) on `receiver` targets a delegated property (`by`,
    /// D2 of `property-delegation`), which stores its hidden delegate in `<prop>#delegate`
    /// rather than storing the property value directly on `this`.
    fn is_delegated_property(&self, receiver: LocalId, setter_name: &str) -> bool {
        let Some(prop_name) = setter_name.strip_suffix(prism_ast::decl::SETTER_SUFFIX) else {
            return false;
        };
        let Type::Class { id, .. } = &self.body.locals[receiver].ty else {
            return false;
        };
        let delegate_field = crate::checker::delegation::delegate_field_name(prop_name);
        for class in std::iter::once(id).chain(self.types.superclass_chain(id).iter()) {
            if let Some(fields) = self.types.struct_fields(class) {
                for (name, _, _) in fields {
                    if name == prop_name {
                        return false;
                    }
                    if name == &delegate_field {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// If `target` is a direct function-typed property of a class `this` (`(*this).p`),
    /// returns `this`'s local id (D11 of `shared-function-values`).
    fn this_function_property_owner(&self, target: ExpressionId) -> Option<LocalId> {
        if !self.body.expressions[target].ty.is_function_value() {
            return None;
        }
        let ExpressionKind::Field { base, .. } = &self.body.expressions[target].kind else {
            return None;
        };
        let ExpressionKind::Deref { pointer } = &self.body.expressions[*base].kind else {
            return None;
        };
        if !matches!(self.body.expressions[*pointer].ty, Type::Class { .. }) {
            return None;
        }
        self.this_owner_local(*pointer)
    }

    /// Records any lambda written directly as the value of `id` (through temporaries, nullable
    /// or subtype coercions, conditionals, `try`/`catch`, and block tails) as a candidate part
    /// closure of `owner`.
    fn record_part_closures(&mut self, id: ExpressionId, owner: LocalId) {
        match &self.body.expressions[id].kind {
            ExpressionKind::Closure { .. } => {
                self.part_closures.insert(id, owner);
            }
            ExpressionKind::Temporary { value }
            | ExpressionKind::Coerce {
                value,
                kind: CoercionKind::WrapNullable | CoercionKind::Subtype,
            } => self.record_part_closures(*value, owner),
            ExpressionKind::If {
                then_branch,
                else_branch,
                ..
            } => {
                let (then_branch, else_branch) = (*then_branch, *else_branch);
                self.record_part_closures(then_branch, owner);
                if let Some(else_branch) = else_branch {
                    self.record_part_closures(else_branch, owner);
                }
            }
            ExpressionKind::When { branches, .. } => {
                let bodies: Vec<ExpressionId> = branches.iter().map(|b| b.body).collect();
                for body in bodies {
                    self.record_part_closures(body, owner);
                }
            }
            ExpressionKind::Try { body, catches, .. } => {
                let body = *body;
                let catch_bodies: Vec<ExpressionId> = catches.iter().map(|c| c.body).collect();
                self.record_part_closures(body, owner);
                for catch_body in catch_bodies {
                    self.record_part_closures(catch_body, owner);
                }
            }
            ExpressionKind::Elvis { nullable, fallback } => {
                let (nullable, fallback) = (*nullable, *fallback);
                self.record_part_closures(nullable, owner);
                self.record_part_closures(fallback, owner);
            }
            ExpressionKind::Block {
                tail: Some(tail), ..
            } => {
                let tail = *tail;
                self.record_part_closures(tail, owner);
            }
            _ => {}
        }
    }

    fn declare(&mut self, local: LocalId) {
        let closure = self
            .closure_stack
            .last()
            .map_or(NONE, |&closure| closure as u32);
        if let Some(slot) = self.declared_in.get_mut(local.0 as usize) {
            *slot = closure;
        }
    }

    fn closure_node(&mut self, expression: ExpressionId) -> Node {
        let index = self.closure_of[expression.0 as usize];
        let index = if index == NONE {
            let body = self.body;
            let ExpressionKind::Closure { captures, .. } = &body.expressions[expression].kind
            else {
                unreachable!("a closure node")
            };
            let index = self.closures.len();
            // The checker records each captured binding once, whole.
            debug_assert!(captures.iter().all(|c| c.projections.is_empty()));
            self.paths.push(Vec::new());
            self.closures.push(ClosureInfo {
                expression,
                parent: self.closure_stack.last().copied(),
                in_default: self.in_default && self.closure_stack.is_empty(),
                captures: captures.as_slice(),
            });
            self.closure_of[expression.0 as usize] = index as u32;
            index
        } else {
            index as usize
        };
        self.local_count + index
    }

    /// Whether a binding may hold a closure, so that it takes part in the graph.
    fn holds_function(&self, local: LocalId) -> bool {
        self.body.locals[local].ty.is_function_value()
    }

    /// The nodes whose value `id` may be: the closure literals and bindings read at its top,
    /// through branches, block results, `?:` and coercions, with the span of each.
    fn tops(&mut self, id: ExpressionId, out: &mut Vec<(Node, Span)>) {
        let body = self.body;
        let expression = &body.expressions[id];
        match &expression.kind {
            ExpressionKind::Closure { .. } => {
                let span = expression.span;
                let node = self.closure_node(id);
                out.push((node, span));
            }
            ExpressionKind::Local(local) => {
                if self.holds_function(*local) {
                    out.push((local.0 as usize, expression.span));
                }
            }
            ExpressionKind::Move { place }
            | ExpressionKind::Copy { place }
            | ExpressionKind::Share { place } => {
                // A narrowed binding holds the function value its nullable holds.
                let mut place = *place;
                while let ExpressionKind::SmartCast { place: narrowed } =
                    &self.body.expressions[place].kind
                {
                    place = *narrowed;
                }
                if let ExpressionKind::Local(local) = self.body.expressions[place].kind {
                    if self.holds_function(local) {
                        out.push((local.0 as usize, expression.span));
                    }
                }
            }
            ExpressionKind::SmartCast { place } => {
                let place = *place;
                self.tops(place, out)
            }
            ExpressionKind::Coerce { value, .. } | ExpressionKind::Temporary { value } => {
                let value = *value;
                self.tops(value, out)
            }
            ExpressionKind::If {
                then_branch,
                else_branch,
                ..
            } => {
                let (then_branch, else_branch) = (*then_branch, *else_branch);
                self.tops(then_branch, out);
                if let Some(else_branch) = else_branch {
                    self.tops(else_branch, out);
                }
            }
            ExpressionKind::When { branches, .. } => {
                for branch in branches {
                    self.tops(branch.body, out);
                }
            }
            ExpressionKind::Try { body, catches, .. } => {
                let body = *body;
                self.tops(body, out);
                for clause in catches {
                    self.tops(clause.body, out);
                }
            }
            ExpressionKind::Block {
                tail: Some(tail), ..
            } => {
                let tail = *tail;
                self.tops(tail, out)
            }
            ExpressionKind::Elvis { nullable, fallback } => {
                let (nullable, fallback) = (*nullable, *fallback);
                self.tops(nullable, out);
                self.tops(fallback, out);
            }
            _ => {}
        }
    }

    /// The function value an argument the composition keeps lends from its temporary: the value
    /// under the argument's borrow and coercions.
    /// The closure `id` stands for through coercions and moves, or `id` itself.
    fn unwrapped(&self, mut id: ExpressionId) -> ExpressionId {
        loop {
            match &self.body.expressions[id].kind {
                ExpressionKind::Coerce { value, .. }
                | ExpressionKind::Move { place: value }
                | ExpressionKind::Share { place: value }
                | ExpressionKind::SmartCast { place: value } => id = *value,
                _ => return id,
            }
        }
    }

    fn kept_value(&self, mut id: ExpressionId) -> ExpressionId {
        loop {
            match &self.body.expressions[id].kind {
                ExpressionKind::Coerce { value, .. } => id = *value,
                ExpressionKind::Borrow { place, .. } => match &self.body.expressions[*place].kind {
                    ExpressionKind::Temporary { value } => return *value,
                    _ => return *place,
                },
                _ => return id,
            }
        }
    }

    /// Records a legacy composition-kept root when `durability` is present (Group 4 bridge until
    /// Group 5 removes `CaptureMode::Pointer`).
    fn own_kept(&mut self, id: ExpressionId, kind: OwnershipReasonKind) {
        if self.durability.is_none() {
            return;
        }
        let mut tops = std::mem::take(&mut self.scratch);
        self.tops(id, &mut tops);
        for &(node, span) in &tops {
            self.roots.push((node, reason(span, kind.clone())));
        }
        tops.clear();
        self.scratch = tops;
    }

    /// Records an ordinary (non-composition-kept) escaping root when `durability` is present, so a
    /// closure that escapes outside a composition-kept position is never given `CaptureMode::Pointer`
    /// or copied durable `&T` captures even if it also flows into a kept position.
    fn own_escaping(&mut self, id: ExpressionId) {
        if self.durability.is_none() {
            return;
        }
        let mut tops = std::mem::take(&mut self.scratch);
        self.tops(id, &mut tops);
        for &(node, span) in &tops {
            self.ordinary_roots
                .push((node, reason(span, OwnershipReasonKind::NotInlineArgument)));
        }
        tops.clear();
        self.scratch = tops;
    }

    /// Records the value `id` as stored into binding `local` by the store at `span`, only when
    /// `durability` is present (for legacy kept-by-composition propagation).
    fn store(&mut self, id: ExpressionId, local: LocalId, span: Span) {
        if self.durability.is_none() || !self.holds_function(local) {
            return;
        }
        let mut tops = std::mem::take(&mut self.scratch);
        self.tops(id, &mut tops);
        for &(node, _) in &tops {
            self.edges.push((node, local, span));
        }
        tops.clear();
        self.scratch = tops;
    }

    fn walk_body(&mut self, _kind: BodyKind) {
        let defaults: Vec<ExpressionId> = self.body.defaults.iter().flatten().copied().collect();
        for default in defaults {
            self.in_default = true;
            self.own_escaping(default);
            self.expression(default);
            self.in_default = false;
        }
        if let Some(value) = self.body.value {
            self.own_escaping(value);
            self.expression(value);
        }
    }

    fn expression(&mut self, id: ExpressionId) {
        let body = self.body;
        match &body.expressions[id].kind {
            ExpressionKind::Local(local) => {
                let span = body.expressions[id].span;
                self.record_whole(*local, span);
            }
            ExpressionKind::Field { .. } | ExpressionKind::Deref { .. }
                if self.record_chain(id) => {}
            ExpressionKind::Block {
                statements, tail, ..
            } => {
                for statement in statements {
                    self.statement(*statement);
                }
                if let Some(tail) = tail {
                    self.expression(*tail);
                }
            }
            ExpressionKind::Closure {
                parameters,
                body: closure_body,
                ..
            } => {
                let node = self.closure_node(id);
                let closure_index = node - self.local_count;
                // The closure declares its parameters: they are none of its captures.
                self.closure_stack.push(closure_index);
                for parameter in parameters {
                    self.declare(*parameter);
                }
                self.own_escaping(*closure_body);
                self.expression(*closure_body);
                self.closure_stack.pop();
            }
            ExpressionKind::When {
                subject, branches, ..
            } => {
                if let Some(subject) = subject {
                    self.expression(*subject);
                }
                for branch in branches {
                    let mut children = Vec::new();
                    for pattern in &branch.patterns {
                        for (local, _) in pattern.bindings() {
                            self.declare(local);
                        }
                        if self.durability.is_some() {
                            if let (Some(subject), Some(local)) = (subject, whole_binding(pattern))
                            {
                                let span = self.body.expressions[*subject].span;
                                self.store(*subject, local, span);
                            }
                        }
                        pattern.expressions(&mut children);
                    }
                    for child in children {
                        self.expression(child);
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
                // Outlined `try` bodies (and `catch` bodies when `finally` is present) run in
                // their own stack frames (D3 of `exceptions-surface`): a closure returned as the
                // `try` value is an ordinary escaping closure (never kept with `CaptureMode::Pointer`).
                let produces_value =
                    !matches!(body.expressions[id].ty, Type::Unit | Type::Nothing);
                if produces_value {
                    self.own_escaping(*try_body);
                }
                self.expression(*try_body);
                for clause in catches {
                    if finally.is_some() && produces_value {
                        self.own_escaping(clause.body);
                    }
                    self.declare(clause.local);
                    self.expression(clause.body);
                }
                if let Some(finally) = finally {
                    self.expression(*finally);
                }
            }
            ExpressionKind::Call(call) => {
                if let Callee::Value(callee) = call.callee {
                    self.expression(callee);
                }
                // Assigning an overridable, interface, or custom-setter property on `this`
                // (`this.p = { ... }`) lowers to `p#set(this, { ... })`: recognize the lambda as a
                // candidate part closure when the setter's declared parameter is a function type
                // and the property is not delegated via `by` (D11).
                if call.has_receiver && call.arguments.len() == 2 {
                    let setter_name = match &call.callee {
                        Callee::Function(path)
                            if path.name.ends_with(prism_ast::decl::SETTER_SUFFIX) =>
                        {
                            Some(path.name.as_str())
                        }
                        Callee::Dispatched(dispatch)
                            if dispatch
                                .member
                                .name
                                .ends_with(prism_ast::decl::SETTER_SUFFIX) =>
                        {
                            Some(dispatch.member.name.as_str())
                        }
                        _ => None,
                    };
                    if let Some(setter_name) = setter_name {
                        if call
                            .parameters
                            .get(1)
                            .is_some_and(|(_, declared)| declared.is_function_value())
                        {
                            if let (Argument::Written(receiver), Argument::Written(value)) =
                                (&call.arguments[0], &call.arguments[1])
                            {
                                if let Some(owner) = self.this_owner_local(*receiver) {
                                    let is_external_interface_extension =
                                        match (&call.callee, &self.body.locals[owner].ty) {
                                            (
                                                Callee::Function(path),
                                                Type::Interface { id, .. },
                                            ) => path.module != id.module,
                                            _ => false,
                                        };
                                    if !is_external_interface_extension
                                        && !self.is_delegated_property(owner, setter_name)
                                    {
                                        self.record_part_closures(*value, owner);
                                    }
                                }
                            }
                        }
                    }
                }
                for (index, argument) in call.arguments.iter().enumerate() {
                    let Argument::Written(value) = argument else {
                        continue;
                    };
                    // D5 of `shared-function-values`: a lambda written directly as the argument
                    // of an inline parameter borrows its captures; every other lambda owns them.
                    if call.is_inline_parameter(index) {
                        let direct = self.direct_inline_closure(*value);
                        if matches!(
                            self.body.expressions[direct].kind,
                            ExpressionKind::Closure { .. }
                        ) {
                            self.borrowing_closures.insert(direct);
                        }
                        self.expression(*value);
                        continue;
                    }
                    if self.durability.is_some() {
                        // A function value the composition keeps (D4 and D12 of
                        // `composable-arguments-outlive`), lent from its temporary. Only a
                        // declared function-reference parameter (`&F` / `(&F)?`) may keep a
                        // closure with `CaptureMode::Pointer` — never a generic `&T`, whose
                        // body can clone and escape it.
                        if call.keep(index) == Some(ArgumentKeep::Moved)
                            && call
                                .parameters
                                .get(index)
                                .is_some_and(|(_, declared)| is_function_reference(declared))
                        {
                            let kept = self.kept_value(*value);
                            self.own_kept(kept, OwnershipReasonKind::KeptByComposition);
                            self.expression(*value);
                            continue;
                        }
                        // A composition's content, which it owns (D13 of
                        // `composable-arguments-outlive`).
                        let content = self.unwrapped(*value);
                        if self
                            .durability
                            .is_some_and(|durability| durability.is_content(content))
                        {
                            self.own_kept(content, OwnershipReasonKind::ContentOfComposition);
                            self.expression(*value);
                            continue;
                        }
                        // Group 4 bridge (until Groups 5/7 remove `&T`/`&F` composable params and
                        // `CaptureMode::Pointer`): a `@Composable` argument passed to a concrete
                        // `@Composable` parameter of a `@Composable` call (`Column`, `Row`, `Box`,
                        // `Layout`, `Button`) stays inside the composition (enforced by
                        // `escapes.rs`) and participates in durability-based capture checking
                        // unless it also escapes outside kept positions. Generic `T` parameters
                        // never qualify.
                        if call.is_compose
                            && !matches!(call.callee, Callee::Builtin(_))
                            && call
                                .parameters
                                .get(index)
                                .is_some_and(|(_, declared)| is_composable_function_type(declared))
                        {
                            self.own_kept(*value, OwnershipReasonKind::KeptByComposition);
                            self.expression(*value);
                            continue;
                        }
                        if !matches!(
                            call.callee,
                            Callee::Builtin(
                                prism_typed_tree::BuiltinFunction::FunctionEquals
                                    | prism_typed_tree::BuiltinFunction::FunctionHash
                                    | prism_typed_tree::BuiltinFunction::FunctionText
                                    | prism_typed_tree::BuiltinFunction::StructurallyEqual
                            )
                        ) {
                            let target = self.kept_value(*value);
                            self.own_escaping(target);
                        }
                    }
                    self.expression(*value);
                }
            }
            ExpressionKind::Construct { fields, .. } => {
                for field in fields {
                    let Argument::Written(value) = field.value else {
                        continue;
                    };
                    self.own_escaping(value);
                    self.expression(value);
                }
            }
            ExpressionKind::Coerce { value: child, kind } => {
                if matches!(kind, CoercionKind::Box) {
                    self.own_escaping(*child);
                }
                self.expression(*child);
            }
            ExpressionKind::Borrow {
                mutable: true,
                place,
                ..
            } => {
                self.written(*place);
                self.expression(*place);
            }
            // The other nodes, visited without allocating their list of children.
            ExpressionKind::Field { base: child, .. }
            | ExpressionKind::Deref { pointer: child }
            | ExpressionKind::NonNullPayload { nullable: child }
            // A captured path stops below a smart cast, as at any step that is neither a field
            // nor a dereference: the closure captures the nullable place and its body applies
            // the cast to its capture (D10 of `smart-casts`).
            | ExpressionKind::SmartCast { place: child }
            | ExpressionKind::Temporary { value: child }
            | ExpressionKind::Move { place: child }
            | ExpressionKind::Copy { place: child }
            | ExpressionKind::Share { place: child }
            | ExpressionKind::Borrow { place: child, .. }
            | ExpressionKind::SafeNavigation { chain: child, .. }
            | ExpressionKind::Unary { operand: child, .. }
            | ExpressionKind::Throw { value: child } => self.expression(*child),
            ExpressionKind::Return { value: Some(child) } => {
                self.own_escaping(*child);
                self.expression(*child);
            }
            ExpressionKind::Range {
                start: left,
                end: right,
                ..
            }
            | ExpressionKind::Binary { left, right, .. }
            | ExpressionKind::Logical { left, right, .. }
            | ExpressionKind::Elvis {
                nullable: left,
                fallback: right,
            } => {
                self.expression(*left);
                self.expression(*right);
            }
            ExpressionKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expression(*condition);
                self.expression(*then_branch);
                if let Some(else_branch) = else_branch {
                    self.expression(*else_branch);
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
        let statement = &body.statements[id];
        match &statement.kind {
            StatementKind::Let { local, initializer } => {
                self.declare(*local);
                self.store(*initializer, *local, statement.span);
                self.expression(*initializer);
            }
            StatementKind::Assign { target, value, .. } => {
                self.written(*target);
                if let Some(owner) = self.this_function_property_owner(*target) {
                    self.record_part_closures(*value, owner);
                }
                if self.durability.is_some() {
                    if let Some(local) = self.assigned_binding(*target) {
                        self.store(*value, local, statement.span);
                    } else {
                        self.own_escaping(*value);
                    }
                }
                self.expression(*target);
                self.expression(*value);
            }
            StatementKind::For {
                variable,
                iterable,
                iteration,
                body: loop_body,
            } => {
                self.expression(*iterable);
                // The hidden locals of Kotlin's protocol (D6 of `kotlin-collections`).
                if let ForIteration::Protocol(protocol) = iteration {
                    for local in protocol.locals() {
                        self.declare(local);
                    }
                    for expression in protocol.expressions() {
                        self.expression(expression);
                    }
                }
                self.declare(*variable);
                self.expression(*loop_body);
            }
            StatementKind::Destructure { pattern, value } => {
                for (local, _) in pattern.bindings() {
                    self.declare(local);
                }
                self.expression(*value);
            }
            StatementKind::CompoundAssign {
                target,
                value,
                function,
                ..
            } => {
                self.written(*target);
                self.expression(*target);
                if function
                    .as_ref()
                    .is_some_and(|function| function.is_inline_parameter(1))
                {
                    let direct = self.direct_inline_closure(*value);
                    if matches!(
                        self.body.expressions[direct].kind,
                        ExpressionKind::Closure { .. }
                    ) {
                        self.borrowing_closures.insert(direct);
                    }
                } else if self.durability.is_some() {
                    self.own_escaping(*value);
                }
                self.expression(*value);
            }
            StatementKind::Expression { value } => self.expression(*value),
            StatementKind::While { condition, body }
            | StatementKind::DoWhile { body, condition } => {
                self.expression(*condition);
                self.expression(*body);
            }
        }
    }

    /// The whole non-captured local binding an assignment targets, if any.
    fn assigned_binding(&self, target: ExpressionId) -> Option<LocalId> {
        match &self.body.expressions[target].kind {
            ExpressionKind::Local(local) => {
                let captured = self.closure_stack.last().is_some_and(|&closure| {
                    self.closures[closure]
                        .captures
                        .iter()
                        .any(|c| c.local == *local)
                });
                (!captured).then_some(*local)
            }
            ExpressionKind::SmartCast { place } => self.assigned_binding(*place),
            _ => None,
        }
    }

    // --- Deciding

    fn decide(mut self) -> (Vec<Decision>, HashSet<LocalId>) {
        // Legacy kept-by-composition propagation (Group 4 bridge until Group 5 removes
        // `CaptureMode::Pointer`): skipped completely when `durability` is absent or no kept root
        // was recorded.
        let kept_reasons: Vec<Option<OwnershipReason>> =
            if self.durability.is_some() && !self.roots.is_empty() {
                let node_count = self.local_count + self.closures.len();
                let mut sources_start = vec![0usize; node_count + 1];
                for &(_, binding, _) in &self.edges {
                    sources_start[binding.0 as usize + 1] += 1;
                }
                for index in 0..node_count {
                    sources_start[index + 1] += sources_start[index];
                }
                let mut sources = vec![0usize; self.edges.len()];
                let mut source_fill = sources_start.clone();
                for &(source, binding, _) in &self.edges {
                    let binding = binding.0 as usize;
                    sources[source_fill[binding]] = source;
                    source_fill[binding] += 1;
                }
                let mut escaping: Vec<u32> = vec![NONE; node_count];
                let mut reasons: Vec<OwnershipReason> = Vec::new();
                // Search ordinary (non-kept) escape roots first: any closure reachable from an
                // escaping store, return, box, or non-kept call is an ordinary owning closure
                // (never kept with `CaptureMode::Pointer` or durable `&T` copies).
                let mut ordinary_roots = std::mem::take(&mut self.ordinary_roots);
                self.search(
                    &mut ordinary_roots,
                    &mut escaping,
                    &mut reasons,
                    &sources_start,
                    &sources,
                );
                let before_kept = escaping.clone();
                let mut kept_roots = std::mem::take(&mut self.roots);
                self.search(
                    &mut kept_roots,
                    &mut escaping,
                    &mut reasons,
                    &sources_start,
                    &sources,
                );
                (0..self.closures.len())
                    .map(|index| {
                        let node = self.local_count + index;
                        (before_kept[node] == NONE && escaping[node] != NONE).then(|| {
                            let found = &reasons[escaping[node] as usize];
                            let kind = match found.kind {
                                OwnershipReasonKind::ContentOfComposition => {
                                    OwnershipReasonKind::ContentOfComposition
                                }
                                _ => OwnershipReasonKind::KeptByComposition,
                            };
                            OwnershipReason {
                                span: found.span,
                                kind,
                            }
                        })
                    })
                    .collect()
            } else {
                Vec::new()
            };

        // Each closure's captures, innermost first, so that a closure's paths include its
        // children's (D5 of `path-captures`): a closure's decided paths go to its parent's
        // pending ones.
        let mut recorded = std::mem::take(&mut self.paths);
        let mut position = std::mem::take(&mut self.position);
        let mut pending: Vec<Vec<PathEntry>> = vec![Vec::new(); self.closures.len()];
        let mut entries: Vec<PathEntry> = Vec::new();
        let mut merged: Vec<PathEntry> = Vec::new();
        let mut decisions = Vec::with_capacity(self.closures.len());
        let mut cells: HashSet<LocalId> = HashSet::new();
        for index in (0..self.closures.len()).rev() {
            let closure = &self.closures[index];
            let is_borrowing = self.borrowing_closures.contains(&closure.expression);
            let kept = !is_borrowing && kept_reasons.get(index).is_some_and(Option::is_some);
            let mut reason = if is_borrowing {
                None
            } else if kept {
                kept_reasons.get(index).and_then(|r| r.clone())
            } else {
                Some(reason(
                    self.body.expressions[closure.expression].span,
                    OwnershipReasonKind::NotInlineArgument,
                ))
            };
            entries.clear();
            entries.append(&mut recorded[index]);
            entries.append(&mut pending[index]);
            for (ordinal, capture) in closure.captures.iter().enumerate() {
                position[capture.local.0 as usize] = ordinal as u32;
            }
            if kept {
                // A kept closure decides each path before paths are merged, so that a pointer or
                // a share covers the paths through it (D7 of `composable-arguments-outlive`).
                for entry in entries.iter_mut() {
                    if position[entry.local.0 as usize] != NONE {
                        self.prepare_kept(index, entry);
                    }
                }
                promote_pointers(&mut entries);
            } else if !is_borrowing {
                // A path an owning closure reads through an `Rc` is the share of the first one
                // before paths are merged, so that a share covers the paths through it and a
                // path it does not cover keeps its own decision (D4 of `shared-references`).
                for entry in entries.iter_mut() {
                    let ordinal = position[entry.local.0 as usize];
                    if ordinal == NONE || self.is_written_var(entry.local) {
                        continue;
                    }
                    if let Some(prefix) = entry.share.take() {
                        entry.projections = prefix;
                        entry.mode = CaptureMode::Share;
                        entry.node = None;
                        entry.cut = None;
                        entry.widened = None;
                        entry.mutable_reference = false;
                        entry.variable_field = false;
                    }
                }
            }
            for capture in closure.captures {
                position[capture.local.0 as usize] = NONE;
            }
            merged.clear();
            merge_paths(closure.captures, &mut entries, &mut merged, &mut position);
            let mut captures = Vec::with_capacity(merged.len());
            let mut errors = Vec::new();
            let mut start = 0;
            // The k-th run of `merged` holds the paths of the k-th capture of the checker.
            for _ in 0..closure.captures.len() {
                let end = start
                    + merged[start..]
                        .iter()
                        .take_while(|entry| entry.local == merged[start].local)
                        .count();
                let group = &mut merged[start..end];
                start = end;
                let local_id = group[0].local;
                let decided = if is_borrowing {
                    for entry in group.iter_mut() {
                        entry.mode = CaptureMode::Borrowed;
                    }
                    None
                } else if kept {
                    self.decide_kept(index, local_id, group, &reason, &mut cells, &mut errors)
                } else {
                    self.decide_owned(index, local_id, group, &reason, &mut cells, &mut errors)
                };
                let finals: &[PathEntry] = match &decided {
                    Some(entries) => entries,
                    None => group,
                };
                for entry in finals {
                    captures.push(entry.capture());
                    if let Some(parent) = closure.parent {
                        if self.captures(parent, entry.local) {
                            let mut entry = entry.clone();
                            // A share the closure takes is one its parent shares too, when it
                            // owns its captures.
                            if entry.mode == CaptureMode::Share {
                                entry.share = Some(entry.projections.clone());
                            }
                            entry.mode = CaptureMode::Borrowed;
                            pending[parent].push(entry);
                        }
                    }
                }
            }
            let mut is_part = false;
            if !is_borrowing && !kept {
                if let Some(&owner_local) = self.part_closures.get(&closure.expression) {
                    if let Some(pos) = captures.iter().position(|c| {
                        c.local == owner_local
                            && c.projections.is_empty()
                            && c.mode == CaptureMode::Share
                    }) {
                        if pos != 0 {
                            let owner = captures.remove(pos);
                            captures.insert(0, owner);
                        }
                        is_part = true;
                    }
                }
            }
            if !captures.iter().any(|c| c.mode.is_owned()) {
                reason = None;
            }
            decisions.push(Decision {
                expression: closure.expression,
                is_borrowing,
                is_part,
                captures,
                reason,
                errors,
            });
        }
        // Any borrowing closure that captured sub-paths of a local lowered as a cell captures the
        // whole cell binding once instead, reading fields dynamically through the cell.
        if !cells.is_empty() {
            for decision in &mut decisions {
                let mut seen_cells: HashSet<LocalId> = HashSet::new();
                for capture in &mut decision.captures {
                    if cells.contains(&capture.local) && !capture.projections.is_empty() {
                        capture.projections.clear();
                        capture.widened = None;
                    }
                }
                decision.captures.retain(|capture| {
                    !cells.contains(&capture.local) || seen_cells.insert(capture.local)
                });
            }
        }
        (decisions, cells)
    }

    /// Decides how closure `index`, which owns the binding `local_id`, takes the paths `group`
    /// of it: first, a written `var` of word form gets a shared cell (D6 of
    /// `shared-function-values`); next, of each path reaching an `Rc` through `val` bindings, a
    /// share of the first `Rc` on it, which covers the paths through it (D4 of
    /// `shared-references`); the other paths by [`Graph::decide_unshared`]. Returns the captures
    /// replacing `group`, or `None` when `group` holds them.
    fn decide_owned(
        &self,
        index: usize,
        local_id: LocalId,
        group: &mut [PathEntry],
        reason: &Option<OwnershipReason>,
        cells: &mut HashSet<LocalId>,
        errors: &mut Vec<TypeError>,
    ) -> Option<Vec<PathEntry>> {
        let local = &self.body.locals[local_id];
        if self.is_written_var(local_id) && self.can_be_cell(&local.ty) {
            let span = group
                .iter()
                .map(|entry| entry.span)
                .min_by_key(|span| span.start)
                .expect("a group has a path");
            cells.insert(local_id);
            let mut entry = PathEntry::whole(local_id, span);
            entry.mode = CaptureMode::Cell;
            return Some(vec![entry]);
        }
        // A whole binding of an `Rc` or shared value that is not reassigned is shared alike
        // (D10 of `strings-as-objects`, D6 of `shared-function-values`).
        if !self.is_written_var(local_id)
            && (matches!(local.ty, Type::Rc(_)) || local.ty.is_shared_value())
        {
            for entry in group.iter_mut() {
                if entry.projections.is_empty() {
                    entry.mode = CaptureMode::Share;
                    entry.widened = None;
                }
            }
        }
        if !group.iter().any(|entry| entry.mode == CaptureMode::Share) {
            return self
                .decide_unshared(index, local_id, group, reason, errors)
                .map(|whole| vec![whole]);
        }
        let (mut shares, mut others): (Vec<PathEntry>, Vec<PathEntry>) = group
            .iter()
            .cloned()
            .partition(|entry| entry.mode == CaptureMode::Share);
        if !others.is_empty() {
            if let Some(whole) = self.decide_unshared(index, local_id, &mut others, reason, errors)
            {
                return Some(vec![whole]);
            }
        }
        shares.append(&mut others);
        shares.sort_by(|a, b| a.projections.cmp(&b.projections));
        Some(shares)
    }

    /// Decides how a kept closure takes the path `entry` of a binding it captures, before paths
    /// are merged (D7 of `composable-arguments-outlive`): a copy of a `Copy` path that no write
    /// could change; else a share of a shared value; else a pointer to the longest durable prefix
    /// of the path when its binding is durable; else a share of the first `Rc` on it; else the
    /// path needs its whole binding, which [`Graph::decide_kept`] decides.
    fn prepare_kept(&self, index: usize, entry: &mut PathEntry) {
        let local = &self.body.locals[entry.local];
        if self.is_written_var(entry.local) {
            entry.needs_whole = true;
            return;
        }
        // A shared value (a class/interface value, state, string, word or function value) is
        // captured by a share rather than a pointer into the composition slot (Reconciliation
        // Finding 1 of `shared-function-values`, D7).
        let shared_path = entry
            .node
            .is_some_and(|node| self.body.expressions[node].ty.is_shared_value());
        let copyable = if entry.projections.is_empty() {
            self.types.is_copy(&local.ty)
                && (!local.ty.contains_reference()
                    || self.durability.is_some_and(|d| d.is_durable(entry.local))
                    || self.content_captures(index, entry.local))
        } else {
            !shared_path && entry.refusal(false, self.body, self.types).is_none()
        };
        let keeper_not_durable = entry.projections.is_empty()
            && local.ty.contains_keeper(self.types)
            && !self.content_captures(index, entry.local)
            && self
                .durability
                .is_some_and(|durability| !durability.holds_durable(entry.local));
        if keeper_not_durable {
            entry.needs_whole = true;
            return;
        }
        if copyable {
            entry.mode = CaptureMode::Copied;
            return;
        }
        // A whole `val` binding of a shared value (class, interface, state, string, word or
        // function value) is shared before falling back to a composition pointer.
        if entry.projections.is_empty() && local.ty.is_shared_value() {
            entry.mode = CaptureMode::Share;
            return;
        }
        // A path reading through a class/state object shares that object directly.
        if let Some(prefix) = entry.share.as_ref().filter(|prefix| {
            prism_typed_tree::path_type(&local.ty, prefix, self.types)
                .is_some_and(|ty| ty.is_shared_value())
        }) {
            entry.projections = prefix.clone();
            entry.mode = CaptureMode::Share;
            entry.node = None;
            entry.cut = None;
            entry.widened = None;
            entry.share = None;
            entry.mutable_reference = false;
            entry.variable_field = false;
            return;
        }
        // A `val` path ending at a shared value (e.g. `*c` for a remembered `MutableState<T>`,
        // or a `val` string/class/function field) shares that value directly.
        if !entry.projections.is_empty()
            && shared_path
            && entry.refusal(false, self.body, self.types).is_none()
        {
            entry.mode = CaptureMode::Share;
            entry.cut = None;
            entry.widened = None;
            entry.share = None;
            return;
        }
        if let Some(length) = self.durable_prefix(index, entry) {
            entry.projections.truncate(length);
            entry.mode = CaptureMode::Pointer;
            entry.node = None;
            entry.cut = None;
            entry.widened = None;
            entry.share = None;
            entry.mutable_reference = false;
            entry.variable_field = false;
            return;
        }
        // A whole `val` binding of an `Rc` is shared.
        if entry.projections.is_empty() && matches!(local.ty, Type::Rc(_)) {
            entry.mode = CaptureMode::Share;
            return;
        }
        if let Some(prefix) = entry.share.take() {
            entry.projections = prefix;
            entry.mode = CaptureMode::Share;
            entry.node = None;
            entry.cut = None;
            entry.widened = None;
            entry.mutable_reference = false;
            entry.variable_field = false;
            return;
        }
        entry.needs_whole = true;
    }

    /// The number of steps of the longest durable prefix of the path `entry`, when its binding
    /// is durable (D2 of `composable-arguments-outlive`): dereferences and `val` fields, up to
    /// the first `var` field. A reference binding's prefix holds at least its dereference, so
    /// that a pointer never points at the frame's own local. A binding a composition's content
    /// captures is durable in that content and the closures it encloses only (`index` and its
    /// ancestors).
    fn durable_prefix(&self, index: usize, entry: &PathEntry) -> Option<usize> {
        let durability = self.durability?;
        if !durability.is_durable(entry.local) && !self.content_captures(index, entry.local) {
            return None;
        }
        let local = &self.body.locals[entry.local];
        let mut length = 0;
        for (index, projection) in entry.projections.iter().enumerate() {
            if let CaptureProjection::Field(field) = projection {
                let owner =
                    prism_typed_tree::path_type(&local.ty, &entry.projections[..index], self.types);
                let variable = match &owner {
                    Some(Type::Struct { id, .. }) => self
                        .types
                        .struct_fields(id)
                        .and_then(|fields| fields.get(*field))
                        .is_some_and(|(_, variable, _)| *variable),
                    _ => true,
                };
                if variable {
                    break;
                }
            }
            length = index + 1;
        }
        if length == 0 && matches!(local.ty, Type::Reference { .. }) {
            return None;
        }
        Some(length)
    }

    /// Whether the closure `index`, or a closure enclosing it, is a composition's content that
    /// captures `local`.
    fn content_captures(&self, index: usize, local: LocalId) -> bool {
        let Some(durability) = self.durability else {
            return false;
        };
        let mut current = Some(index);
        while let Some(closure) = current {
            let info = &self.closures[closure];
            if durability.is_content(info.expression)
                && info.captures.iter().any(|capture| capture.local == local)
            {
                return true;
            }
            current = info.parent;
        }
        false
    }

    /// Decides how the kept closure `index` takes the binding `local_id`, whose paths `group`
    /// were prepared by [`Graph::prepare_kept`]: as they are, or, when one needs its whole
    /// binding, the whole binding moved in when it is an owned `val` of the closure's author,
    /// else `E4028` for a `var` and `E4037` for anything else (D7 of
    /// `composable-arguments-outlive`). Returns the captures replacing `group`, or `None` when
    /// `group` holds them.
    fn decide_kept(
        &self,
        index: usize,
        local_id: LocalId,
        group: &mut [PathEntry],
        reason: &Option<OwnershipReason>,
        cells: &mut HashSet<LocalId>,
        errors: &mut Vec<TypeError>,
    ) -> Option<Vec<PathEntry>> {
        if !group.iter().any(|entry| entry.needs_whole) {
            return None;
        }
        let local = &self.body.locals[local_id];
        let span = group
            .iter()
            .map(|entry| entry.span)
            .min_by_key(|span| span.start)
            .expect("a group has a path");
        let mut entry = PathEntry::whole(local_id, span);
        let author = self.closures[index]
            .parent
            .map_or(NONE, |parent| parent as u32);
        // A keeper (a `Modifier`) taken whole holds borrows, which must outlive the closure as
        // a kept argument's must (D12, Rule B).
        let keeper_not_durable = local.ty.contains_keeper(self.types)
            && !self.content_captures(index, local_id)
            && self
                .durability
                .is_some_and(|durability| !durability.holds_durable(local_id));
        let owned_by_author = self.declared_in[local_id.0 as usize] == author
            && !matches!(local.ty, Type::Reference { .. })
            && !keeper_not_durable;
        if self.is_written_var(local_id) {
            if self.can_be_cell(&local.ty) {
                cells.insert(local_id);
                entry.mode = CaptureMode::Cell;
                return Some(vec![entry]);
            }
            let owning = reason.clone().expect("a kept closure has a reason");
            errors.push(TypeError::CannotCaptureByValue {
                name: local.name.clone(),
                refusal: CaptureRefusal::Variable,
                help: capture_help(
                    &local.name,
                    None,
                    CaptureRefusal::Variable,
                    self.types.is_clone(&local.ty),
                    self.writes.contains(&(index, local_id)),
                ),
                reason: owning,
                span,
            });
        } else if owned_by_author {
            entry.mode = if self.types.is_copy(&local.ty) {
                CaptureMode::Copied
            } else {
                CaptureMode::Moved
            };
            return Some(vec![entry]);
        } else {
            let step = self
                .durability
                .and_then(|durability| durability.reason(local_id).cloned())
                .filter(|step| keeper_not_durable || !matches!(step.kind, StepKind::OwnedLocal(_)))
                .unwrap_or_else(|| Step {
                    span,
                    kind: StepKind::Capture(local.name.clone()),
                });
            errors.push(TypeError::ArgumentDoesNotOutliveComposable {
                what: format!("the capture of '{}'", local.name),
                owner: "the composition".to_string(),
                label: step.label(),
                label_span: step.span,
                // A clone of a captured path would not be what the closure reads or writes.
                help: if keeper_not_durable {
                    crate::durability::KEEPER_HELP.to_string()
                } else {
                    step.help(None)
                },
                span,
            });
        }
        entry.mode = CaptureMode::Borrowed;
        Some(vec![entry])
    }

    /// Decides how closure `index`, which owns the binding `local_id`, takes the paths `group`
    /// of it that reach no share: copies each one, setting its mode, when it can (D3 of
    /// `path-captures`) and returns `None`, or returns the whole binding, by today's rules,
    /// reporting `E4028` into `errors` when it cannot take it.
    fn decide_unshared(
        &self,
        index: usize,
        local_id: LocalId,
        group: &mut [PathEntry],
        reason: &Option<OwnershipReason>,
        errors: &mut Vec<TypeError>,
    ) -> Option<PathEntry> {
        let types = self.types;
        let closure = &self.closures[index];
        let local = &self.body.locals[local_id];
        let written_var = self.is_written_var(local_id);
        let widening = if group.len() == 1 && group[0].projections.is_empty() {
            None
        } else {
            group.iter().find_map(|entry| {
                entry
                    .refusal(written_var, self.body, types)
                    .map(|reason| Widening {
                        projections: entry
                            .cut
                            .clone()
                            .unwrap_or_else(|| entry.projections.clone()),
                        reason,
                    })
            })
        };
        if !group[0].projections.is_empty() && widening.is_none() {
            for entry in group.iter_mut() {
                // A shared value (string, class/interface, word or function value) at the end
                // of a path of `val` steps is shared there, as a `Copy` value is copied (D10
                // of `strings-as-objects`, D7 of `shared-function-values`).
                let shared = entry
                    .node
                    .is_some_and(|node| self.body.expressions[node].ty.is_shared_value());
                entry.mode = if shared {
                    CaptureMode::Share
                } else {
                    CaptureMode::Copied
                };
            }
            return None;
        }
        let span = group
            .iter()
            .map(|entry| entry.span)
            .min_by_key(|span| span.start)
            .expect("a group has a path");
        let widened = widening.or_else(|| {
            // A whole binding a nested closure took for a path keeps that path, when this
            // closure reads nothing else of it.
            (group.len() == 1)
                .then(|| group[0].widened.clone())
                .flatten()
        });
        let mut entry = PathEntry::whole(local_id, span);
        entry.widened = widened;
        // An owning lambda cannot capture a reference (`&T` or `&mut T`) or a place a reference
        // lends (`shared-function-values` D5): emit `E4037` with help naming `class`.
        if local.ty.contains_reference() {
            entry.mode = CaptureMode::Borrowed;
            entry.widened = None;
            errors.push(TypeError::OwningLambdaCapturesReference {
                name: local.name.clone(),
                help: format!(
                    "declare the type of '{}' as a 'class' so the lambda can share it, or pass a value the lambda can copy",
                    local.name
                ),
                span,
            });
            return Some(entry);
        }
        let copy = types.is_copy(&local.ty);
        let refusal = if written_var {
            Some(CaptureRefusal::Variable)
        } else if copy {
            None
        } else if self.captured_by_parent(index, local_id) {
            Some(CaptureRefusal::EnclosingClosure)
        } else if closure.in_default
            && matches!(local.kind, LocalKind::Parameter | LocalKind::Receiver)
        {
            Some(CaptureRefusal::DefaultValueInput)
        } else {
            None
        };
        match refusal {
            Some(refusal) => {
                entry.mode = CaptureMode::Borrowed;
                entry.widened = None;
                let owning = reason.clone().expect("an owned capture has a reason");
                // A `var` read through a path is copied by that path (D10).
                let path = match (widened_path(group), refusal) {
                    (Some(projections), CaptureRefusal::Variable) => Some(
                        prism_typed_tree::path_text(&local.name, &local.ty, projections, types),
                    ),
                    _ => None,
                };
                errors.push(TypeError::CannotCaptureByValue {
                    name: local.name.clone(),
                    refusal,
                    help: capture_help(
                        &local.name,
                        path.as_deref(),
                        refusal,
                        types.is_clone(&local.ty),
                        self.writes.contains(&(index, local_id)),
                    ),
                    reason: owning,
                    span,
                });
            }
            None => {
                entry.mode = if copy {
                    CaptureMode::Copied
                } else {
                    CaptureMode::Moved
                };
            }
        }
        Some(entry)
    }

    /// Whether `local` is a capture of the closure enclosing closure `index`.
    fn captured_by_parent(&self, index: usize, local: LocalId) -> bool {
        self.closures[index].parent.is_some_and(|parent| {
            self.closures[parent]
                .captures
                .iter()
                .any(|c| c.local == local)
        })
    }

    /// Marks every node reaching one of `roots`, taken in source order: a binding reaches its
    /// sources, which escape for the same reason, and an escaping closure its captures, which
    /// escape because it captures them.
    fn search(
        &self,
        roots: &mut [(Node, OwnershipReason)],
        escaping: &mut [u32],
        reasons: &mut Vec<OwnershipReason>,
        sources_start: &[usize],
        sources: &[usize],
    ) {
        roots.sort_by_key(|(_, reason)| (reason.span.start, reason.span.end));
        // Nodes to visit, each with the index of its reason, or with `NONE` and the capture that
        // reaches it, whose reason is made when the node is visited.
        let mut stack: Vec<(Node, u32, Span)> = Vec::new();
        for (root, reason) in roots.iter() {
            if escaping[*root] != NONE {
                continue;
            }
            reasons.push(reason.clone());
            stack.push((*root, (reasons.len() - 1) as u32, reason.span));
            while let Some((node, mut found, span)) = stack.pop() {
                if escaping[node] != NONE {
                    continue;
                }
                if found == NONE {
                    reasons.push(OwnershipReason {
                        span,
                        kind: OwnershipReasonKind::CapturedByOwningClosure,
                    });
                    found = (reasons.len() - 1) as u32;
                }
                escaping[node] = found;
                if node < self.local_count {
                    for &source in &sources[sources_start[node]..sources_start[node + 1]] {
                        if escaping[source] == NONE {
                            stack.push((source, found, span));
                        }
                    }
                } else {
                    for capture in self.closures[node - self.local_count].captures.iter().rev() {
                        let local = capture.local.0 as usize;
                        if escaping[local] == NONE {
                            stack.push((local, NONE, capture.span));
                        }
                    }
                }
            }
        }
    }
}

/// Whether `ty` is a shared function reference (`&F` or `(&F)?`), not a generic `&T`.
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

/// Whether `ty` is a `@Composable` function type or nullable of one.
fn is_composable_function_type(ty: &Type) -> bool {
    match ty {
        Type::Fn {
            is_compose: true, ..
        } => true,
        Type::Nullable(inner) => is_composable_function_type(inner),
        _ => false,
    }
}

/// The binding of a pattern that binds the whole matched value by value, or the payload of a
/// nullable one.
fn whole_binding(pattern: &Pattern) -> Option<LocalId> {
    match pattern {
        Pattern::Binding {
            local,
            mode: BindingMode::Move | BindingMode::Copy,
        } => Some(*local),
        Pattern::NonNull(inner) => whole_binding(inner),
        _ => None,
    }
}

impl PathEntry {
    fn whole(local: LocalId, span: Span) -> Self {
        PathEntry {
            local,
            projections: Vec::new(),
            span,
            node: None,
            mutable_reference: false,
            variable_field: false,
            cut: None,
            widened: None,
            share: None,
            mode: CaptureMode::Borrowed,
            needs_whole: false,
        }
    }

    fn capture(&self) -> Capture {
        Capture {
            local: self.local,
            projections: self.projections.clone(),
            span: self.span,
            mode: self.mode,
            widened: self.widened.clone(),
        }
    }

    /// Why an owning closure cannot copy this path, which has projections: its type is not
    /// `Copy` (or contains a reference), or a later write could change it (D3 of
    /// `path-captures`, D5 of `shared-function-values`).
    fn refusal(&self, variable: bool, body: &Body, types: &TypeTable) -> Option<WideningReason> {
        let ty = match self.node {
            Some(node) => &body.expressions[node].ty,
            None => &body.locals[self.local].ty,
        };
        if variable {
            Some(WideningReason::VariableBinding)
        } else if self.cut.is_some() {
            Some(WideningReason::VariableField)
        } else if self.node.is_none()
            || ty.contains_reference()
            || !(types.is_copy(ty) || ty.is_shared_value())
        {
            // A shared value path is shared where a `Copy` one is copied (D10 of
            // `strings-as-objects`, D7 of `shared-function-values`). A reference path cannot be
            // copied into an owning lambda.
            Some(WideningReason::NotCopy)
        } else if self.mutable_reference {
            Some(WideningReason::MutableReference)
        } else if self.variable_field {
            Some(WideningReason::VariableField)
        } else {
            None
        }
    }
}

/// Merges the paths `entries` of a closure into `merged`, grouped by binding in the order of
/// `captures` (the bindings in order of first use), each group with no path a prefix of another
/// and in the order of the paths' steps, fields in declaration order (D2 of `path-captures`). A
/// captured binding with no recorded path is captured whole. Sorting puts a path right before
/// the paths it is a prefix of, so one scan merges them. `position` is all `NONE` before and
/// after.
fn merge_paths(
    captures: &[Capture],
    entries: &mut Vec<PathEntry>,
    merged: &mut Vec<PathEntry>,
    position: &mut [u32],
) {
    for (index, capture) in captures.iter().enumerate() {
        position[capture.local.0 as usize] = index as u32;
    }
    let at = |position: &[u32], local: LocalId| position[local.0 as usize];
    entries.retain(|entry| at(position, entry.local) != NONE);
    entries.sort_by(|a, b| {
        (at(position, a.local), &a.projections).cmp(&(at(position, b.local), &b.projections))
    });
    let mut next = 0;
    for entry in entries.drain(..) {
        let ordinal = at(position, entry.local) as usize;
        while next < ordinal {
            merged.push(PathEntry::whole(captures[next].local, captures[next].span));
            next += 1;
        }
        if ordinal < next {
            let last = merged.last_mut().expect("an earlier path of the binding");
            if entry.projections.starts_with(&last.projections) {
                if entry.span.start < last.span.start {
                    last.span = entry.span;
                }
                // A prefix taken whole by a nested closure keeps its reason only when nothing
                // longer was merged into it.
                if entry.projections.len() > last.projections.len() {
                    last.widened = None;
                }
                continue;
            }
        }
        merged.push(entry);
        next = ordinal + 1;
    }
    while next < captures.len() {
        merged.push(PathEntry::whole(captures[next].local, captures[next].span));
        next += 1;
    }
    for capture in captures {
        position[capture.local.0 as usize] = NONE;
    }
}

/// Makes each copied path of a kept closure that is a prefix of a pointer path of the same
/// binding a pointer too, so that the merged capture reads the place where it lives (D7 of
/// `composable-arguments-outlive`): a prefix of a durable path is durable.
fn promote_pointers(entries: &mut [PathEntry]) {
    let pointers: Vec<(LocalId, Vec<CaptureProjection>)> = entries
        .iter()
        .filter(|entry| entry.mode == CaptureMode::Pointer)
        .map(|entry| (entry.local, entry.projections.clone()))
        .collect();
    if pointers.is_empty() {
        return;
    }
    for entry in entries.iter_mut() {
        if entry.mode != CaptureMode::Copied {
            continue;
        }
        let covers = pointers.iter().any(|(local, projections)| {
            *local == entry.local && projections.starts_with(&entry.projections)
        });
        if covers && !entry.projections.is_empty() {
            entry.mode = CaptureMode::Pointer;
            entry.node = None;
        }
    }
}

/// The first path of `group` with projections, which a whole capture was widened from.
fn widened_path(group: &[PathEntry]) -> Option<&[CaptureProjection]> {
    if group.iter().any(|entry| entry.projections.is_empty()) {
        return None;
    }
    group.first().map(|entry| entry.projections.as_slice())
}

/// The help of `E4028`: copy a `var` into a `val`, or clone what the closure cannot take. A
/// `var` the closure writes cannot be copied into a `val`, which the closure could not write.
fn capture_help(
    name: &str,
    path: Option<&str>,
    refusal: CaptureRefusal,
    cloneable: bool,
    written: bool,
) -> String {
    let fresh = if name == "m" { "k" } else { "m" };
    match refusal {
        CaptureRefusal::Variable if !written && path.is_some() => {
            let path = path.unwrap_or(name).trim_start_matches('*');
            let field = path.rsplit('.').next().unwrap_or(fresh);
            let fresh = if field == name { fresh } else { field };
            format!(
                "declare the type of '{}' as a 'class' so it can be shared in a cell, or copy '{}' into a 'val' before the closure: 'val {} = {}'",
                name, path, fresh, path
            )
        }
        CaptureRefusal::Variable => format!(
            "a captured 'var' of this type cannot live in a cell: declare its type as a 'class', or copy '{}' into a 'val' before the closure",
            name
        ),
        CaptureRefusal::DefaultValueInput => format!(
            "give '{}' to the closure when it is called, as a parameter, instead of capturing it",
            name
        ),
        _ if cloneable => format!(
            "clone it into a 'val' before the closure and capture that instead: 'val {} = {}.clone()'",
            fresh, name
        ),
        _ => format!(
            "capture a value the closure can own instead, such as a clone of '{}'",
            name
        ),
    }
}

#[cfg(test)]
mod tests {
    use crate::checker::TypeChecker;
    use prism_typed_tree::{CaptureMode, ExpressionKind, OwnershipReasonKind, TypedFile};

    /// Checks `source`, returning the typed tree and the error codes.
    fn check(source: &str) -> (TypedFile, Vec<&'static str>) {
        let file = prism_parser::parse_source(source).expect("parses");
        let mut checker = TypeChecker::new(None, "main").with_library_imports();
        let typed = checker.check_module(&file);
        let codes = checker.errors.iter().map(|e| e.code()).collect();
        (typed, codes)
    }

    /// A closure's captures, by name, and the kind of its reason.
    type ClosureCaptures = (Vec<(String, CaptureMode)>, Option<OwnershipReasonKind>);

    /// The captures of every closure of function `name`, in creation order.
    fn closures(file: &TypedFile, name: &str) -> Vec<ClosureCaptures> {
        let body = file
            .bodies
            .iter()
            .find(|(_, body)| body.owner.name == name)
            .map(|(_, body)| body)
            .unwrap_or_else(|| panic!("no body {}", name));
        body.expressions
            .iter()
            .filter_map(|(_, e)| match &e.kind {
                ExpressionKind::Closure {
                    captures,
                    ownership_reason,
                    ..
                } => Some((
                    captures
                        .iter()
                        .map(|c| (body.locals[c.local].name.clone(), c.mode))
                        .collect(),
                    ownership_reason.as_ref().map(|r| r.kind.clone()),
                )),
                _ => None,
            })
            .collect()
    }

    use CaptureMode::{Borrowed, Copied, Moved};

    fn modes(file: &TypedFile, name: &str) -> Vec<Vec<CaptureMode>> {
        closures(file, name)
            .into_iter()
            .map(|(captures, _)| captures.into_iter().map(|(_, mode)| mode).collect())
            .collect()
    }

    const PRELUDE: &str = "struct Button { val onClick: () -> Int } struct Buffer : Clone { val inner: Inner } struct Inner : Clone { val n: Int } fun greet(s: &Buffer): Int = 1\nenum Action { Run(() -> Int), Stop }\nfun greet(s: &String): Int = 1\nfun store(f: escaping () -> Int): Int = 1\ninline fun run(f: () -> Int): Int = f()\nfun <T> keep(x: T): T = x\n";
    const PRELUDE_BUFFER: &str = "struct Button { val onClick: () -> Int } struct Buffer { val n: Int }\nenum Action { Run(() -> Int), Stop }\nfun greet(s: &Buffer): Int = 1\nfun store(f: escaping () -> Int): Int = 1\ninline fun run(f: () -> Int): Int = f()\nfun <T> keep(x: T): T = x\n";

    fn checked(body: &str) -> TypedFile {
        let (file, codes) = check(&format!("{}{}", PRELUDE, body));
        assert!(codes.is_empty(), "{:?} for {}", codes, body);
        file
    }

    /// D7 of `composable-arguments-outlive` + Reconciliation Finding 1 of `shared-function-values`:
    /// a closure the composition keeps shares shared values (`String`, classes, states, functions),
    /// copies a `Copy` path of `val` fields, and falls back to a pointer only for a durable
    /// non-shared struct field until Group 7 removes `CaptureMode::Pointer`.
    #[test]
    fn kept_closures_take_pointers_copies_and_moves() {
        let file = checked(
            "struct Pair { val left: Int, val right: Int }\n\
             struct Todo { val id: Int, val title: String, val pair: Pair }\n\
             fun look(todo: &Todo) {}\n\
             fun peek(pair: &Pair) {}\n\
             fun say(s: &String) {}\n\
             compose fun Show(onClick: &() -> Unit) {}\n\
             compose fun a(todo: &Todo) { Show { say(todo.title) } }\n\
             compose fun p(todo: &Todo) { Show { peek(todo.pair) } }\n\
             compose fun d(todo: &Todo) { Show { look(todo) } }\n\
             compose fun b(todo: &Todo) { Show { println(todo.id) } }\n\
             compose fun c(todo: &Todo) { val s = \"x\" + todo.title; Show { say(s) } }\n",
        );
        for (name, captured, mode) in [
            ("a", "todo", CaptureMode::Share),
            ("p", "todo", CaptureMode::Pointer),
            ("b", "todo", CaptureMode::Copied),
            ("c", "s", CaptureMode::Share),
            // A durable reference is copied whole: its copy is the address.
            ("d", "todo", CaptureMode::Copied),
        ] {
            let found = closures(&file, name);
            assert_eq!(found.len(), 1, "{}", name);
            let (captures, reason) = &found[0];
            assert_eq!(captures, &vec![(captured.to_string(), mode)], "{}", name);
            assert_eq!(
                reason,
                &Some(OwnershipReasonKind::KeptByComposition),
                "{}",
                name
            );
        }
    }

    #[test]
    fn every_owning_position_owns() {
        let file = checked(
            "fun a(s: Buffer): () -> Int = { greet(s) }\n\
             fun b(s: Buffer): Button = Button({ greet(s) })\n\
             fun c(s: Buffer): Action = Action.Run({ greet(s) })\n\
             fun d(s: Buffer): Int { val h = Heap({ greet(s) }); return 1 }\n\
             fun e(slot: &mut (() -> Int), s: Buffer) { *slot = { greet(s) } }\n\
             fun f(s: Buffer): Int = store { greet(s) }\n\
             fun g(s: Buffer): Int = keep({ greet(s) })()\n\
             fun h(s: Buffer): () -> Int { return { greet(s) } }\n\
             fun i(n: Int, p: () -> Int = { n }): Int = p()\n",
        );
        for name in ["a", "b", "c", "d", "e", "f", "g", "h", "i"] {
            let found = closures(&file, name);
            assert_eq!(found.len(), 1, "{}", name);
            let (captures, reason) = &found[0];
            let expected_mode = if name == "i" { Copied } else { Moved };
            assert!(
                captures.iter().all(|(_, mode)| *mode == expected_mode),
                "{}: {:?}",
                name,
                captures
            );
            assert_eq!(
                reason.as_ref(),
                Some(&OwnershipReasonKind::NotInlineArgument),
                "{}",
                name
            );
        }
    }

    #[test]
    fn a_closure_reached_through_locals_a_nullable_and_an_elvis() {
        let file = checked(
            "fun f(s: Buffer): Button { val h = { greet(s) }; val k: (() -> Int)? = h; return Button(k ?: { 0 }) }\n",
        );
        assert_eq!(modes(&file, "f"), vec![vec![Moved], vec![]]);
        let (_, reason) = &closures(&file, "f")[0];
        assert_eq!(reason, &Some(OwnershipReasonKind::NotInlineArgument));
    }

    #[test]
    fn a_nested_closure_captured_by_an_escaping_one() {
        let file = checked(
            "fun f(s: Buffer): () -> Int { val inner = { greet(s) }; return { inner() + 1 } }\n",
        );
        let found = closures(&file, "f");
        assert_eq!(found[0].0, vec![("s".to_string(), Moved)]);
        assert_eq!(found[0].1, Some(OwnershipReasonKind::NotInlineArgument));
        assert_eq!(found[1].0, vec![("inner".to_string(), CaptureMode::Share)]);
    }

    #[test]
    fn inline_and_non_inline_positions_decide_borrowing() {
        let file = checked(
            "inline fun <T> remember(calc: () -> T): T = calc()\n\
             fun plain(f: () -> Int): Int = f()\n\
             inline fun withMods(a: () -> Int, noinline b: () -> Int, crossinline c: () -> Int): Int = a() + b() + c()\n\
             fun take(s: String) {}\n\
             fun f(s: String) {\n\
                 run { greet(s) }\n\
                 remember { greet(s) }\n\
                 plain { greet(s) }\n\
                 withMods({ greet(s) }, { greet(s) }, { greet(s) })\n\
                 withMods(b = { greet(s) }, c = { greet(s) }, a = { greet(s) })\n\
                 take(s)\n\
             }\n",
        );
        assert_eq!(
            modes(&file, "f"),
            vec![
                vec![Borrowed],
                vec![Borrowed],
                vec![CaptureMode::Share],
                vec![Borrowed],
                vec![CaptureMode::Share],
                vec![CaptureMode::Share],
                vec![CaptureMode::Share],
                vec![CaptureMode::Share],
                vec![Borrowed],
            ]
        );
    }

    #[test]
    fn a_bound_lambda_passed_to_inline_owns_its_captures() {
        let file = checked(
            "fun take(s: String) {}\nfun f(s: String) { val g = { greet(s) }; take(s); run(g) }\n",
        );
        assert_eq!(modes(&file, "f"), vec![vec![CaptureMode::Share]]);
    }

    #[test]
    fn a_variable_that_may_escape_owns_every_closure_stored_in_it() {
        let file = checked(
            "fun f(s: Buffer): Int { var h = { greet(s) }; h(); h = { 0 }; store(h); return 1 }\n",
        );
        assert_eq!(modes(&file, "f"), vec![vec![Moved], vec![]]);
        assert_eq!(
            closures(&file, "f")[0].1,
            Some(OwnershipReasonKind::NotInlineArgument)
        );
    }

    #[test]
    fn a_closure_assigned_to_a_local_owns_every_capture() {
        let file = checked(
            "fun f(): Int { var count = 0; var h: () -> Int = { 0 }; var i = 0; while (i < 3) { val s = Buffer(Inner(1)); h = { count += 1; greet(s) }; i += 1 }; h(); return count }\n",
        );
        let found = closures(&file, "f");
        assert_eq!(
            found[1].0,
            vec![
                ("count".to_string(), CaptureMode::Cell),
                ("s".to_string(), Moved),
            ]
        );
        assert_eq!(found[1].1, Some(OwnershipReasonKind::NotInlineArgument));
    }

    #[test]
    fn a_loop_binding_stored_outside_its_loop_is_owned() {
        let file = checked(
            "fun f(): Int { var h: () -> Int = { 0 }; for (i in 0..3) { h = { i + 1 } }; return h() }\n",
        );
        assert_eq!(modes(&file, "f"), vec![vec![], vec![Copied]]);
    }

    #[test]
    fn reassigned_variables_in_a_cycle_share_their_extent() {
        let file = checked(
            "fun f(c: Bool): Int { var a: () -> Int = { 0 }; if (c) { val s = Buffer(Inner(1)); var b: () -> Int = { greet(s) }; b = a; a = b }; return a() }\n",
        );
        // `{ greet(s) }` reaches `b`, then `a`, declared outside the block of `s`.
        assert_eq!(modes(&file, "f"), vec![vec![], vec![Moved]]);
    }

    #[test]
    fn a_closure_stored_outside_through_another_closure() {
        let file = checked(
            "fun f(c: Bool): Int { var h: () -> Int = { 0 }; if (c) { val s = Buffer(Inner(1)); val g = { greet(s) }; h = { g() } }; return h() }\n",
        );
        // The outer closure shares `g`, which outlives its block, so `g` owns `s`.
        assert_eq!(
            modes(&file, "f"),
            vec![vec![], vec![Moved], vec![CaptureMode::Share]]
        );
    }

    /// The captures of every closure of function `name`, as their paths' text and modes.
    fn paths(file: &TypedFile, name: &str) -> Vec<Vec<(String, CaptureMode)>> {
        let body = file
            .bodies
            .iter()
            .find(|(_, body)| body.owner.name == name)
            .map(|(_, body)| body)
            .unwrap_or_else(|| panic!("no body {}", name));
        body.expressions
            .iter()
            .filter_map(|(_, e)| match &e.kind {
                ExpressionKind::Closure { captures, .. } => Some(
                    captures
                        .iter()
                        .map(|c| {
                            let local = &body.locals[c.local];
                            (c.path_text(&local.name, &local.ty, &file.types), c.mode)
                        })
                        .collect(),
                ),
                _ => None,
            })
            .collect()
    }

    fn path_list(found: &[(String, CaptureMode)]) -> Vec<(&str, CaptureMode)> {
        found
            .iter()
            .map(|(path, mode)| (path.as_str(), *mode))
            .collect()
    }

    const PATH_TYPES: &str = "struct P { var x: Int, var y: Int }\nstruct Q { val p: P, val n: Int }\nstruct Todo { val id: Int, val title: String }\nstruct Cell { val inner: Heap<P> }\nstruct Bag { val items: List<Int>, val tag: P? }\nstruct Counter { var n: Int, val label: String }\nfun size(p: &P): Int = p.x\n";

    fn checked_paths(body: &str) -> TypedFile {
        checked(&format!("{}{}", PATH_TYPES, body))
    }

    #[test]
    fn a_closure_captures_the_fields_it_uses() {
        let file =
            checked_paths("fun f(): Int { var p = P(1, 2); return run { p.y + p.x + p.y } }\n");
        assert_eq!(
            path_list(&paths(&file, "f")[0]),
            vec![("p.x", Borrowed), ("p.y", Borrowed)]
        );
    }

    #[test]
    fn a_use_of_the_whole_binding_subsumes_its_paths() {
        let file = checked_paths(
            "fun f(q: Q): Int = run { q.p.x + size(q.p) + q.n }\nfun g(q: Q): Int = run { q.n + size(q.p) + q.p.y + q.p.x }\nfun h(q: Q): Int = run { q.p.x + q.n + measure(q) }\nfun measure(q: &Q): Int = 1\n",
        );
        for name in ["f", "g"] {
            assert_eq!(
                path_list(&paths(&file, name)[0]),
                vec![("q.p", Borrowed), ("q.n", Borrowed)],
                "{}",
                name
            );
        }
        assert_eq!(path_list(&paths(&file, "h")[0]), vec![("q", Borrowed)]);
    }

    #[test]
    fn paths_go_through_val_references_and_boxes() {
        let file = checked_paths(
            "fun f(t: &Todo, c: &Cell, r: &Int): Int = run { t.id + c.inner.x + r }\n",
        );
        assert_eq!(
            path_list(&paths(&file, "f")[0]),
            vec![
                ("t.id", Borrowed),
                ("c.inner.x", Borrowed),
                ("*r", Borrowed)
            ]
        );
    }

    #[test]
    fn paths_stop_at_indices_safe_navigations_states_and_other_references() {
        let file = checked_paths(
            "fun f(b: &Bag, i: Int, rr: &&P): Int = run { b.items[i] + (b.tag?.x ?: 0) + rr.x }\nfun g(a: &Todo): Int { var r = a; return run { r.id } }\nfun h(s: MutableState<Int>, t: &Todo): Int = run { s.value + t.id }\n",
        );
        assert_eq!(
            path_list(&paths(&file, "f")[0]),
            vec![
                ("b.items", Borrowed),
                ("b.tag", Borrowed),
                ("i", Borrowed),
                ("*rr", Borrowed)
            ]
        );
        assert_eq!(path_list(&paths(&file, "g")[0]), vec![("r", Borrowed)]);
        assert_eq!(
            path_list(&paths(&file, "h")[0]),
            vec![("s", Borrowed), ("t.id", Borrowed)]
        );
    }

    #[test]
    fn owning_closures_copy_the_paths_they_can() {
        let file = checked_paths(
            "fun a(t: &Todo): Button = Button({ t.id * 2 })\n\
             fun b(r: &Int): () -> Int = { r }\n\
             fun c(u: Todo): Button = Button({ u.id + 1 })\n\
             fun d(c: Counter): Button = Button({ c.n })\n\
             fun e(u: Todo): () -> Int = { u.title.length + u.id }\n",
        );
        assert_eq!(path_list(&paths(&file, "a")[0]), vec![("t.id", Copied)]);
        assert_eq!(path_list(&paths(&file, "b")[0]), vec![("*r", Copied)]);
        assert_eq!(path_list(&paths(&file, "c")[0]), vec![("u.id", Copied)]);
        // A `var` field may be written through any path, so it is not copied (D7 of
        // `mutable-fields-through-references`).
        assert_eq!(path_list(&paths(&file, "d")[0]), vec![("c", Moved)]);
        // A string path of `val` steps is shared, as a `Copy` one is copied (D10 of
        // `strings-as-objects`).
        assert_eq!(
            path_list(&paths(&file, "e")[0]),
            vec![("u.id", Copied), ("u.title", CaptureMode::Share)]
        );
        // Paths through `&var` or `&mut` widen to the reference itself, which an owning lambda
        // rejects with `E4037` (`shared-function-values` D5).
        let (_, codes) = check(&format!(
            "{}{}fun g(c: &Counter): () -> Int = {{ c.n }}\n",
            PRELUDE, PATH_TYPES
        ));
        assert_eq!(codes, vec!["E4037"]);
        let (_, codes) = check(&format!(
            "{}{}fun h(t: &mut Todo): () -> Int = {{ t.id }}\n",
            PRELUDE, PATH_TYPES
        ));
        assert_eq!(codes, vec!["E4037"]);
    }

    #[test]
    fn widened_captures_record_the_path_and_why() {
        use prism_typed_tree::{CaptureProjection, WideningReason};
        let file = checked_paths(
            "fun e(q: Q): () -> Int = { size(q.p) }\n\
             fun g(c: Counter): () -> Int = { c.n }\n",
        );
        let widening = |name: &str| {
            let (_, body) = file
                .bodies
                .iter()
                .find(|(_, body)| body.owner.name == name)
                .unwrap();
            body.expressions
                .iter()
                .find_map(|(_, e)| match &e.kind {
                    ExpressionKind::Closure { captures, .. } => captures[0].widened.clone(),
                    _ => None,
                })
                .expect("a widened capture")
        };
        let found = widening("e");
        assert_eq!(found.projections, vec![CaptureProjection::Field(0)]);
        assert_eq!(found.reason, WideningReason::NotCopy);
        assert_eq!(widening("g").reason, WideningReason::VariableField);
    }

    /// Closures are listed inner first, in the order their nodes were built.
    #[test]
    fn nested_closures_take_their_children_s_paths() {
        let file = checked_paths(
            "fun f(t: &Todo): Int = run { store { t.id } }\nfun g(u: Todo): Int = run { store { u.id } }\nfun h(t: &Todo): Int = run { t.title.length + store { t.id } }\n",
        );
        assert_eq!(
            paths(&file, "f")
                .iter()
                .map(|c| path_list(c))
                .collect::<Vec<_>>(),
            vec![vec![("t.id", Copied)], vec![("t.id", Borrowed)]]
        );
        assert_eq!(
            paths(&file, "g")
                .iter()
                .map(|c| path_list(c))
                .collect::<Vec<_>>(),
            vec![vec![("u.id", Copied)], vec![("u.id", Borrowed)]]
        );
        assert_eq!(
            paths(&file, "h")
                .iter()
                .map(|c| path_list(c))
                .collect::<Vec<_>>(),
            vec![
                vec![("t.id", Copied)],
                vec![("t.id", Borrowed), ("t.title", Borrowed)]
            ]
        );
    }

    #[test]
    fn a_var_read_through_a_path_is_refused_naming_the_path() {
        let (file, codes) = check(&format!(
            "{}{}fun f(): Button {{ var p = P(1, 2); val b = Button({{ p.x }}); p = P(2, 3); return b }}\n",
            PRELUDE, PATH_TYPES
        ));
        assert_eq!(codes, vec!["E4028"]);
        assert_eq!(path_list(&paths(&file, "f")[0]), vec![("p", Borrowed)]);
    }

    #[test]
    fn captures_that_cannot_be_taken_by_value() {
        // A written `var` of word form (`Int`) gets a cell; an unwritten `var` is copied; a
        // written `var` of struct type (`Buffer`, no word form) still reports `E4028`.
        let file = checked(
            "fun cell(): Button { var n = 1; val b = Button({ n }); n = 2; return b }\n\
             fun unwritten(): Button { var n = 1; return Button({ n }) }\n",
        );
        assert_eq!(modes(&file, "cell"), vec![vec![CaptureMode::Cell]]);
        assert_eq!(modes(&file, "unwritten"), vec![vec![Copied]]);
        let (_, codes) = check(&format!(
            "{}fun f(): Button {{ var s = Buffer(Inner(1)); val b = Button({{ greet(s) }}); s = Buffer(Inner(2)); return b }}\n",
            PRELUDE
        ));
        assert_eq!(codes, vec!["E4028"]);
        let (_, codes) = check(&format!(
            "{}fun f(s: Buffer): Int = run {{ store {{ greet(s) }} }}\n",
            PRELUDE_BUFFER
        ));
        assert_eq!(codes, vec!["E4028"]);
        let (_, codes) = check(&format!(
            "{}fun g(a: Buffer, p: () -> Int = {{ greet(a) }}): Int = p()\n",
            PRELUDE_BUFFER
        ));
        assert_eq!(codes, vec!["E4028"]);
        let file = checked("fun h(n: Int): Int = run { store { n } }\n");
        assert_eq!(modes(&file, "h"), vec![vec![Copied], vec![Borrowed]]);
    }
}

/// The cost of deciding captures (D2 of `escaping-closures`) on generated bodies of growing
/// size: thousands of closures, locals and reassigned `var`s in one function, some escaping,
/// some kept past a block, some reassigned in cycles, and field paths through references and
/// boxes, borrowed, copied and taken from nested closures (`path-captures`), and callbacks given
/// to a function-reference parameter. It reports the pass's time against the
/// whole check of the file and the growth from one size to the next. It is ignored by default;
/// run it on a release build with
///
/// ```text
/// cargo test --release -p prism-typechecker capture_decision_timing -- --ignored --nocapture
/// ```
///
/// With `PRISM_ASSERT_TIMING=1` it fails when the pass takes over a fifth of the check, or grows
/// more than twice as fast as the body. The generated bodies are far denser in closures than
/// real code (three closures per four statements); on them the pass took 10% to 14% of the
/// check, growing like the body (design, "Risks / Trade-offs").
#[cfg(test)]
mod timing {
    use super::{decide_captures, BodyKind};
    use crate::checker::TypeChecker;
    use prism_typed_tree::{Capture, CaptureMode, ExpressionKind};
    use std::collections::HashSet;
    use std::fmt::Write;
    use std::time::{Duration, Instant};

    fn generate(n: usize) -> String {
        let mut body = String::from("    var count = 0\n");
        for i in 0..n {
            writeln!(body, "    val s{i} = \"x\"").unwrap();
            writeln!(body, "    var h{i}: () -> Int = {{ 0 }}").unwrap();
            writeln!(
                body,
                "    if (c) {{ val t{i} = \"y\"; h{i} = {{ count += 1; greet(t{i}) }} }}"
            )
            .unwrap();
            writeln!(body, "    run {{ greet(s{i}) }}").unwrap();
            // Field paths, through references and boxes, borrowed and copied (`path-captures`).
            writeln!(body, "    val p{i} = P({i}, {i}, Heap(R({i})))").unwrap();
            writeln!(body, "    run {{ p{i}.x + p{i}.inner.z + t.id }}").unwrap();
            writeln!(body, "    store {{ p{i}.y + t.id + r + run {{ p{i}.x }} }}").unwrap();
            // Callbacks given to a function-reference parameter of a plain function, temporaries
            // of their statement that borrow their captures.
            writeln!(
                body,
                "    keep {{ t.done.value = true; st.value += {i}; println(r) }}"
            )
            .unwrap();
            if i % 2 == 0 {
                writeln!(body, "    val k{i} = {{ greet(s{i}) }}").unwrap();
                writeln!(body, "    var a{i}: () -> Int = k{i}").unwrap();
                writeln!(body, "    var b{i}: () -> Int = {{ 1 }}").unwrap();
                writeln!(body, "    b{i} = a{i}").unwrap();
                writeln!(body, "    a{i} = b{i}").unwrap();
                writeln!(body, "    store(a{i})").unwrap();
            }
        }
        format!(
            "struct R {{ val z: Int }}\nstruct P {{ val x: Int, val y: Int, val inner: Heap<R> }}\nstruct Todo {{ val id: Int, val done: MutableState<Bool> }}\nfun greet(s: &String): Int = 1\nfun store(f: escaping () -> Int): Int = 1\ninline fun keep(f: () -> Unit) {{}}\ninline fun run(f: () -> Int): Int = f()\nfun f(c: Bool, t: &Todo, r: &Int, st: &MutableState<Int>) {{\n{body}}}\n"
        )
    }

    fn measure(n: usize) -> (Duration, Duration) {
        let source = generate(n);
        let file = prism_parser::parse_source(&source).expect("parses");
        let mut checker = TypeChecker::new(None, "main").with_library_imports();
        let start = Instant::now();
        let mut typed = checker.check_module(&file);
        let check = start.elapsed();
        assert!(checker.errors.is_empty(), "{:?}", &checker.errors[..1]);
        let types = typed.types.clone();
        // The pass's input as the checker builds it: each closure's captured bindings, whole and
        // borrowed, once each in first-use order.
        for (_, body) in typed.bodies.iter_mut() {
            for (_, expression) in body.expressions.iter_mut() {
                if let ExpressionKind::Closure { captures, .. } = &mut expression.kind {
                    let mut seen = HashSet::new();
                    captures.retain(|capture| seen.insert(capture.local));
                    for capture in captures.iter_mut() {
                        *capture =
                            Capture::whole(capture.local, capture.span, CaptureMode::Borrowed);
                    }
                }
            }
        }
        let start = Instant::now();
        for (_, body) in typed.bodies.iter_mut() {
            decide_captures(body, &types, BodyKind::Function, None);
        }
        (start.elapsed(), check)
    }

    #[test]
    #[ignore = "a benchmark: run it on a release build with --ignored --nocapture"]
    fn capture_decision_timing() {
        let assert = std::env::var("PRISM_ASSERT_TIMING").is_ok_and(|value| value == "1");
        let mut previous: Option<Duration> = None;
        for n in [1000, 2000, 4000, 8000] {
            let (pass, check) = measure(n);
            let share = pass.as_secs_f64() / check.as_secs_f64();
            let growth = previous.map(|p| pass.as_secs_f64() / p.as_secs_f64().max(1e-9));
            println!(
                "captures n={n:5}: pass {:8.3} ms, check {:9.3} ms, share {:5.1}%{}",
                pass.as_secs_f64() * 1000.0,
                check.as_secs_f64() * 1000.0,
                share * 100.0,
                growth.map_or(String::new(), |g| format!(", growth x{g:.2}"))
            );
            if assert {
                assert!(
                    share < 0.2,
                    "the capture pass takes {:.1}% of the check",
                    share * 100.0
                );
                if let Some(growth) = growth {
                    assert!(
                        growth < 4.0 || pass < Duration::from_millis(5),
                        "the capture pass grows x{growth:.2} when the body doubles"
                    );
                }
            }
            previous = Some(pass);
        }
    }

    #[test]
    fn part_closure_recognition_for_try_interface_and_delegated_properties() {
        let check_parts = |source: &str| -> Vec<(String, bool)> {
            let file = prism_parser::parse_source(source).expect("parses");
            let mut checker = TypeChecker::new(None, "main").with_library_imports();
            let typed = checker.check_module(&file);
            assert!(
                checker.errors.is_empty(),
                "unexpected errors: {:?}",
                checker.errors
            );
            let mut out = Vec::new();
            for (_, body) in typed.bodies.iter() {
                for (_, expr) in body.expressions.iter() {
                    if let ExpressionKind::Closure { is_part, .. } = expr.kind {
                        out.push((body.owner.name.clone(), is_part));
                    }
                }
            }
            out
        };

        // Delegated property on `this` (`var cb by Del()`) must NOT be marked as a part closure.
        let delegated = check_parts(
            "class Del {\n\
                 var f: () -> Unit = {}\n\
                 operator fun getValue(thisRef: Any?, p: Any?): () -> Unit = f\n\
                 operator fun setValue(thisRef: Any?, p: Any?, v: () -> Unit) { f = v }\n\
             }\n\
             class Owner {\n\
                 var n: Int = 0\n\
                 var cb: () -> Unit by Del()\n\
                 fun attach() { this.cb = { n += 1 } }\n\
             }\n",
        );
        assert!(
            delegated
                .iter()
                .any(|(name, is_part)| name == "attach" && !is_part),
            "delegated property setter must not produce a part closure: {delegated:?}"
        );

        // `try` / `finally` written to `this.p` MUST be marked as a part closure.
        let try_expr = check_parts(
            "class Model {\n\
                 var n: Int = 0\n\
                 var p: () -> Unit = {}\n\
                 fun set() {\n\
                     p = try { ({ n += 1 }) } finally { n += 0 }\n\
                 }\n\
             }\n",
        );
        assert!(
            try_expr
                .iter()
                .any(|(name, is_part)| name == "set" && *is_part),
            "try expression tail must be a part closure: {try_expr:?}"
        );

        // Interface default method writing `this.cb = { ping() }` MUST be a part closure.
        let iface = check_parts(
            "interface HasCb {\n\
                 var cb: () -> Unit\n\
                 fun ping()\n\
                 fun install() { this.cb = { ping() } }\n\
             }\n",
        );
        assert!(
            iface
                .iter()
                .any(|(name, is_part)| name == "install" && *is_part),
            "interface default method setter must produce a part closure: {iface:?}"
        );
    }
}
