//! Smart casts: what the checker tells the flow pass, and what it asks of it (`smart-casts`).
//!
//! [`crate::flow::FlowFacts`] keeps the facts of the body being checked; it is held by the
//! body builder, so it is reset and swapped with the body. This module is the checker's side:
//! the stable path of a place node (D1), the read of a place narrowed by a fact (D3), what a
//! test against `null` gives (D2), the scopes of branches (D4, D8), and what ends the facts of
//! a binding (D5, D17). The expression, statement and pattern modules call these where they
//! check a condition, a branch, a loop, a lambda or a write.

use super::TypeChecker;
use crate::error::{SmartCastObstacle, TypeError};
use crate::flow::{Fact, FactList, Implications, Impossible, PathId};
use crate::types::{Type, TypeRelations};
use prism_ast::decl::Declaration;
use prism_ast::types::TypeKind;
use prism_ast::Span;
use prism_typed_tree::{
    Argument, CoercionKind, DeclarationPath, ExpressionId, ExpressionKind, LocalId, Pattern,
    SafeNavigationOrigin,
};

/// The fact annotations of a library function (D11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FactAnnotations {
    /// `@Asserts`: a call that returns has proved its first argument.
    pub(super) asserts: bool,
    /// `@TrueForNull`: a call returns `true` whenever its first argument is `null`.
    pub(super) true_for_null: bool,
}

/// What breaks the rule of the fact annotation `name` on `declaration`, if anything (`E4029`):
/// `@Asserts` needs a first parameter that is a `Boolean`, a nullable or a reference to a
/// nullable; `@TrueForNull` needs one that is a nullable or a reference to one, and a
/// `Boolean` result. The first parameter of an extension is its receiver.
pub(super) fn fact_annotation_problem(name: &str, declaration: &Declaration) -> Option<String> {
    let Declaration::Function(function) = declaration else {
        return Some(format!("'@{}' applies only to a function", name));
    };
    let first = match &function.receiver {
        Some(receiver) => Some(&receiver.ty),
        None => function.params.first().map(|parameter| &parameter.ty),
    };
    let is_boolean = |ty: &prism_ast::Type| matches!(&ty.kind, TypeKind::Named { name, type_args } if type_args.is_empty() && (name == "Boolean" || name == "Bool"));
    let is_nullable = |ty: &prism_ast::Type| match &ty.kind {
        TypeKind::Nullable(_) => true,
        TypeKind::Reference { inner, .. } => matches!(inner.kind, TypeKind::Nullable(_)),
        _ => false,
    };
    if name == prism_ast::ASSERTS_ANNOTATION {
        return match first {
            Some(first) if is_boolean(first) || is_nullable(first) => None,
            _ => Some(format!(
                "'@{}' applies only to a function whose first parameter is a 'Boolean', a nullable ('T?') or a reference to one ('&T?'): its return proves that argument",
                name
            )),
        };
    }
    if !first.is_some_and(is_nullable) {
        return Some(format!(
            "'@{}' applies only to a function whose first parameter is a nullable ('T?') or a reference to one ('&T?'): it returns 'true' whenever that argument is 'null'",
            name
        ));
    }
    if !function.return_type.as_ref().is_some_and(is_boolean) {
        return Some(format!(
            "'@{}' applies only to a function that returns 'Boolean': it returns 'true' whenever its first argument is 'null'",
            name
        ));
    }
    None
}

impl TypeChecker {
    /// Records the fact annotations of the function `path`, declared by the file or by an
    /// import (D11).
    pub(super) fn register_fact_function(
        &mut self,
        path: DeclarationPath,
        asserts: bool,
        true_for_null: bool,
    ) {
        if asserts || true_for_null {
            self.fact_functions.insert(
                path,
                FactAnnotations {
                    asserts,
                    true_for_null,
                },
            );
        }
    }

    /// Gives what the call node `call` of the function `path` proves, when `path` is annotated
    /// with a fact (D11): after a call of an `@Asserts` function, what its first argument gives
    /// when true, or that it is not `null`; for a call of a `@TrueForNull` function, that its
    /// first argument is not `null` when the call is false. The compiler knows no function by
    /// its name for this.
    pub(super) fn learn_from_fact_call(&mut self, path: &DeclarationPath, call: ExpressionId) {
        if self.fact_functions.is_empty() {
            return;
        }
        let Some(annotations) = self.fact_functions.get(path).copied() else {
            return;
        };
        let ExpressionKind::Call(built) = self.builder.kind(call) else {
            return;
        };
        // The first argument: after the context, the receiver of an extension.
        let index = usize::from(built.has_context);
        let (Some(Argument::Written(argument)), Some((_, parameter))) =
            (built.arguments.get(index), built.parameters.get(index))
        else {
            return;
        };
        let (argument, is_condition) = (*argument, *parameter == Type::Bool);
        // What a value says is observed here, after the call's other arguments ran: one of
        // them that may assign leaves nothing to say of the first, which was read before it.
        // A condition's lists were observed where it was evaluated (D19).
        let read_last = built.arguments[index + 1..]
            .iter()
            .all(|later| match later {
                Argument::Written(later) => self.assigns_nothing(*later),
                Argument::Default(_) => true,
            });
        if annotations.asserts {
            if is_condition {
                let implications = self.builder.flow.take_condition(argument);
                self.builder.flow.assume(&implications.when_true);
            } else if read_last {
                let proved = self.non_null_facts(argument);
                self.builder.flow.assume(&proved);
            }
        }
        if annotations.true_for_null && read_last {
            let when_false = self.non_null_facts(argument);
            self.builder.flow.set_condition(
                call,
                Implications {
                    when_true: FactList::default(),
                    when_false,
                },
            );
        }
    }

    /// Whether evaluating the node `id`, and what a callee may do with its value, assigns
    /// nothing: a literal, a lambda (which runs later, and whose assignments make their
    /// bindings impossible to narrow anyway), or a place read, copied, moved or lent shared.
    fn assigns_nothing(&self, id: ExpressionId) -> bool {
        let mut current = id;
        loop {
            current = match self.builder.kind(current) {
                ExpressionKind::Literal(_)
                | ExpressionKind::PropertyDescriptor { .. }
                | ExpressionKind::Closure { .. }
                | ExpressionKind::Local(_)
                | ExpressionKind::TopLevelValue(_) => return true,
                ExpressionKind::Field { base: next, .. }
                | ExpressionKind::Deref { pointer: next }
                | ExpressionKind::SmartCast { place: next }
                | ExpressionKind::Move { place: next }
                | ExpressionKind::Copy { place: next }
                | ExpressionKind::Share { place: next }
                | ExpressionKind::Coerce { value: next, .. }
                | ExpressionKind::Temporary { value: next }
                | ExpressionKind::Borrow {
                    mutable: false,
                    place: next,
                    ..
                } => *next,
                _ => return false,
            };
        }
    }

    /// The stable path the place node `id` reads (D1): a binding, a top-level value, or a
    /// `val` field of a stable path, reached through the references, boxes and shares around
    /// it and, inside a safe navigation (`in_chain`), through the payloads its `?.` opened.
    /// `None` for any other node: a `var` field, a call, an element, or a nullable that is
    /// itself behind a pointer (`r: &String?`), whose payload is not the binding's.
    ///
    /// With `intern`, a path without an id gets one; without it only known paths are found, so
    /// that a body that tests nothing hashes nothing.
    fn path_of(&mut self, id: ExpressionId, intern: bool, in_chain: bool) -> Option<PathId> {
        match self.builder.kind(id) {
            ExpressionKind::SmartCast { place } => {
                let place = *place;
                self.path_of(place, intern, in_chain)
            }
            ExpressionKind::NonNullPayload { nullable } if in_chain => {
                let nullable = *nullable;
                self.path_of(nullable, intern, in_chain)
            }
            // A stored property of a class whose storage is checked: the property's path, as
            // a field (D17 of `interfaces-and-inheritance`).
            ExpressionKind::PropertyPayload { storage, .. } => {
                let storage = *storage;
                self.path_of(storage, intern, in_chain)
            }
            ExpressionKind::Local(local) => {
                let local = *local;
                if !intern {
                    return self.builder.flow.local_path(local);
                }
                let binding = &self.builder.body().locals[local];
                // Nothing assigns a `val`, and what a `val` refers to changes only through a
                // mutable reference.
                let fixed = !binding.mutable && !holds_mutable_reference(&binding.ty);
                Some(self.builder.flow.intern_local(local, fixed))
            }
            ExpressionKind::TopLevelValue(value) => {
                if !intern {
                    return self.builder.flow.value_path(value);
                }
                let value = value.clone();
                Some(self.builder.flow.intern_value(&value))
            }
            ExpressionKind::Field { base, index, .. } => {
                let (base, index) = (*base, *index);
                // No stable path goes through a `var` field: a known path never names one.
                if intern && self.is_var_field(base, index) {
                    return None;
                }
                // The field is read through the pointers around its struct. No stable path goes
                // through a reference to a `Copy` value (D26): a known path never does.
                let mut owner = base;
                while let ExpressionKind::Deref { pointer } = self.builder.kind(owner) {
                    let pointer = *pointer;
                    if intern && self.refers_to_copy(pointer) {
                        return None;
                    }
                    owner = pointer;
                }
                let parent = self.path_of(owner, intern, in_chain)?;
                if intern {
                    Some(self.builder.flow.intern_field(parent, index))
                } else {
                    self.builder.flow.field_path(parent, index)
                }
            }
            _ => None,
        }
    }

    /// Whether the node `pointer` is a reference to a value of a `Copy` type (D26). What it
    /// refers to may be a `var` field, which any code holding its struct may write: a field of
    /// a `Copy` type has no guard, since a read of it copies. So a test of what the reference
    /// reaches says nothing of the next read, as for a `var` field read directly. A box owns
    /// its contents and a share's are never replaced: neither is such a pointer. Nor is the
    /// variable of a `for` loop over a list: it refers to an element, and nothing writes the
    /// list while the loop holds it.
    fn refers_to_copy(&self, pointer: ExpressionId) -> bool {
        match self.builder.type_of(pointer) {
            Type::Reference { inner, .. } => self.is_copy(inner),
            _ => false,
        }
    }

    /// The binding the place node `place` is reached from, through fields, dereferences,
    /// payloads and smart casts.
    fn root_binding(&self, place: ExpressionId) -> Option<LocalId> {
        let mut current = place;
        loop {
            current = match self.builder.kind(current) {
                ExpressionKind::Local(local) => return Some(*local),
                ExpressionKind::Field { base: next, .. }
                | ExpressionKind::Deref { pointer: next }
                | ExpressionKind::NonNullPayload { nullable: next }
                | ExpressionKind::SmartCast { place: next } => *next,
                _ => return None,
            };
        }
    }

    /// Checks that the smart casts of the place node `place` still hold: asked where a place
    /// is read after code that was checked after it (D25). A place is not evaluated where it
    /// is written but where it is used: the target of an assignment after the assigned value,
    /// a list after its index, the subject of a `when` again at each branch. A smart cast in
    /// it whose binding that code assigned would read a payload that is not there (`E4040`).
    pub(super) fn recheck_place(&mut self, place: ExpressionId) {
        if self.builder.flow.is_idle() {
            return;
        }
        let mut current = place;
        loop {
            current = match self.builder.kind(current) {
                ExpressionKind::SmartCast { place: narrowed } => {
                    let narrowed = *narrowed;
                    if self.report_ended_smart_cast(current, narrowed) {
                        return;
                    }
                    narrowed
                }
                ExpressionKind::Field { base: next, .. }
                | ExpressionKind::Deref { pointer: next }
                | ExpressionKind::NonNullPayload { nullable: next }
                | ExpressionKind::Move { place: next }
                | ExpressionKind::Copy { place: next }
                | ExpressionKind::Share { place: next }
                | ExpressionKind::Borrow { place: next, .. } => *next,
                _ => return,
            };
        }
    }

    /// Reports the smart cast node `cast` of the place `narrowed` if no fact narrows the place
    /// any more, and returns whether it did.
    fn report_ended_smart_cast(&mut self, cast: ExpressionId, narrowed: ExpressionId) -> bool {
        let Some(path) = self.path_of(narrowed, false, false) else {
            return false;
        };
        if self.builder.flow.still_narrows(path) {
            return false;
        }
        let Some(local) = self.root_binding(narrowed) else {
            return false;
        };
        // A binding that a lambda assigns is reported once, when the body ends (D7).
        if self.builder.flow.is_assigned_in_lambda(local) {
            return true;
        }
        let span = self.builder.span_of(cast);
        // A place asked about twice (an element assigned, the subject of a `when` at each
        // branch) is reported once.
        let reported = self.errors.iter().rev().any(|error| {
            matches!(error, TypeError::SmartCastImpossible { span: earlier, .. } if *earlier == span)
        });
        if reported {
            return true;
        }
        let assignment = self.builder.flow.last_assignment(path).unwrap_or(span);
        self.errors.push(TypeError::SmartCastImpossible {
            name: self.builder.body().locals[local].name.clone(),
            ty: self.builder.type_of(cast).clone(),
            obstacle: SmartCastObstacle::Evaluation,
            assignment,
            span,
        });
        true
    }

    /// The node `id`, a place just built for a read, as a smart cast of it when a fact proves
    /// it is not `null` (D3). A body that tests nothing pays the first comparison only.
    pub(super) fn narrowed(&mut self, id: ExpressionId) -> ExpressionId {
        if self.builder.flow.is_idle() {
            return id;
        }
        let Type::Nullable(payload) = self.builder.type_of(id) else {
            return id;
        };
        if matches!(**payload, Type::Nothing | Type::Error) {
            return id;
        }
        let payload = (**payload).clone();
        let Some(path) = self.path_of(id, false, false) else {
            return id;
        };
        match self.builder.flow.read(path) {
            Some(fact) if fact.not_null => {
                let span = self.builder.span_of(id);
                let cast = self.add(ExpressionKind::SmartCast { place: id }, payload, span);
                self.builder.flow.narrowed(path, cast);
                cast
            }
            _ => id,
        }
    }

    /// What is not `null` when the value of the node `id` is not (D2): the stable path it
    /// reads, and for a safe navigation every stable receiver of its chain.
    pub(super) fn non_null_facts(&mut self, id: ExpressionId) -> FactList {
        match self.builder.kind(id) {
            ExpressionKind::Move { place }
            | ExpressionKind::Copy { place }
            | ExpressionKind::Share { place } => {
                let place = *place;
                self.non_null_facts(place)
            }
            // A nullable's word is `null` exactly when the nullable is: a `T?` of a type
            // parameter bounded by `Any` compared with `null` is boxed to `Any?` first.
            ExpressionKind::Coerce {
                value,
                kind: CoercionKind::Subtype | CoercionKind::Box | CoercionKind::Upcast,
            } => {
                let value = *value;
                self.non_null_facts(value)
            }
            ExpressionKind::Borrow { place, .. } => {
                let place = *place;
                self.non_null_facts(place)
            }
            ExpressionKind::SafeNavigation { chain, origin } => {
                let (chain, written) = (*chain, *origin == SafeNavigationOrigin::Written);
                let receivers = self.chain_receivers(Some(id), chain);
                // The chain's own value, when it is a stable path that may be `null`.
                let own = written && matches!(self.builder.type_of(chain), Type::Nullable(_));
                match own.then(|| self.path_of(chain, true, true)).flatten() {
                    Some(path) => {
                        let own = self.builder.flow.list_of(path, Fact::not_null());
                        self.builder.flow.concat(receivers, own)
                    }
                    None => receivers,
                }
            }
            _ if matches!(self.builder.type_of(id), Type::Nullable(_)) => {
                match self.path_of(id, true, false) {
                    Some(path) => self.builder.flow.list_of(path, Fact::not_null()),
                    None => FactList::default(),
                }
            }
            _ => FactList::default(),
        }
    }

    /// What is not `null` when the chain whose body is `body` goes on past its payloads: the
    /// stable path under each of them. The receivers of a call with arguments were recorded
    /// when the call was built, before its arguments ran, for the safe navigation `joined` the
    /// chain is: the walk stops there, since an argument may have assigned a receiver since. A
    /// call of its receiver alone (`s?.length`, a getter) runs nothing in between.
    pub(super) fn chain_receivers(
        &mut self,
        joined: Option<ExpressionId>,
        body: ExpressionId,
    ) -> FactList {
        let mut receivers = match joined {
            Some(chain) => self.builder.flow.take_chain(chain),
            None => FactList::default(),
        };
        let mut current = body;
        loop {
            current = match self.builder.kind(current) {
                ExpressionKind::Field { base: next, .. }
                | ExpressionKind::Deref { pointer: next }
                | ExpressionKind::SmartCast { place: next }
                | ExpressionKind::Move { place: next }
                | ExpressionKind::Copy { place: next }
                | ExpressionKind::Share { place: next }
                | ExpressionKind::Borrow { place: next, .. }
                | ExpressionKind::Coerce { value: next, .. } => *next,
                ExpressionKind::NonNullPayload { nullable } => {
                    let nullable = *nullable;
                    if let Some(path) = self.path_of(nullable, true, true) {
                        let one = self.builder.flow.list_of(path, Fact::not_null());
                        receivers = self.builder.flow.concat(receivers, one);
                    }
                    nullable
                }
                ExpressionKind::Call(call) => {
                    let mut written = call.arguments.iter().filter_map(|argument| match argument {
                        Argument::Written(value) => Some(*value),
                        Argument::Default(_) => None,
                    });
                    match (written.next(), written.next()) {
                        (Some(receiver), None) if call.has_receiver => receiver,
                        _ => return receivers,
                    }
                }
                _ => return receivers,
            };
        }
    }

    /// Records what the test `node`, `operand is target` (or `!is` when `negated`), gives: the
    /// operand's stable path has the type `target` where the test holds (D17 of
    /// `interfaces-and-inheritance`), and is not `null` when the type is not nullable.
    pub(super) fn record_type_test(
        &mut self,
        node: ExpressionId,
        operand: ExpressionId,
        target: &Type,
        negated: bool,
    ) {
        let Some(facts) = self.type_facts(operand, target) else {
            return;
        };
        let implications = if negated {
            Implications {
                when_true: FactList::default(),
                when_false: facts,
            }
        } else {
            Implications {
                when_true: facts,
                when_false: FactList::default(),
            }
        };
        self.builder.flow.set_condition(node, implications);
    }

    /// What `operand` having the type `target` says: its stable path is a `target`, and a value
    /// of each superclass of it, so that two branches that tested two subclasses meet as their
    /// common superclass (D17 of `interfaces-and-inheritance`); and it is not `null`. `None`
    /// when the operand is no stable path or the type is nullable.
    fn type_facts(&mut self, operand: ExpressionId, target: &Type) -> Option<FactList> {
        let mut operand = operand;
        loop {
            match self.builder.kind(operand) {
                ExpressionKind::Move { place }
                | ExpressionKind::Copy { place }
                | ExpressionKind::Share { place } => {
                    operand = *place;
                }
                ExpressionKind::Borrow { place, .. } => operand = *place,
                _ => break,
            }
        }
        let path = self.path_of(operand, true, false)?;
        let mut types = vec![target.clone()];
        match target {
            Type::Nullable(_) => return None,
            Type::Class { id, arguments } if arguments.is_empty() => {
                types.extend(
                    self.types
                        .superclass_chain(id)
                        .into_iter()
                        .skip(1)
                        .map(Type::plain_class),
                );
            }
            _ => {}
        }
        let fact = Fact {
            not_null: true,
            types,
        };
        Some(self.builder.flow.list_of(path, fact))
    }

    /// Learns, for the code after the cast, that `operand` has the type `target`: `p as T`
    /// (D17 of `interfaces-and-inheritance`).
    pub(super) fn record_cast(&mut self, operand: ExpressionId, target: &Type) {
        if let Some(facts) = self.type_facts(operand, target) {
            self.builder.flow.assume(&facts);
        }
    }

    /// The node `id`, a place just built for a read, narrowed by what the facts say: to its
    /// payload when it is not `null` ([`Self::narrowed`]), then to the type an `is` test gave
    /// it (D17 of `interfaces-and-inheritance`). A type narrows a read to the cast that cannot
    /// fail there: the checked unbox of D16, which reads the same word.
    pub(super) fn narrowed_read(&mut self, id: ExpressionId) -> ExpressionId {
        if self.builder.flow.is_idle() {
            return id;
        }
        let narrowed = self.narrowed(id);
        let Some(path) = self.path_of(id, false, false) else {
            return narrowed;
        };
        let Some(fact) = self.builder.flow.read(path) else {
            return narrowed;
        };
        let declared = self.builder.type_of(narrowed).clone();
        // The type the facts give that says the most: one that each other one, and the
        // declared type, is a supertype of; else the one tested last.
        let Some(target) = fact
            .types
            .iter()
            .rev()
            .find(|ty| {
                fact.types
                    .iter()
                    .all(|other| ty.is_assignable_in(other, &self.types))
            })
            // A test records the tested class's superclasses after it, so the type tested
            // last is the last that no other known type is a subtype of.
            .or_else(|| {
                fact.types.iter().rev().find(|ty| {
                    !fact
                        .types
                        .iter()
                        .any(|other| other != *ty && other.is_assignable_in(ty, &self.types))
                })
            })
            .cloned()
        else {
            return narrowed;
        };
        if declared.is_assignable_in(&target, &self.types) || declared == Type::Error {
            return narrowed;
        }
        let span = self.builder.span_of(id);
        // The types known of the path that the narrowed one does not have the members of.
        let lost: Vec<Type> = fact
            .types
            .iter()
            .rev()
            .chain(std::iter::once(&declared))
            .filter(|ty| **ty != target && !target.is_assignable_in(ty, &self.types))
            .cloned()
            .collect();
        if !lost.is_empty() {
            if let Some(text) = self.place_text(id) {
                self.narrowed_alternatives.insert(span, (text, lost));
            }
        }
        let value = if self.is_copy(&target) {
            self.peel_reference_nodes(narrowed)
        } else {
            self.infer_clone_call(narrowed, false, &[], span)
        };
        let cast = self.add(
            ExpressionKind::Coerce {
                value,
                kind: CoercionKind::Unbox,
            },
            target,
            span,
        );
        // Recorded as a null fact's read is, so that a loop around it or a lambda that assigns
        // its binding makes it `E4040` (D6, D7 of `smart-casts`), as Kotlin rejects it.
        self.builder.flow.narrowed(path, cast);
        cast
    }

    /// Records what the test `node`, `operand == null` (`equal`) or `operand != null`, gives.
    pub(super) fn record_null_test(
        &mut self,
        node: ExpressionId,
        operand: ExpressionId,
        equal: bool,
    ) {
        let facts = self.non_null_facts(operand);
        if facts.is_empty() {
            return;
        }
        let implications = if equal {
            Implications {
                when_true: FactList::default(),
                when_false: facts,
            }
        } else {
            Implications {
                when_true: facts,
                when_false: FactList::default(),
            }
        };
        self.builder.flow.set_condition(node, implications);
    }

    /// What a branch of a `when` gives when its patterns match, and when they do not (D9). A
    /// branch runs when any of its patterns matches: it sees what every pattern gives when it
    /// matches, and what follows it sees what any pattern gives when it does not. A guarded
    /// branch that does not run says nothing.
    ///
    /// `subject` is what the subject's value says when it is not `null`, observed where the
    /// subject was read, `None` for a `when` without a subject. The branches test that value,
    /// which may be a copy: a branch checked after a guard or a pattern assigned the subject's
    /// binding learns nothing of the binding from it.
    pub(super) fn branch_facts(
        &mut self,
        subject: Option<&FactList>,
        patterns: &[Pattern],
        guarded: bool,
    ) -> (FactList, FactList) {
        let mut matched = FactList::default();
        let mut unmatched = FactList::default();
        // Kotlin's conditions on a subject (`is T`, `in e`) give what they give as an `if`
        // chain's conditions do (D12 of `data-enum-sealed`).
        let conditions_only = !patterns.is_empty()
            && patterns
                .iter()
                .all(|pattern| matches!(pattern, Pattern::Condition(_)));
        let subject = if conditions_only { None } else { subject };
        let Some(subject) = subject else {
            // The branch conditions of a `when` without a subject, as those of an `if` chain.
            for (index, pattern) in patterns.iter().enumerate() {
                let Pattern::Condition(condition) = pattern else {
                    continue;
                };
                let implications = self.builder.flow.take_condition(*condition);
                matched = if index == 0 {
                    implications.when_true
                } else {
                    self.builder.flow.intersect(matched, implications.when_true)
                };
                unmatched = self.builder.flow.concat(unmatched, implications.when_false);
            }
            if guarded {
                unmatched = FactList::default();
            }
            return (matched, unmatched);
        };
        if subject.is_empty() || patterns.is_empty() {
            return (matched, unmatched);
        }
        // Every pattern matches only values that are not `null`: so is the subject in the
        // branch. One of them is `null`: so is the subject after the branch.
        if patterns
            .iter()
            .all(|pattern| self.matches_only_non_null(pattern))
        {
            matched = self.builder.flow.duplicate(subject);
        }
        if !guarded && patterns.iter().any(|pattern| self.is_null_pattern(pattern)) {
            unmatched = self.builder.flow.duplicate(subject);
        }
        (matched, unmatched)
    }

    /// Whether `pattern`, a pattern of a nullable subject, is `null`.
    pub(super) fn is_null_pattern(&self, pattern: &Pattern) -> bool {
        let Pattern::Value(value) = pattern else {
            return false;
        };
        let mut value = *value;
        loop {
            match self.builder.kind(value) {
                ExpressionKind::Coerce {
                    value: inner,
                    kind: CoercionKind::Subtype,
                } => value = *inner,
                ExpressionKind::Literal(prism_ast::Literal::Null) => return true,
                _ => return false,
            }
        }
    }

    /// Whether `pattern`, a pattern of a nullable subject, matches no `null`: a constructor or
    /// variant pattern, a range, a value of a non-null type, or a binding of the payload.
    fn matches_only_non_null(&self, pattern: &Pattern) -> bool {
        match pattern {
            Pattern::NonNull(_) | Pattern::Range { .. } => true,
            Pattern::Value(value) => self.is_wrapped_non_null(*value),
            _ => false,
        }
    }

    /// Checks the two branches of a test whose condition node is `condition`: `then` under what
    /// the condition gives when true, `otherwise` under what it gives when false, each in a
    /// scope of its own, joined after them (D4).
    pub(super) fn in_branches<T, U>(
        &mut self,
        condition: ExpressionId,
        then: impl FnOnce(&mut Self) -> T,
        otherwise: impl FnOnce(&mut Self) -> U,
    ) -> (T, U) {
        let implications = self.builder.flow.take_condition(condition);
        self.builder.flow.open();
        self.builder.flow.assume(&implications.when_true);
        let then = then(self);
        let then_branch = self.builder.flow.close();
        self.builder.flow.open();
        self.builder.flow.assume(&implications.when_false);
        let otherwise = otherwise(self);
        let else_branch = self.builder.flow.close();
        self.builder.flow.join(then_branch, else_branch);
        (then, otherwise)
    }

    /// Checks, with `check`, a part of an expression that runs only on some paths (the right
    /// operand of `&&`, `||` or `?:`, the arguments of a `?.` call), under the facts `under`
    /// that its evaluation implies. What it learns holds nowhere else, and what it assigns may
    /// have been assigned. Returns whether its end cannot be reached (D8).
    pub(super) fn in_operand<T>(
        &mut self,
        under: &FactList,
        check: impl FnOnce(&mut Self) -> T,
    ) -> (T, bool) {
        self.builder.flow.open();
        self.builder.flow.assume(under);
        let value = check(self);
        let branch = self.builder.flow.close();
        let exits = branch.exits();
        self.builder.flow.absorb(branch);
        (value, exits)
    }

    /// Says that the place node `place` is written, or lent mutably, at `span` (D5, D17). When
    /// it is reached from a binding through dereferences, payloads, smart casts and `val`
    /// fields only, every fact of the binding ends: a stable path may start there. A place
    /// under a `var` field or an element ends nothing, since no stable path goes through one.
    ///
    /// The smart casts on the way stay true: a write below a payload cannot make its nullable
    /// `null`. So `xs.add(1)` on a narrowed `var xs: List<Int>?` keeps `xs` narrowed.
    pub(super) fn place_written(&mut self, place: ExpressionId, span: Span) {
        let mut casts = Vec::new();
        let mut current = place;
        let local = loop {
            current = match self.builder.kind(current) {
                ExpressionKind::Local(local) => break *local,
                ExpressionKind::Deref { pointer: next }
                | ExpressionKind::NonNullPayload { nullable: next } => *next,
                ExpressionKind::SmartCast { place: next } => {
                    casts.push(*next);
                    *next
                }
                ExpressionKind::Field { base, index, .. } => {
                    let (base, index) = (*base, *index);
                    if self.is_var_field(base, index) {
                        return;
                    }
                    base
                }
                _ => return,
            };
        };
        let in_lambda = self.builder.is_capture(local);
        if self.builder.flow.is_idle() && !in_lambda {
            return;
        }
        // The paths of the casts, before their facts end.
        let kept: Vec<PathId> = casts
            .into_iter()
            .filter_map(|narrowed| self.path_of(narrowed, false, false))
            .collect();
        self.builder.flow.assigned(local, span, in_lambda);
        for path in kept {
            let fact = self.builder.flow.list_of(path, Fact::not_null());
            self.builder.flow.assume(&fact);
        }
    }

    /// Whether the node `value`, fitted to a nullable type, is a value of a non-null type made
    /// nullable: assigning it makes its target not `null` (D2).
    fn is_wrapped_non_null(&self, value: ExpressionId) -> bool {
        matches!(
            self.builder.kind(value),
            ExpressionKind::Coerce {
                kind: CoercionKind::WrapNullable,
                ..
            }
        )
    }

    /// Whether the node `value`, written to a place of nullable type, is known not to be
    /// `null` where it was evaluated (D2): a value of a non-null type made nullable, or a
    /// place read at its nullable type that a fact narrows there (D29). Such a place hands its
    /// fact on, so its read is recorded as one that used it: `E4040` if a lambda assigns its
    /// binding. A fact from before a loop the checker is in hands nothing on, since the rest
    /// of the loop may assign the binding.
    pub(super) fn assigned_non_null(&mut self, value: ExpressionId) -> bool {
        if self.is_wrapped_non_null(value) {
            return true;
        }
        if self.builder.flow.is_idle() {
            return false;
        }
        let mut place = value;
        while let ExpressionKind::Move { place: inner }
        | ExpressionKind::Copy { place: inner }
        | ExpressionKind::Share { place: inner } = self.builder.kind(place)
        {
            place = *inner;
        }
        if !matches!(self.builder.type_of(place), Type::Nullable(_)) {
            return false;
        }
        match self.path_of(place, false, false) {
            Some(path) => self.builder.flow.carries(path, place),
            None => false,
        }
    }

    /// Gives the stable path the node `place` reads the fact that it is not `null`: the value
    /// just assigned to it is not ([`Self::assigned_non_null`]).
    pub(super) fn learn_from_assignment(&mut self, place: ExpressionId) {
        if let Some(path) = self.path_of(place, true, false) {
            let fact = self.builder.flow.list_of(path, Fact::not_null());
            self.builder.flow.assume(&fact);
        }
    }

    /// Gives the binding `local`, just declared, the fact that it is not `null`, when its
    /// initializer `value` is not.
    pub(super) fn learn_from_initializer(&mut self, local: LocalId, value: ExpressionId) {
        if !self.assigned_non_null(value) {
            return;
        }
        let binding = &self.builder.body().locals[local];
        let fixed = !binding.mutable && !holds_mutable_reference(&binding.ty);
        let path = self.builder.flow.intern_local(local, fixed);
        let fact = self.builder.flow.list_of(path, Fact::not_null());
        self.builder.flow.assume(&fact);
    }

    /// The source text of the place node `id`, a path of bindings and fields (`u.profile`).
    pub(super) fn place_text(&self, id: ExpressionId) -> Option<String> {
        match self.builder.kind(id) {
            ExpressionKind::Local(local) => Some(self.builder.body().locals[*local].name.clone()),
            ExpressionKind::TopLevelValue(value) => Some(value.name.clone()),
            ExpressionKind::Field { base, name, .. } => {
                Some(format!("{}.{}", self.place_text(*base)?, name))
            }
            ExpressionKind::Deref { pointer: inner }
            | ExpressionKind::SmartCast { place: inner } => self.place_text(*inner),
            _ => None,
        }
    }

    /// Why the nullable value of the node `id` is not narrowed where a value that is not `null`
    /// is needed, and what to write (D12): for a stable path, the test; for a path through a
    /// `var` field or a property with a getter, why no test narrows it; for anything else, a
    /// `val` to test. It says nothing of payloads, moves or borrows.
    pub(super) fn unnarrowed_help(&self, id: ExpressionId) -> String {
        let other = "bind the value to a 'val' and test it".to_string();
        let mut current = id;
        // A nullable behind a pointer (`r: &String?`) is not the binding's own value: no test
        // narrows it (D1), and `?:` binds what it holds.
        if !matches!(self.builder.type_of(id), Type::Nullable(_)) {
            return match self.place_text(id) {
                Some(text) => format!(
                    "'{}' refers to a value that may be null, which a test does not narrow; bind what it holds with '?:', as in 'val value = {} ?: return'",
                    text, text
                ),
                None => other,
            };
        }
        // The value under what its use wrapped it in.
        loop {
            current = match self.builder.kind(current) {
                ExpressionKind::Move { place: inner }
                | ExpressionKind::Copy { place: inner }
                | ExpressionKind::Share { place: inner }
                | ExpressionKind::Coerce { value: inner, .. } => *inner,
                _ => break,
            };
        }
        // A `@Weak` local or class property read is not stable (`weak-references` D2).
        if let Some(name) = self
            .builder
            .weak_read_spans
            .get(&self.builder.span_of(current))
        {
            return Self::weak_smart_cast_help(name, None);
        }
        // A delegated local or class property read is a call of its delegate's `getValue` (D3 of
        // `property-delegation`).
        if let Some(name) = self
            .builder
            .delegated_read_spans
            .get(&self.builder.span_of(current))
        {
            return format!(
                "'{}' is a delegated property and is not smart cast, since its delegate may give another value each time; bind it to a 'val' and test that",
                name
            );
        }
        // A property read is a call of its getter.
        if self
            .builder
            .property_read_spans
            .contains(&self.builder.span_of(current))
        {
            return "a property with a getter is not smart cast, since it may give another value each time; read it into a 'val' and test that".to_string();
        }
        let Some(text) = self.place_text(current) else {
            return other;
        };
        // The first step of the path that no test narrows through.
        let top = current;
        loop {
            current = match self.builder.kind(current) {
                ExpressionKind::Field { base, index, name } => {
                    if self.is_var_field(*base, *index) {
                        let path = self.place_text(current).unwrap_or(text);
                        return format!(
                            "'{}' is not smart cast because '{}' is a 'var' property; read it into a 'val' first",
                            path, name
                        );
                    }
                    *base
                }
                // A nullable behind a pointer is not the binding's own value (D1).
                ExpressionKind::Deref { .. } if current == top => return other,
                // What a reference to a `Copy` value reaches may change between two reads
                // (D26).
                ExpressionKind::Deref { pointer } if self.refers_to_copy(*pointer) => {
                    let holder = self.place_text(*pointer).unwrap_or_default();
                    let referent = match self.builder.type_of(*pointer) {
                        Type::Reference { inner, .. } => inner.to_string(),
                        other => other.to_string(),
                    };
                    return format!(
                        "'{}' is not smart cast because '{}' refers to a value of the 'Copy' type '{}', which may change between the test and the use; read it into a 'val' first, as in 'val current = {}'",
                        text, holder, referent, text
                    );
                }
                ExpressionKind::Deref { pointer: inner }
                | ExpressionKind::SmartCast { place: inner } => *inner,
                _ => break,
            };
        }
        format!(
            "'{}' may be null here: test it ('if ({} != null)') or use '?.'",
            text, text
        )
    }

    /// The help for `member`, which the narrowed read `receiver` lacks, when a type it was
    /// narrowed from has it: `'x' has the type tested last, 'Named': write '(x as Shape).area'`
    /// (the scenario "Two unrelated facts").
    pub(super) fn narrowed_member_help(
        &self,
        receiver: ExpressionId,
        member: &str,
        call: bool,
    ) -> Option<String> {
        let mut current = receiver;
        loop {
            match self.builder.kind(current) {
                ExpressionKind::Coerce {
                    kind: CoercionKind::Unbox,
                    ..
                } => break,
                ExpressionKind::Call(_) | ExpressionKind::WeakRead { .. } => {
                    if let Some(name) = self
                        .builder
                        .weak_read_spans
                        .get(&self.builder.span_of(current))
                    {
                        return Some(Self::weak_smart_cast_help(name, Some(member)));
                    }
                    if let Some(name) = self
                        .builder
                        .delegated_read_spans
                        .get(&self.builder.span_of(current))
                    {
                        return Some(format!(
                            "'{}' is a delegated property and is not smart cast, since its delegate may give another value each time; bind it to a 'val' and test that",
                            name
                        ));
                    }
                    return self.open_property_help(current);
                }
                ExpressionKind::Move { place: next }
                | ExpressionKind::Copy { place: next }
                | ExpressionKind::Borrow { place: next, .. }
                | ExpressionKind::Share { place: next }
                | ExpressionKind::Coerce { value: next, .. } => current = *next,
                _ => return None,
            }
        }
        if self.narrowed_alternatives.is_empty() {
            return None;
        }
        let (text, lost) = self
            .narrowed_alternatives
            .get(&self.builder.span_of(current))?;
        let narrowed = self.builder.type_of(current);
        let owner = lost
            .iter()
            .find(|ty| self.has_field(ty, member) || self.member(ty, member).is_some())?;
        Some(format!(
            "'{}' has the type tested last, '{}'; '{}' is a member of '{}': write '({} as {}).{}{}'",
            text,
            narrowed,
            member,
            owner,
            text,
            owner,
            member,
            if call { "()" } else { "" }
        ))
    }

    /// When `receiver` is a read that a type test narrowed to a type without a member named
    /// `member`, and another type known of the path, or its declared type, has one: the read
    /// made as that type instead, a cast that cannot fail there, and its type (D10 of
    /// `class-constructors-and-overloads`).
    pub(super) fn read_as_type_with_member(
        &mut self,
        receiver: ExpressionId,
        member: &str,
    ) -> Option<Type> {
        if self.narrowed_alternatives.is_empty() {
            return None;
        }
        // The nodes that pass the narrowed read on unchanged, outermost first.
        let mut chain = Vec::new();
        let mut current = receiver;
        loop {
            match self.builder.kind(current) {
                ExpressionKind::Coerce {
                    kind: CoercionKind::Unbox,
                    ..
                } => break,
                ExpressionKind::Move { place: next }
                | ExpressionKind::Copy { place: next }
                | ExpressionKind::Share { place: next } => {
                    chain.push(current);
                    current = *next;
                }
                _ => return None,
            }
        }
        let (_, lost) = self
            .narrowed_alternatives
            .get(&self.builder.span_of(current))?
            .clone();
        let narrowed = self.builder.type_of(current).clone();
        let has = |checker: &Self, ty: &Type| {
            checker.has_field(ty, member)
                || checker.member(ty, member).is_some()
                || matches!(ty, Type::Class { id, .. } | Type::Interface { id, .. }
                    if !checker.member_functions(id, member).is_empty())
        };
        if has(self, &narrowed) {
            return None;
        }
        let owner = lost.iter().find(|ty| has(self, ty))?.clone();
        let ExpressionKind::Coerce { value, .. } = self.builder.kind(current).clone() else {
            return None;
        };
        let span = self.builder.span_of(current);
        // The declared type is the read as it is: no cast.
        let kind = if *self.builder.type_of(value) == owner {
            ExpressionKind::Block {
                statements: Vec::new(),
                tail: Some(value),
                close_brace: span,
            }
        } else {
            ExpressionKind::Coerce {
                value,
                kind: CoercionKind::Unbox,
            }
        };
        self.builder.replace(current, kind, owner.clone(), span);
        for wrapper in chain {
            let kind = self.builder.kind(wrapper).clone();
            let span = self.builder.span_of(wrapper);
            self.builder.replace(wrapper, kind, owner.clone(), span);
        }
        Some(owner)
    }

    /// When `call` reads a property that a subclass may give a getter (open, an open override,
    /// an interface's), which no test narrows (the requirement "Open Properties Are Not
    /// Narrowed"): why, and the `val` to test instead.
    fn open_property_help(&self, call: ExpressionId) -> Option<String> {
        let ExpressionKind::Call(call) = self.builder.kind(call) else {
            return None;
        };
        let path = match &call.callee {
            prism_typed_tree::Callee::Function(path) => path,
            prism_typed_tree::Callee::Dispatched(dispatch) => &dispatch.member,
            _ => return None,
        };
        let receiver = match call.arguments.as_slice() {
            [Argument::Written(receiver)] if call.has_receiver => *receiver,
            _ => return None,
        };
        let property = path.name.rsplit('.').next()?;
        let owner = match crate::checker::peel_indirection(self.builder.type_of(receiver)) {
            Type::Class { id, .. } | Type::Interface { id, .. } => id.clone(),
            _ => return None,
        };
        let declared = self.class_property(&owner, property)?;
        let open = self.types.is_interface(&owner)
            || declared.modifiers.is_open
            || declared.modifiers.is_abstract
            || (declared.modifiers.is_override && !declared.modifiers.is_final);
        if !open {
            return None;
        }
        let mut target = receiver;
        while let ExpressionKind::Move { place }
        | ExpressionKind::Copy { place }
        | ExpressionKind::Share { place }
        | ExpressionKind::Borrow { place, .. } = self.builder.kind(target)
        {
            target = *place;
        }
        let text = format!("{}.{}", self.place_text(target)?, property);
        Some(format!(
            "a test of '{}' does not narrow it: '{}' is open, and a subclass may give it a getter that returns another value; read it into a 'val' first, as in 'val {} = {}'",
            text, property, property, text
        ))
    }

    /// Adds [`Self::narrowed_member_help`] to the error just reported, if it is `E4006` for the
    /// member `member` without help: `node` is the error node of the access, whose child is its
    /// target.
    pub(super) fn explain_narrowed_member(&mut self, node: ExpressionId, member: &str) {
        let ExpressionKind::Error { children } = self.builder.kind(node) else {
            return;
        };
        let Some(&target) = children.first() else {
            return;
        };
        if !matches!(
            self.errors.last(),
            Some(TypeError::UnknownField { help: None, .. })
        ) {
            return;
        }
        let explained = self.narrowed_member_help(target, member, false);
        if let (Some(explained), Some(TypeError::UnknownField { help, .. })) =
            (explained, self.errors.last_mut())
        {
            *help = Some(explained);
        }
    }

    /// Adds [`Self::unnarrowed_help`] to the error just reported, if it is `E4006` for a member
    /// of a nullable and has no help: `member` is the error node of the access, whose child is
    /// its target.
    pub(super) fn explain_nullable_member(&mut self, member: ExpressionId) {
        let ExpressionKind::Error { children } = self.builder.kind(member) else {
            return;
        };
        let Some(&target) = children.first() else {
            return;
        };
        let field_name = match self.errors.last() {
            Some(TypeError::UnknownField {
                field_name,
                target_type: Type::Nullable(_),
                help: None,
                ..
            }) => field_name.clone(),
            _ => return,
        };
        let mut unwrapped = target;
        loop {
            unwrapped = match self.builder.kind(unwrapped) {
                ExpressionKind::Move { place: inner }
                | ExpressionKind::Copy { place: inner }
                | ExpressionKind::Share { place: inner }
                | ExpressionKind::Coerce { value: inner, .. } => *inner,
                _ => break,
            };
        }
        let explained = if let Some(name) = self
            .builder
            .weak_read_spans
            .get(&self.builder.span_of(unwrapped))
        {
            Self::weak_smart_cast_help(name, Some(&field_name))
        } else {
            self.unnarrowed_help(target)
        };
        if let Some(TypeError::UnknownField { help, .. }) = self.errors.last_mut() {
            *help = Some(explained);
        }
    }

    /// The help of a value of type `found` that does not fit `expected` because it may be
    /// `null`: `found` is the nullable of `expected`, or of what a reference `expected` refers
    /// to.
    pub(super) fn nullable_mismatch_help(
        &self,
        id: ExpressionId,
        found: &Type,
        expected: &Type,
    ) -> Option<String> {
        // A nullable, or a reference to one, which no test narrows (D1).
        let payload = match found {
            Type::Nullable(payload) => payload,
            Type::Reference { inner, .. } => match inner.as_ref() {
                Type::Nullable(payload) => payload,
                _ => return None,
            },
            _ => return None,
        };
        let needed = match expected {
            Type::Reference { inner, .. } => inner.as_ref(),
            other => other,
        };
        let fits = !matches!(payload.as_ref(), Type::Nothing)
            && !matches!(needed, Type::Nullable(_))
            && (payload.as_ref() == needed || payload.is_assignable_in(needed, &self.types));
        fits.then(|| self.unnarrowed_help(id))
    }

    /// The help of an arithmetic or ordering operator one of whose operands, `left` or
    /// `right`, may be `null`: why no test narrowed it (D12).
    pub(super) fn nullable_operand_help(
        &self,
        left: ExpressionId,
        right: ExpressionId,
    ) -> Option<String> {
        [left, right]
            .into_iter()
            .find(|operand| matches!(self.builder.type_of(*operand), Type::Nullable(_)))
            .map(|operand| self.unnarrowed_help(operand))
    }

    /// Reports the reads of the finished body that are not smart casts after all (`E4040`): a
    /// fact narrowed them, and a loop around them or a lambda assigns their binding (D6, D7).
    pub(super) fn report_impossible_smart_casts(&mut self) {
        debug_assert!(
            self.builder.flow.is_balanced(),
            "a scope of the flow pass was left open"
        );
        for read in self.builder.flow.finish() {
            let name = self.builder.body().locals[read.local].name.clone();
            // A smart cast has the narrowed type; a place that handed its fact on was read at
            // its declared one ([`Self::assigned_non_null`]).
            let ty = match (
                self.builder.kind(read.node),
                self.builder.type_of(read.node),
            ) {
                (ExpressionKind::SmartCast { .. }, ty) => ty.clone(),
                (_, Type::Nullable(payload)) => (**payload).clone(),
                (_, ty) => ty.clone(),
            };
            let span = self.builder.span_of(read.node);
            self.errors.push(TypeError::SmartCastImpossible {
                name,
                ty,
                obstacle: match read.reason {
                    Impossible::Lambda => SmartCastObstacle::Lambda,
                    Impossible::Loop => SmartCastObstacle::Loop,
                },
                assignment: read.assignment,
                span,
            });
        }
    }
}

/// Whether a binding of type `ty` holds a mutable reference, through which what it refers to
/// may be replaced: `&mut T` or `(&mut T)?`.
fn holds_mutable_reference(ty: &Type) -> bool {
    match ty {
        Type::Reference { mutable, .. } => *mutable,
        Type::Nullable(inner) => holds_mutable_reference(inner),
        _ => false,
    }
}
