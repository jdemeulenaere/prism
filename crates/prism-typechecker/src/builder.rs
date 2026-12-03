//! Building the typed tree while checking (D1 of `typed-tree`).
//!
//! A [`BodyBuilder`] holds the arenas of the body being checked, the closures open at the
//! current point (to record their captures, D11) and the loops open at the current point (to
//! name the target of a `break` or `continue`, D9). A [`FileBuilder`] collects the bodies and
//! items of the file as they are checked, which is not source order when a declaration is
//! inferred on demand.

use crate::flow::FlowFacts;
use prism_ast::Span;
use prism_typed_tree::{
    Arena, Body, BodyId, Callee, Capture, CaptureMode, DeclarationPath, Expression, ExpressionId,
    ExpressionKind, Item, Local, LocalId, Statement, StatementId, StatementKind, Type,
};
use std::collections::{HashMap, HashSet};

/// A closure whose body is being checked.
struct OpenClosure {
    /// The number of bindings that existed when the closure opened: a binding below it belongs
    /// to an enclosing scope, so using it is a capture.
    first_local: usize,
    captures: Vec<Capture>,
    /// The bindings in `captures`, so that recording a use does not cost the captures.
    captured: HashSet<LocalId>,
    /// The label a `return@label` names the closure by: the name of the function the lambda is
    /// passed to, when it is passed to one.
    label: Option<String>,
}

/// The arenas of the body being checked, and its open closures and loops.
pub(crate) struct BodyBuilder {
    body: Body,
    closures: Vec<OpenClosure>,
    /// The loops enclosing the current point, innermost last. A closure body starts with none,
    /// since a jump cannot leave a closure.
    pub(crate) loops: Vec<StatementId>,
    /// Whether a `break` or a `continue` targets each loop being checked, innermost last
    /// (D6 of `smart-casts`).
    pub(crate) loop_jumps: Vec<LoopJumps>,
    /// The number of closures opened in the body, so that a body without any skips deciding
    /// captures.
    opened_closures: usize,
    /// Whether the body contains a non-builtin composable call, so that a body without any skips
    /// deciding argument durability (`durability.rs`).
    has_composable_calls: bool,
    /// The element places reached through a shared `get` returning a borrow, by their
    /// dereference node, which a write switches to the `mut` `get` (D9 of
    /// `operator-conventions`).
    pub(crate) accessor_places: HashMap<ExpressionId, AccessorPlace>,
    /// The span of each index through a `get` operator, whose element is not a list's, so a
    /// move out of it suggests no `removeAt` (`E4017`).
    pub(crate) accessor_index_spans: HashSet<Span>,
    /// The spans of the member accesses that read a property with a getter (D6 of
    /// `core-library-in-prism`): calls, whose results are temporaries rather than fields, so
    /// moving one moves nothing out of its receiver.
    pub(crate) property_read_spans: HashSet<Span>,
    /// The spans of reads of delegated locals and delegated class properties, with their declared
    /// names, so smart-cast diagnostics explain why a delegated property is not narrowed (D3 of
    /// `property-delegation`).
    pub(crate) delegated_read_spans: HashMap<Span, String>,
    /// The spans of reads of `@Weak` locals and `@Weak` class properties, with their display
    /// names, so smart-cast diagnostics explain why a `@Weak` reference is not narrowed
    /// (`weak-references` D2).
    pub(crate) weak_read_spans: HashMap<Span, String>,
    /// Delegated locals declared in this body (`val`/`var x by e`), indexed by the id stored in
    /// `SymbolKind::Variable::delegated` (D2 of `property-delegation`).
    pub(crate) delegated_locals: Vec<crate::checker::delegation::DelegatedLocal>,
    /// The receivers `super` stands for: `this` as a supertype, whose members' calls and
    /// reads never dispatch (D9 of `interfaces-and-inheritance`).
    pub(crate) super_receivers: HashSet<ExpressionId>,
    /// What the body's tests prove about its stable paths at the current point (`smart-casts`).
    /// It lives here so that it is reset and swapped with the body it describes.
    pub(crate) flow: FlowFacts,
}

/// The jumps that target a loop.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LoopJumps {
    pub(crate) breaks: bool,
    pub(crate) continues: bool,
}

/// An element place `a[i]` reached through a shared `get` operator returning a borrow:
/// `Deref(Temporary(call))` (D9 of `operator-conventions`).
#[derive(Debug, Clone)]
pub(crate) struct AccessorPlace {
    pub(crate) temporary: ExpressionId,
    pub(crate) call: ExpressionId,
    /// The `mut` `get` a write calls instead, if the indexed type has one agreeing with the
    /// shared one.
    pub(crate) mutable: Option<MutableAccessor>,
    /// Whether the indexed value is a mutable place, so that the `mut` `get` may be called.
    pub(crate) writable: bool,
    /// The help of a write when there is none: the declaration it needs (`operator mut fun
    /// Bag.get(index: Int): &mut Item`), or how a disagreeing one must change.
    pub(crate) needed: String,
}

/// The `mut` `get` an accessor place switches to: its path, parameters as a call records
/// them (`this` a `&mut` borrow first), type arguments and result.
#[derive(Debug, Clone)]
pub(crate) struct MutableAccessor {
    pub(crate) path: DeclarationPath,
    pub(crate) parameters: Vec<(Option<String>, Type)>,
    pub(crate) type_arguments: Vec<Type>,
    pub(crate) result: Type,
}

impl BodyBuilder {
    pub(crate) fn new(owner: DeclarationPath) -> Self {
        Self {
            body: Body::new(owner),
            closures: Vec::new(),
            loops: Vec::new(),
            loop_jumps: Vec::new(),
            opened_closures: 0,
            has_composable_calls: false,
            accessor_places: HashMap::new(),
            accessor_index_spans: HashSet::new(),
            property_read_spans: HashSet::new(),
            delegated_read_spans: HashMap::new(),
            weak_read_spans: HashMap::new(),
            delegated_locals: Vec::new(),
            super_receivers: HashSet::new(),
            flow: FlowFacts::new(),
        }
    }

    /// Adds an expression node.
    pub(crate) fn add(&mut self, kind: ExpressionKind, ty: Type, span: Span) -> ExpressionId {
        if let ExpressionKind::Call(call) = &kind {
            if call.is_compose && !matches!(call.callee, Callee::Builtin(_)) {
                self.has_composable_calls = true;
            }
        }
        self.body.expressions.alloc(Expression { kind, ty, span })
    }

    /// Replaces node `id`, keeping its id: a node that a parent wraps or joins becomes the
    /// parent (D3).
    pub(crate) fn replace(&mut self, id: ExpressionId, kind: ExpressionKind, ty: Type, span: Span) {
        if let ExpressionKind::Call(call) = &kind {
            if call.is_compose && !matches!(call.callee, Callee::Builtin(_)) {
                self.has_composable_calls = true;
            }
        }
        self.body.expressions[id] = Expression { kind, ty, span };
    }

    pub(crate) fn expression_mut(&mut self, id: ExpressionId) -> &mut Expression {
        &mut self.body.expressions[id]
    }

    pub(crate) fn kind(&self, id: ExpressionId) -> &ExpressionKind {
        &self.body.expressions[id].kind
    }

    pub(crate) fn type_of(&self, id: ExpressionId) -> &Type {
        &self.body.expressions[id].ty
    }

    pub(crate) fn span_of(&self, id: ExpressionId) -> Span {
        self.body.expressions[id].span
    }

    pub(crate) fn add_statement(&mut self, kind: StatementKind, span: Span) -> StatementId {
        self.body.statements.alloc(Statement { kind, span })
    }

    /// Allocates a statement whose kind is set later with [`Self::set_statement`]: a loop, which
    /// its body's jumps name before the loop is complete.
    pub(crate) fn reserve_statement(&mut self, span: Span) -> StatementId {
        let placeholder = StatementKind::Expression {
            value: ExpressionId(u32::MAX),
        };
        self.add_statement(placeholder, span)
    }

    pub(crate) fn set_statement(&mut self, id: StatementId, kind: StatementKind) {
        self.body.statements[id].kind = kind;
    }

    /// The number of closures open at the current point.
    pub(crate) fn closure_depth(&self) -> usize {
        self.closures.len()
    }

    pub(crate) fn add_local(&mut self, local: Local) -> LocalId {
        self.body.locals.alloc(local)
    }

    /// Records a use of binding `id` at `span`: a capture of every open closure the binding is
    /// older than, once per closure, in first-use order (D11).
    pub(crate) fn use_local(&mut self, id: LocalId, span: Span) {
        for closure in &mut self.closures {
            if (id.0 as usize) < closure.first_local && closure.captured.insert(id) {
                closure
                    .captures
                    .push(Capture::whole(id, span, CaptureMode::Borrowed));
            }
        }
    }

    /// Whether binding `id` is older than the innermost open closure, so that the closure
    /// captures it, and borrows it, when it uses it (D11 of `borrowck-exclusivity`).
    pub(crate) fn is_capture(&self, id: LocalId) -> bool {
        self.closures
            .last()
            .is_some_and(|closure| (id.0 as usize) < closure.first_local)
    }

    /// Whether the body has a closure or function adapter that `captures.rs` inspects.
    pub(crate) fn has_closures(&self) -> bool {
        self.opened_closures > 0
    }

    /// Notes that the body contains a function adapter so `decide_captures` inspects inline
    /// parameter sites even when no closure literal is written in this body.
    pub(crate) fn note_adapter(&mut self) {
        self.opened_closures += 1;
    }

    /// Whether the body contains a non-builtin composable call.
    pub(crate) fn has_composable_calls(&self) -> bool {
        self.has_composable_calls
    }

    /// Whether the current point is inside a closure of the body.
    pub(crate) fn in_closure(&self) -> bool {
        !self.closures.is_empty()
    }

    /// The label of the innermost open closure (`forEach` in `xs.forEach { ... }`).
    pub(crate) fn closure_label(&self) -> Option<&str> {
        self.closures.last()?.label.as_deref()
    }

    pub(crate) fn open_closure(&mut self, label: Option<String>) {
        self.opened_closures += 1;
        self.closures.push(OpenClosure {
            first_local: self.body.locals.len(),
            captures: Vec::new(),
            captured: HashSet::new(),
            label,
        });
    }

    /// Closes the innermost open closure, returning its captures.
    pub(crate) fn close_closure(&mut self) -> Vec<Capture> {
        self.closures
            .pop()
            .map(|closure| closure.captures)
            .unwrap_or_default()
    }

    pub(crate) fn body(&self) -> &Body {
        &self.body
    }

    pub(crate) fn body_mut(&mut self) -> &mut Body {
        &mut self.body
    }

    pub(crate) fn finish(self) -> Body {
        self.body
    }
}

/// The bodies and items of the file, collected as they are checked.
#[derive(Default)]
pub(crate) struct FileBuilder {
    pub(crate) bodies: Arena<BodyId, Body>,
    /// The item of each checked function and top-level `val`, by its declaration's span.
    pub(crate) items: HashMap<Span, Item>,
}
