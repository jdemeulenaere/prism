//! `for` loops over Kotlin's iteration protocol (D6 of `kotlin-collections`).

use super::{Builder, LoopContext};
use crate::mir::{
    BlockId, BorrowOrigin, Callee, Constant, LocalId, Operand, Place, Rvalue, StatementKind,
    TerminatorKind,
};
use prism_ast::Span;

/// The class `ArrayList`, whose objects the first form walks (D6 of `kotlin-collections`).
const ARRAY_LIST_MODULE: &str = "prism/collections/array_list";
const ARRAY_LIST_NAME: &str = "ArrayList";
use prism_typed_tree::{
    ArrayListIteration, BinaryOperator, BuiltinFunction, ExpressionId, IterationProtocol,
    LocalId as TreeLocalId, ParameterKind, StatementId, Type,
};

impl Builder<'_> {
    /// `for (x in y)` by Kotlin's protocol: `y` is evaluated once into the loop's `collection`
    /// local and `iterator()` once into its `iterator` local, both in the scope of the `for`
    /// statement, released when the loop ends; the header, `continue`'s target, evaluates
    /// `hasNext()` and leaves the loop when it is `false`; each iteration binds the variable,
    /// in a fresh scope released at the iteration's end, to `next()`'s result. A loop with an
    /// index form ([`IterationProtocol::array_list`]) is built by
    /// [`Self::lower_array_list_for`].
    pub(super) fn lower_protocol_for(
        &mut self,
        id: StatementId,
        variable: TreeLocalId,
        iterable: ExpressionId,
        protocol: &IterationProtocol,
        body: ExpressionId,
        span: Span,
    ) {
        let collection = self.let_binding(protocol.collection, iterable, span);
        if self.current.is_none() {
            return;
        }
        if let Some(array_list) = &protocol.array_list {
            self.lower_array_list_for(id, variable, collection, protocol, array_list, body, span);
            return;
        }
        self.let_binding(protocol.iterator, protocol.iterator_call, span);
        if self.current.is_none() {
            return;
        }
        let header = self.new_block();
        self.goto(header, span);
        self.current = Some(header);
        let index = self.open_protocol_loop(id, header);
        let tested = self.loop_test(span, |builder, result| {
            builder.expression_into(Some(result), protocol.has_next)
        });
        let Some((iteration, finished)) = tested else {
            self.close_loop();
            return;
        };
        self.current = Some(finished);
        let exit = self.loop_exit(index);
        self.goto(exit, span);
        self.current = Some(iteration);
        let body_exit = self.block_exit_span(body);
        self.push_block_scope(body_exit);
        let variable_local = self.declare_binding(variable, span);
        self.push_scope(span);
        self.expression_into(Some(&Place::local(variable_local)), protocol.next);
        self.pop_scope();
        self.expression_into(None, body);
        self.pop_scope();
        if self.current.is_some() {
            self.goto(header, span);
        }
        self.close_loop();
    }

    /// The loop of `protocol` over the value of the local `collection`, in up to three forms
    /// with one body (D6 of `kotlin-collections`, its shape D25; the third form D11 of
    /// `state-objects`). `IterationForm`, read once, gives the form: on an `ArrayList` (`0`)
    /// the loop walks it by index as Java's `ArrayList.Itr` does: the count of changes read
    /// once into `expected`, the cursor against the length at the head of each iteration
    /// (`cursor != size`), and `ArrayListNext` raising `ConcurrentModificationException` when
    /// the count moved. On an object whose descriptor names the member that gives its
    /// `ArrayList` (`1`, a state list) the loop calls that member once into the iterator's
    /// local, which registers the read as `iterator()` does, and walks the list as Compose's
    /// `StateListIterator` does: the count and the length read once, when the loop starts, the
    /// cursor against that length (`index < list.size - 1`), and the same `ArrayListNext`. Any
    /// other object takes the protocol, its iterator made only then. The forms the collection's
    /// type allows are built ([`Forms`]): a class with that member takes the second alone,
    /// without the form's test, and `ArrayList` itself the first and the protocol. The form is
    /// switched on once an iteration, at the head, the `ArrayList`'s first, and each form's
    /// test switches to the exit first ([`Self::loop_test`]). Every form writes the element's
    /// word into the one hidden local `array_list.word` (on the protocol's form, `next()`'s
    /// word before its unbox), which `array_list.element` then reads into the variable: the
    /// element is read, and the body built, once. On an `ArrayList` the iterator's local holds
    /// the zero word, which nothing reads and whose drop does nothing; on a state list it holds
    /// the list's share, which its drop releases.
    #[allow(clippy::too_many_arguments)]
    fn lower_array_list_for(
        &mut self,
        id: StatementId,
        variable: TreeLocalId,
        collection: LocalId,
        protocol: &IterationProtocol,
        array_list: &ArrayListIteration,
        body: ExpressionId,
        span: Span,
    ) {
        // `builtin(&list, more...)` into `destination`, the borrow of the local `list` in a
        // scope of its own.
        let call = |builder: &mut Self,
                    builtin: BuiltinFunction,
                    list: LocalId,
                    more: Vec<Operand>,
                    destination: LocalId| {
            let shared = Type::Reference {
                mutable: false,
                inner: Box::new(builder.local_type(list).clone()),
            };
            builder.push_scope(span);
            let receiver = builder.new_temporary(shared.clone(), span);
            builder.assign(
                Place::local(receiver),
                Rvalue::Borrow {
                    mutable: false,
                    origin: BorrowOrigin::Receiver,
                    place: Place::local(list),
                },
                span,
            );
            let mut arguments = vec![Operand::Move(Place::local(receiver), span)];
            let mut parameters = vec![shared];
            for _ in &more {
                parameters.push(Type::Int);
            }
            arguments.extend(more);
            let kinds = vec![ParameterKind::Plain; arguments.len()];
            builder.emit_call(
                Callee::Builtin(builtin),
                arguments,
                parameters,
                kinds,
                Vec::new(),
                Place::local(destination),
                false,
                true,
                span,
            );
            builder.pop_scope();
        };
        let forms = self.iteration_forms(collection);
        // Each form's locals: the form itself where there is a choice, the `ArrayList`'s length
        // and the state list's length when the loop starts.
        let form = (forms != Forms::Listed).then(|| self.new_temporary(Type::Int, span));
        let cursor = self.new_temporary(Type::Int, span);
        let expected = self.new_temporary(Type::Int, span);
        let length = (forms != Forms::Listed).then(|| self.new_temporary(Type::Int, span));
        let limit =
            (forms != Forms::ArrayListOrProtocol).then(|| self.new_temporary(Type::Int, span));
        let done = self.new_temporary(Type::Bool, span);
        if let Some(form) = form {
            call(
                self,
                BuiltinFunction::IterationForm,
                collection,
                Vec::new(),
                form,
            );
        }
        let mut initialized = vec![cursor, expected];
        initialized.extend(limit);
        for local in initialized {
            self.assign(
                Place::local(local),
                Rvalue::Use(Operand::Constant(Constant::Int(0))),
                span,
            );
        }
        // The iterator is live on every path, so that every path through the loop sees one
        // storage state; on an `ArrayList` it holds the zero word, never read, whose drop
        // when the loop ends tests it and releases nothing (no count pair a loop).
        let iterator = self.declare_binding(protocol.iterator, span);
        let header = self.new_block();
        // The blocks that start the `ArrayList` form, the state list's and the protocol's.
        let (on_array_list, on_listed, on_protocol) = match forms {
            Forms::Listed => (None, self.current, None),
            Forms::ArrayListOrProtocol => {
                let (array_list, other) = self.switch_on_form(form, 0, span);
                (Some(array_list), None, Some(other))
            }
            Forms::All => {
                let (array_list, other) = self.switch_on_form(form, 0, span);
                self.current = Some(other);
                let (listed, protocol) = self.switch_on_form(form, 1, span);
                (Some(array_list), Some(listed), Some(protocol))
            }
        };
        if let Some(on_array_list) = on_array_list {
            self.current = Some(on_array_list);
            call(
                self,
                BuiltinFunction::ArrayListModifications,
                collection,
                Vec::new(),
                expected,
            );
            let iterator_ty = self.local_type(iterator).clone();
            self.assign(
                Place::local(iterator),
                Rvalue::Use(Operand::Constant(Constant::Null(iterator_ty))),
                span,
            );
            self.goto(header, span);
        }
        // A state list: the share of its `ArrayList` the member gives, through a borrow of the
        // collection (a member's receiver is lent), in place of the collection's own share,
        // which is dropped, so that the `ArrayList` form's steps walk the collection's local;
        // its count and its length when the loop starts (Compose's iterator's `structure` and
        // `list.size`). The iterator's local, which nothing reads, is the zero word as on an
        // `ArrayList`.
        if let Some(on_listed) = on_listed {
            self.current = Some(on_listed);
            let collection_ty = self.local_type(collection).clone();
            let list = self.new_temporary(collection_ty, span);
            call(
                self,
                BuiltinFunction::IterationList,
                collection,
                Vec::new(),
                list,
            );
            self.emit_drop(Place::local(collection), span);
            self.assign(
                Place::local(collection),
                Rvalue::Use(Operand::Move(Place::local(list), span)),
                span,
            );
            if self.current.is_some() {
                call(
                    self,
                    BuiltinFunction::ArrayListModifications,
                    collection,
                    Vec::new(),
                    expected,
                );
                call(
                    self,
                    BuiltinFunction::ArrayListLength,
                    collection,
                    Vec::new(),
                    limit.expect("the state list's form has its length"),
                );
                let iterator_ty = self.local_type(iterator).clone();
                self.assign(
                    Place::local(iterator),
                    Rvalue::Use(Operand::Constant(Constant::Null(iterator_ty))),
                    span,
                );
                self.goto(header, span);
            }
        }
        if let Some(on_protocol) = on_protocol {
            self.current = Some(on_protocol);
            self.push_scope(span);
            self.expression_into(Some(&Place::local(iterator)), protocol.iterator_call);
            self.pop_scope();
            if self.current.is_some() {
                self.goto(header, span);
            }
        }
        self.current = Some(header);
        let index = self.open_protocol_loop(id, header);
        let exit = self.loop_exit(index);
        // The blocks that test each form's `hasNext()`.
        let (test_array_list, test_listed, test_protocol) = match forms {
            Forms::Listed => (None, self.current, None),
            Forms::ArrayListOrProtocol => {
                let (array_list, other) = self.switch_on_form(form, 0, span);
                (Some(array_list), None, Some(other))
            }
            Forms::All => {
                let (array_list, other) = self.switch_on_form(form, 0, span);
                self.current = Some(other);
                let (listed, protocol) = self.switch_on_form(form, 1, span);
                (Some(array_list), Some(listed), Some(protocol))
            }
        };
        // `hasNext()` of an `ArrayList`: the cursor against the length, the exit first.
        let next_array_list = test_array_list.map(|test| {
            let length = length.expect("the ArrayList's form has its length");
            self.current = Some(test);
            call(
                self,
                BuiltinFunction::ArrayListLength,
                collection,
                Vec::new(),
                length,
            );
            self.assign(
                Place::local(done),
                Rvalue::Binary(
                    BinaryOperator::Equal,
                    Operand::Copy(Place::local(cursor), span),
                    Operand::Copy(Place::local(length), span),
                ),
                span,
            );
            let (next, finished) =
                self.switch_exit_first(Operand::Copy(Place::local(done), span), span);
            self.current = Some(finished);
            self.goto(exit, span);
            next
        });
        // `hasNext()` of a state list's iterator: the cursor against the length the list had
        // when the loop started, the exit first; its step is the `ArrayList`'s.
        let next_listed = test_listed.map(|test| {
            self.current = Some(test);
            self.assign(
                Place::local(done),
                Rvalue::Binary(
                    BinaryOperator::GreaterOrEqual,
                    Operand::Copy(Place::local(cursor), span),
                    Operand::Copy(
                        Place::local(limit.expect("the state list's form has its length")),
                        span,
                    ),
                ),
                span,
            );
            let done = Operand::Copy(Place::local(done), span);
            let (next, finished) = match next_array_list {
                Some(next) => {
                    let finished = self.new_block();
                    let kind = TerminatorKind::SwitchInt {
                        value: done,
                        targets: vec![(0, next)],
                        otherwise: finished,
                    };
                    self.terminate(kind, span);
                    (next, finished)
                }
                None => self.switch_exit_first(done, span),
            };
            self.current = Some(finished);
            self.goto(exit, span);
            next
        });
        // The iterator's `hasNext()`.
        let next_protocol = test_protocol.and_then(|test| {
            self.current = Some(test);
            let (next, finished) = self.loop_test(span, |builder, result| {
                builder.expression_into(Some(result), protocol.has_next)
            })?;
            self.current = Some(finished);
            self.goto(exit, span);
            Some(next)
        });
        // The iteration's scope, its variable and the element's word, live on every path: the
        // first form's block declares them, the others' make them live.
        // The `ArrayList`'s step, which a state list's shares, or the state list's alone.
        let next_list = next_array_list.or(next_listed);
        let firsts = [next_list, next_protocol];
        let Some(first) = firsts.iter().flatten().next().copied() else {
            self.current = None;
            self.close_loop();
            return;
        };
        self.current = Some(first);
        let body_exit = self.block_exit_span(body);
        self.push_block_scope(body_exit);
        let variable_local = self.declare_binding(variable, span);
        self.push_scope(span);
        let word = self.declare_binding(array_list.word, span);
        let bound = self.new_block();
        let mut entered = false;
        let mut enter = |builder: &mut Self, block: BlockId| {
            builder.current = Some(block);
            if entered {
                builder.push_statement(StatementKind::StorageLive(variable_local), span);
                builder.push_statement(StatementKind::StorageLive(word), span);
            }
            entered = true;
        };
        // `next()` of a list: the word at the cursor, after the count's check.
        let next = |builder: &mut Self, list: LocalId| {
            call(
                builder,
                BuiltinFunction::ArrayListNext,
                list,
                vec![
                    Operand::Copy(Place::local(cursor), span),
                    Operand::Copy(Place::local(expected), span),
                ],
                word,
            );
            builder.assign(
                Place::local(cursor),
                Rvalue::Binary(
                    BinaryOperator::Add,
                    Operand::Copy(Place::local(cursor), span),
                    Operand::Constant(Constant::Int(1)),
                ),
                span,
            );
            builder.goto(bound, span);
        };
        if let Some(block) = next_list {
            enter(self, block);
            next(self, collection);
        }
        // The iterator's `next()`, its word before the unbox.
        if let Some(block) = next_protocol {
            enter(self, block);
            self.push_scope(span);
            self.expression_into(Some(&Place::local(word)), array_list.next_word);
            self.pop_scope();
            if self.current.is_some() {
                self.goto(bound, span);
            }
        }
        self.current = Some(bound);
        self.expression_into(Some(&Place::local(variable_local)), array_list.element);
        self.pop_scope();
        self.expression_into(None, body);
        self.pop_scope();
        if self.current.is_some() {
            self.goto(header, span);
        }
        self.close_loop();
    }

    /// The forms a loop over the local `collection` can take, by its type: a class whose member
    /// gives the list its loops walk (D11 of `state-objects`) is final, so its objects take that
    /// form alone; an `ArrayList` is never such an object; any other type may hold either.
    fn iteration_forms(&self, collection: LocalId) -> Forms {
        let class = match self.local_type(collection) {
            Type::Rc(contents) => match contents.as_ref() {
                Type::Struct { id, .. } => Some(id),
                _ => None,
            },
            _ => None,
        };
        match class {
            Some(id)
                if self
                    .types
                    .class(id)
                    .is_some_and(|class| class.iteration_list.is_some()) =>
            {
                Forms::Listed
            }
            Some(id) if id.module == ARRAY_LIST_MODULE && id.name == ARRAY_LIST_NAME => {
                Forms::ArrayListOrProtocol
            }
            _ => Forms::All,
        }
    }

    /// Branches on the loop's form, the `Int` local `form`, returning the block for the form
    /// `value` and the block for the others; `value` is the switch's one target, so the form
    /// `0` is one test of the word against zero.
    fn switch_on_form(
        &mut self,
        form: Option<LocalId>,
        value: u64,
        span: Span,
    ) -> (BlockId, BlockId) {
        let form = form.expect("a loop of several forms has its form");
        let on_value = self.new_block();
        let otherwise = self.new_block();
        let kind = TerminatorKind::SwitchInt {
            value: Operand::Copy(Place::local(form), span),
            targets: vec![(value, on_value)],
            otherwise,
        };
        self.terminate(kind, span);
        (on_value, otherwise)
    }

    /// Opens the loop of the statement `id` whose header, `continue`'s target, is `header`,
    /// and gives its index.
    fn open_protocol_loop(&mut self, id: StatementId, header: BlockId) -> usize {
        let depth = self.scope_depth();
        self.loops.push(LoopContext {
            statement: id,
            break_depth: depth,
            continue_depth: depth,
            exit: None,
            next: Some(header),
            body_scope: None,
            continues: Vec::new(),
        });
        self.loops.len() - 1
    }

    /// Declares the hidden local `binding` in the innermost scope and evaluates `value` into
    /// it, as a `val` declaration does; gives the local.
    fn let_binding(&mut self, binding: TreeLocalId, value: ExpressionId, span: Span) -> LocalId {
        let local = self.declare_binding(binding, span);
        self.push_scope(span);
        self.expression_into(Some(&Place::local(local)), value);
        self.pop_scope();
        local
    }
}

/// The forms the index form of a loop builds ([`Builder::iteration_forms`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Forms {
    /// An `ArrayList`, a state list or the protocol: a value of an interface's type.
    All,
    /// A value of the class `ArrayList`, which is never a state list.
    ArrayListOrProtocol,
    /// A value of a class with an `@IterationList` member, which is final.
    Listed,
}
