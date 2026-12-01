//! The initialization pass of a class (D13 of `classes`): one forward walk over the body of
//! its constructor, in the order construction runs it, over two bit sets of stored properties:
//! those every path has initialized, and those some path may have.
//!
//! The walk finds:
//!
//! - a property that some path through construction leaves uninitialized, and a direct read
//!   (`name` or `this.name`) of a property that is not yet initialized on every path: `E4042`;
//! - an assignment to a `val` property that is already or possibly initialized: `E4003`;
//! - the direct reads of properties every path has initialized, which need no check;
//! - the first write of each property, where it is provably the first, which drops no old
//!   value;
//! - whether the object must be zeroed: it need not be when `this` is used for nothing but
//!   such reads and writes until every property is initialized, and nothing that can raise
//!   runs before then, since an error releases the object half constructed (D13 of
//!   `error-unwinding`).
//!
//! A direct access is the field of the constructor's own `this`, outside any closure. Every
//! other use of `this` (a member call, an argument, a capture) lets code the pass does not
//! see read and write the object: from there on a `var` property may have been assigned by it,
//! so only a `val`, which nothing but construction assigns, still has a provable first write.
//!
//! The cost is linear in the constructor's nodes, times the properties over 64 at each
//! join.

use crate::error::TypeError;
use prism_ast::Span;
use prism_typed_tree::{
    Argument, Body, BuiltinFunction, Callee, ExpressionId, ExpressionKind, LocalId, StatementId,
    StatementKind,
};
use std::collections::HashMap;

/// A stored property of the class, by the index of its field.
pub(crate) struct StoredProperty {
    pub name: String,
    pub is_var: bool,
    /// Whether this field is the hidden delegate storage of a delegated property (`by`, D2 of
    /// `property-delegation`): direct reads/writes of `this.<name>` before this field is
    /// definitely initialized report `E4042`.
    pub is_delegated: bool,
    /// Where it is declared.
    pub span: Span,
}

/// What the pass found: the errors, and the marks to write on the tree.
pub(crate) struct Initialization {
    pub errors: Vec<TypeError>,
    /// The checked reads of properties every path has initialized.
    proved_reads: Vec<ExpressionId>,
    /// The assignments that are provably the first write of their property.
    first_writes: Vec<StatementId>,
    /// Whether the object's contents must be zero before construction starts.
    pub(crate) zeroed: bool,
}

/// A set of stored properties.
#[derive(Clone, PartialEq)]
struct Bits(Vec<u64>);

impl Bits {
    fn empty(count: usize) -> Self {
        Bits(vec![0; count.div_ceil(64).max(1)])
    }

    fn contains(&self, index: usize) -> bool {
        self.0[index / 64] & (1 << (index % 64)) != 0
    }

    fn insert(&mut self, index: usize) {
        self.0[index / 64] |= 1 << (index % 64);
    }

    fn intersect(&mut self, other: &Bits) {
        for (word, other) in self.0.iter_mut().zip(&other.0) {
            *word &= other;
        }
    }

    fn union(&mut self, other: &Bits) {
        for (word, other) in self.0.iter_mut().zip(&other.0) {
            *word |= other;
        }
    }
}

/// What is known at a point of the constructor.
#[derive(Clone)]
struct State {
    /// Whether the point can be reached: after a `return`, a `break` or a `continue` nothing
    /// is checked until a join.
    reachable: bool,
    /// The properties every path to the point has initialized.
    definite: Bits,
    /// The properties some path to the point may have initialized.
    maybe: Bits,
    /// Whether `this` was used for more than direct reads and writes on some path.
    escaped: bool,
}

struct Pass<'a> {
    body: &'a Body,
    this: LocalId,
    class_id: &'a prism_typed_tree::NominalId,
    class: &'a str,
    properties: &'a [StoredProperty],
    state: State,
    /// For a property initialized on some paths only, the `if` or `when` whose branches
    /// disagree.
    partial: HashMap<usize, Span>,
    /// The properties whose early read was reported.
    reported: Bits,
    result: Initialization,
}

/// Runs the pass over the constructor body `body` of the class named `class`, whose own
/// object is the local `this` and whose stored properties are `properties`, by field index,
/// from a state where every property is already initialized when `initialized`:
/// the body of a constructor that delegates runs after the constructor it calls (D7 of
/// `class-constructors-and-overloads`), so a `val` it assigns is assigned twice and no write
/// is a first one.
pub(crate) fn check_from(
    body: &Body,
    this: LocalId,
    class_id: &prism_typed_tree::NominalId,
    class: &str,
    properties: &[StoredProperty],
    initialized: bool,
) -> Initialization {
    let mut pass = Pass {
        body,
        this,
        class_id,
        class,
        properties,
        state: State {
            reachable: true,
            definite: Bits::empty(properties.len()),
            maybe: Bits::empty(properties.len()),
            escaped: false,
        },
        partial: HashMap::new(),
        reported: Bits::empty(properties.len()),
        result: Initialization {
            errors: Vec::new(),
            proved_reads: Vec::new(),
            first_writes: Vec::new(),
            zeroed: false,
        },
    };
    // The body is a block whose tail gives the object to the caller: that move is the end of
    // construction, not a use of `this`.
    if initialized {
        for index in 0..properties.len() {
            pass.state.definite.insert(index);
            pass.state.maybe.insert(index);
        }
        pass.state.escaped = true;
    }
    if let Some(ExpressionKind::Block { statements, .. }) =
        body.value.map(|value| &body.expressions[value].kind)
    {
        for statement in statements {
            pass.statement(*statement);
        }
    }
    pass.finish();
    pass.result
}

impl Initialization {
    /// Writes the marks on `body`: the proved reads lose their check, the first writes drop
    /// nothing, and the object is not zeroed when nothing needs it to be.
    pub(crate) fn apply(&self, body: &mut Body, this: LocalId) {
        for read in &self.proved_reads {
            if let ExpressionKind::PropertyPayload { checked, .. } =
                &mut body.expressions[*read].kind
            {
                *checked = false;
            }
        }
        for write in &self.first_writes {
            if let StatementKind::Assign { initializing, .. } = &mut body.statements[*write].kind {
                *initializing = true;
            }
        }
        if self.zeroed {
            return;
        }
        let allocation = body
            .statements
            .iter()
            .find_map(|(_, statement)| match statement.kind {
                StatementKind::Let { local, initializer } if local == this => Some(initializer),
                _ => None,
            });
        if let Some(allocation) = allocation {
            if let ExpressionKind::Call(call) = &mut body.expressions[allocation].kind {
                if let Callee::Builtin(BuiltinFunction::ObjectAllocate { zeroed }) =
                    &mut call.callee
                {
                    *zeroed = false;
                }
            }
        }
    }
}

impl<'a> Pass<'a> {
    fn kind(&self, id: ExpressionId) -> &'a ExpressionKind {
        &self.body.expressions[id].kind
    }

    fn span(&self, id: ExpressionId) -> Span {
        self.body.expressions[id].span
    }

    /// The property `id` reads or writes directly: the field of the constructor's `this`.
    fn direct(&self, id: ExpressionId) -> Option<usize> {
        let ExpressionKind::Field { base, index, .. } = self.kind(id) else {
            return None;
        };
        let ExpressionKind::Deref { pointer } = self.kind(*base) else {
            return None;
        };
        matches!(self.kind(*pointer), ExpressionKind::Local(local) if *local == self.this)
            .then_some(*index)
            .filter(|index| *index < self.properties.len())
    }

    /// If `id` is a direct call on `this` to the synthesized getter or setter of a delegated
    /// property of this class, returns the hidden delegate field's index (D2 of
    /// `property-delegation`).
    fn direct_delegated_accessor(&self, id: ExpressionId) -> Option<usize> {
        let ExpressionKind::Call(call) = self.kind(id) else {
            return None;
        };
        if !call.has_receiver {
            return None;
        }
        let Some(Argument::Written(mut receiver)) = call.arguments.first().copied() else {
            return None;
        };
        loop {
            receiver = match self.kind(receiver) {
                ExpressionKind::Share { place }
                | ExpressionKind::Move { place }
                | ExpressionKind::Copy { place }
                | ExpressionKind::Borrow { place, .. } => *place,
                ExpressionKind::Coerce { value, .. } => *value,
                ExpressionKind::Local(local) if *local == self.this => break,
                _ => return None,
            };
        }
        let path = match &call.callee {
            Callee::Function(path) => {
                // Only direct calls to this class's own accessor; `super.prop` calls the
                // superclass's accessor directly and does not read this class's delegate.
                let is_self_class = matches!(
                    &path.receiver,
                    Some(prism_typed_tree::Type::Class { id, .. }) if id == self.class_id
                );
                if !is_self_class {
                    return None;
                }
                path
            }
            Callee::Dispatched(dispatch) => &dispatch.member,
            _ => return None,
        };
        let member = path.name.rsplit('.').next()?;
        for (index, prop) in self.properties.iter().enumerate() {
            if !prop.is_delegated {
                continue;
            }
            if member == prop.name
                || member
                    .strip_suffix(prism_ast::decl::SETTER_SUFFIX)
                    .is_some_and(|base| base == prop.name)
            {
                return Some(index);
            }
        }
        None
    }

    fn all_definite(&self) -> bool {
        (0..self.properties.len()).all(|index| self.state.definite.contains(index))
    }

    /// `this` is used for more than a direct read or write.
    fn escape(&mut self) {
        if !self.state.reachable {
            return;
        }
        self.state.escaped = true;
        if !self.all_definite() {
            self.result.zeroed = true;
        }
    }

    /// A direct read of property `index`, through the checked node `payload` when its storage
    /// is checked.
    fn read(&mut self, index: usize, payload: Option<ExpressionId>, span: Span) {
        if !self.state.reachable {
            return;
        }
        if self.state.definite.contains(index) {
            self.result.proved_reads.extend(payload);
            return;
        }
        let property = &self.properties[index];
        self.result.zeroed = true;
        // One error per property is enough.
        if self.reported.contains(index) {
            return;
        }
        self.reported.insert(index);
        self.result.errors.push(TypeError::PropertyNotInitialized {
            property: property.name.clone(),
            class: self.class.to_string(),
            read: true,
            related: Some(property.span),
            span,
        });
    }

    /// A direct write of property `index` by `statement`, a plain assignment unless
    /// `compound`.
    fn write(&mut self, index: usize, statement: StatementId, compound: bool, span: Span) {
        if !self.state.reachable {
            return;
        }
        let property = &self.properties[index];
        let assigned = self.state.maybe.contains(index);
        if !property.is_var && assigned {
            let certainty = if self.state.definite.contains(index) {
                "is already initialized"
            } else {
                "may already be initialized"
            };
            self.result.errors.push(TypeError::ImmutabilityViolation {
                message: format!(
                    "cannot assign to '{}': it is a 'val' property and {} here",
                    property.name, certainty
                ),
                span,
                help: Some(format!(
                    "a 'val' property is assigned once during construction; declare '{}' as 'var' to assign it again",
                    property.name
                )),
            });
        }
        // The first write, provably: nothing assigned the property on any path here, and no
        // code the pass does not see could have (only construction assigns a `val`).
        let first = !assigned && !compound && (!property.is_var || !self.state.escaped);
        if first {
            self.result.first_writes.push(statement);
        } else if !self.state.definite.contains(index) {
            // The write drops what the property holds, which must then be a value or zero.
            self.result.zeroed = true;
        }
        self.state.definite.insert(index);
        self.state.maybe.insert(index);
    }

    /// Joins the state `other` of another path into the current one, at the node at `span`.
    fn join(&mut self, other: State, span: Span) {
        if !other.reachable {
            return;
        }
        if !self.state.reachable {
            self.state = other;
            return;
        }
        for index in 0..self.properties.len() {
            if self.state.definite.contains(index) != other.definite.contains(index) {
                self.partial.entry(index).or_insert(span);
            }
        }
        self.state.definite.intersect(&other.definite);
        self.state.maybe.union(&other.maybe);
        self.state.escaped |= other.escaped;
    }

    /// Whether the expression `id`, with everything under it, mentions `this`.
    fn mentions_this(&self, id: ExpressionId) -> bool {
        let mut expressions = vec![id];
        let mut statements = Vec::new();
        while let Some(id) = expressions.pop() {
            let kind = self.kind(id);
            if matches!(kind, ExpressionKind::Local(local) if *local == self.this) {
                return true;
            }
            expressions.extend(kind.children(&mut statements));
            while let Some(statement) = statements.pop() {
                expressions.extend(self.body.statements[statement].kind.children());
            }
        }
        false
    }

    /// The properties the expressions `roots`, with everything under them, write directly.
    fn written_under(&self, roots: &[ExpressionId]) -> Bits {
        let mut written = Bits::empty(self.properties.len());
        let mut expressions = roots.to_vec();
        let mut statements = Vec::new();
        while let Some(id) = expressions.pop() {
            let kind = self.kind(id);
            if matches!(kind, ExpressionKind::Closure { .. }) {
                continue;
            }
            expressions.extend(kind.children(&mut statements));
            while let Some(statement) = statements.pop() {
                let kind = &self.body.statements[statement].kind;
                if let StatementKind::Assign { target, .. }
                | StatementKind::CompoundAssign { target, .. } = kind
                {
                    let target = match self.kind(*target) {
                        ExpressionKind::PropertyPayload { storage, .. } => *storage,
                        _ => *target,
                    };
                    if let Some(index) = self.direct(target) {
                        written.insert(index);
                    }
                }
                expressions.extend(kind.children());
            }
        }
        written
    }

    /// A loop over `parts`, evaluated in order any number of times after `first`, which is
    /// evaluated once before them: inside, no write is provably the first, and afterwards
    /// only what was initialized before the loop's parts ran is known to be.
    fn repeated(&mut self, first: Option<ExpressionId>, parts: &[ExpressionId]) {
        if let Some(first) = first {
            self.expression(first);
        }
        let written = self.written_under(parts);
        self.state.maybe.union(&written);
        let before = self.state.clone();
        for part in parts {
            self.expression(*part);
        }
        let after = std::mem::replace(&mut self.state, before);
        if after.reachable || self.state.reachable {
            self.state.reachable = true;
        }
        self.state.maybe.union(&after.maybe);
        self.state.escaped |= after.escaped;
    }

    fn statement(&mut self, id: StatementId) {
        let statement = &self.body.statements[id];
        match &statement.kind {
            StatementKind::Let { initializer, .. } => self.expression(*initializer),
            StatementKind::Expression { value } => self.expression(*value),
            StatementKind::Destructure { pattern, value } => {
                self.expression(*value);
                let mut held = Vec::new();
                pattern.expressions(&mut held);
                for expression in held {
                    self.expression(expression);
                }
            }
            StatementKind::Assign { target, value, .. } => match self.direct(*target) {
                Some(index) => {
                    self.expression(*value);
                    self.write(index, id, false, self.span(*target));
                }
                None => {
                    self.expression(*target);
                    self.expression(*value);
                }
            },
            StatementKind::CompoundAssign { target, value, .. } => {
                let storage = match self.kind(*target) {
                    ExpressionKind::PropertyPayload { storage, .. } => *storage,
                    _ => *target,
                };
                match self.direct(storage) {
                    Some(index) => {
                        self.expression(*target);
                        self.expression(*value);
                        self.write(index, id, true, self.span(*target));
                    }
                    None => {
                        self.expression(*target);
                        self.expression(*value);
                    }
                }
            }
            StatementKind::While { condition, body } => {
                self.repeated(None, &[*condition, *body]);
            }
            StatementKind::DoWhile { body, condition } => {
                self.repeated(None, &[*body, *condition]);
            }
            StatementKind::For {
                iterable,
                iteration: prism_typed_tree::ForIteration::Protocol(protocol),
                body,
                ..
            } => {
                // `iterator()` runs once, `hasNext()` and `next()` with each iteration.
                self.repeated(
                    Some(*iterable),
                    &[
                        protocol.iterator_call,
                        protocol.has_next,
                        protocol.next,
                        protocol
                            .array_list
                            .as_ref()
                            .map_or(protocol.next, |array_list| array_list.element),
                        *body,
                    ],
                );
            }
            StatementKind::For { iterable, body, .. } => {
                self.repeated(Some(*iterable), &[*body]);
            }
        }
    }

    fn expression(&mut self, id: ExpressionId) {
        let span = self.span(id);
        match self.kind(id) {
            ExpressionKind::Local(local) if *local == self.this => self.escape(),
            ExpressionKind::Field { .. } => match self.direct(id) {
                Some(index) => self.read(index, None, span),
                None => self.children(id),
            },
            ExpressionKind::PropertyPayload { storage, .. } => match self.direct(*storage) {
                Some(index) => self.read(index, Some(id), span),
                None => self.children(id),
            },
            // A closure runs when the pass cannot know: what it mentions is out of sight.
            ExpressionKind::Closure { body, .. } => {
                if self.mentions_this(*body) {
                    self.escape();
                }
            }
            ExpressionKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expression(*condition);
                let before = self.state.clone();
                self.expression(*then_branch);
                let then_state = std::mem::replace(&mut self.state, before);
                if let Some(else_branch) = else_branch {
                    self.expression(*else_branch);
                }
                self.join(then_state, span);
            }
            ExpressionKind::When {
                subject,
                branches,
                exhaustive,
            } => {
                if let Some(subject) = subject {
                    self.expression(*subject);
                }
                let before = self.state.clone();
                // Without a branch for every value, no branch may run.
                let mut joined: Option<State> = (!*exhaustive).then(|| before.clone());
                for branch in branches {
                    self.state = before.clone();
                    let mut held = Vec::new();
                    for pattern in &branch.patterns {
                        pattern.expressions(&mut held);
                    }
                    for expression in held {
                        self.expression(expression);
                    }
                    if let Some(guard) = branch.guard {
                        self.expression(guard);
                    }
                    self.expression(branch.body);
                    match joined.take() {
                        Some(earlier) => {
                            self.join(earlier, span);
                            joined = Some(self.state.clone());
                        }
                        None => joined = Some(self.state.clone()),
                    }
                }
                self.state = joined.unwrap_or(before);
            }
            // The right operand, the fallback and the rest of a `?.` chain run on some paths
            // only.
            ExpressionKind::Logical { left, right, .. }
            | ExpressionKind::Elvis {
                nullable: left,
                fallback: right,
            } => {
                self.expression(*left);
                let before = self.state.clone();
                self.expression(*right);
                self.join(before, span);
            }
            ExpressionKind::SafeNavigation { chain, .. } => {
                let before = self.state.clone();
                self.expression(*chain);
                // What the chain's start did, it did on every path: only what follows the
                // test is conditional, and the pass does not tell them apart.
                let escaped = self.state.escaped;
                self.join(before, span);
                self.state.escaped |= escaped;
            }
            ExpressionKind::Return { .. }
            | ExpressionKind::Break { .. }
            | ExpressionKind::Continue { .. } => {
                self.children(id);
                self.state.reachable = false;
            }
            ExpressionKind::Throw { .. } => {
                self.children(id);
                self.raise_site();
                self.state.reachable = false;
            }
            ExpressionKind::Try {
                body: try_body,
                catches,
                finally,
            } => {
                self.raise_site();
                let before = self.state.clone();
                self.expression(*try_body);
                let try_state = self.state.clone();
                let mut all_maybe = try_state.maybe.clone();
                let mut all_escaped = try_state.escaped;
                let mut joined = try_state.clone();
                for clause in catches {
                    self.state = State {
                        reachable: before.reachable,
                        definite: before.definite.clone(),
                        maybe: before.maybe.clone(),
                        escaped: before.escaped | try_state.escaped,
                    };
                    self.state.maybe.union(&try_state.maybe);
                    self.expression(clause.body);
                    all_maybe.union(&self.state.maybe);
                    all_escaped |= self.state.escaped;
                    self.join(joined, span);
                    joined = self.state.clone();
                }
                self.state = joined;
                if let Some(finally) = finally {
                    let tc_state = self.state.clone();
                    self.state = State {
                        reachable: before.reachable,
                        definite: before.definite.clone(),
                        maybe: before.maybe.clone(),
                        escaped: before.escaped | all_escaped,
                    };
                    self.state.maybe.union(&all_maybe);
                    self.expression(*finally);
                    let mut definite = tc_state.definite;
                    definite.union(&self.state.definite);
                    let mut maybe = tc_state.maybe;
                    maybe.union(&self.state.maybe);
                    self.state = State {
                        reachable: tc_state.reachable && self.state.reachable,
                        definite,
                        maybe,
                        escaped: tc_state.escaped | self.state.escaped,
                    };
                }
            }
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
            ExpressionKind::Call(_) => {
                if let Some(index) = self.direct_delegated_accessor(id) {
                    if !self.state.definite.contains(index) {
                        self.read(index, None, span);
                    }
                }
                self.children(id);
                if self.raises(id) {
                    self.raise_site();
                }
            }
            _ => {
                self.children(id);
                if self.raises(id) {
                    self.raise_site();
                }
            }
        }
    }

    /// Whether evaluating `id` itself, once its children are evaluated, can raise (D13 of
    /// `error-unwinding`): a call of anything but a built-in that cannot fail, integer `/`
    /// and `%`, an element read or write, a cast, a top-level value's read and a checked
    /// property read. A conservative reading of MIR's raise sites, which the checker cannot
    /// see.
    fn raises(&self, id: ExpressionId) -> bool {
        use prism_typed_tree::{BinaryOperator, CoercionKind};
        match self.kind(id) {
            ExpressionKind::Call(call) => !matches!(
                call.callee,
                Callee::Builtin(
                    BuiltinFunction::ObjectAllocate { .. }
                        | BuiltinFunction::Print
                        | BuiltinFunction::PrintLine
                )
            ),
            ExpressionKind::Binary { operator, .. } => {
                matches!(operator, BinaryOperator::Divide | BinaryOperator::Remainder)
            }
            ExpressionKind::TopLevelValue(_) => true,
            ExpressionKind::Coerce { kind, .. } => {
                matches!(kind, CoercionKind::Unbox | CoercionKind::UnboxOrNull)
            }
            ExpressionKind::PropertyPayload { checked, .. } => *checked,
            _ => false,
        }
    }

    /// A point that can raise: the object must be zeroed unless every property is written.
    fn raise_site(&mut self) {
        if self.state.reachable && !self.all_definite() {
            self.result.zeroed = true;
        }
    }

    /// Walks the children of `id` in evaluation order.
    fn children(&mut self, id: ExpressionId) {
        let mut statements = Vec::new();
        let children = self.evaluated_children(id, &mut statements);
        for statement in statements {
            self.statement(statement);
        }
        for child in children {
            self.expression(child);
        }
    }

    /// The children of `id` in the order they are evaluated. A call's arguments and a
    /// construction's fields are listed in parameter and declaration order and evaluated in
    /// the order they are written (`f(b = ..., a = ...)`, `a in b`): a write in one of them
    /// initializes a property for the ones written after it, not for those declared after
    /// it.
    fn evaluated_children(
        &self,
        id: ExpressionId,
        statements: &mut Vec<StatementId>,
    ) -> Vec<ExpressionId> {
        let written = |argument: &Argument| match argument {
            Argument::Written(value) => Some(*value),
            Argument::Default(_) => None,
        };
        match self.kind(id) {
            ExpressionKind::Call(call) => {
                let callee = match call.callee {
                    Callee::Value(callee) => Some(callee),
                    _ => None,
                };
                let ordered = call
                    .evaluation_order
                    .iter()
                    .filter_map(|&index| call.arguments.get(index).and_then(written));
                // Every written argument is in the order; one that is not is still walked.
                let rest = call
                    .arguments
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| !call.evaluation_order.contains(index))
                    .filter_map(|(_, argument)| written(argument));
                callee.into_iter().chain(ordered).chain(rest).collect()
            }
            ExpressionKind::Construct {
                fields,
                evaluation_order,
                ..
            } => {
                let ordered = evaluation_order
                    .iter()
                    .filter_map(|&index| fields.get(index).and_then(|field| written(&field.value)));
                let rest = fields
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| !evaluation_order.contains(index))
                    .filter_map(|(_, field)| written(&field.value));
                ordered.chain(rest).collect()
            }
            kind => kind.children(statements),
        }
    }

    /// The end of construction: every property is initialized on every path.
    fn finish(&mut self) {
        if !self.state.reachable {
            return;
        }
        for (index, property) in self.properties.iter().enumerate() {
            if self.state.definite.contains(index) {
                continue;
            }
            self.result.errors.push(TypeError::PropertyNotInitialized {
                property: property.name.clone(),
                class: self.class.to_string(),
                read: false,
                related: self.partial.get(&index).copied(),
                span: property.span,
            });
        }
    }
}
