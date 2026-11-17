//! `for` loops over Kotlin's iteration protocol (D6 of `kotlin-collections`).

use super::{Builder, LoopContext};
use crate::mir::{BorrowOrigin, Callee, Constant, LocalId, Operand, Place, Rvalue, StatementKind};
use prism_ast::Span;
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

    /// The loop of `protocol` over the value of the local `collection`, in two forms with one
    /// body (D6 of `kotlin-collections`, its shape D25): when the object is an `ArrayList` (the
    /// built-in `ArrayListTest`, which reads its class id, once), the loop walks it by index as
    /// Java's `ArrayList.Itr` does: the count of changes read once into `expected`, the cursor
    /// against the length at the head of each iteration, and `ArrayListNext` raising
    /// `ConcurrentModificationException` when the count moved; any other object takes the
    /// protocol, its iterator made only then. `fast` is tested once an iteration, at the head,
    /// and each form's test switches to the exit first ([`Self::loop_test`]). Both forms write
    /// the element's word into the one hidden local `array_list.word` (on the protocol's form,
    /// `next()`'s word before its unbox), which `array_list.element` then reads into the
    /// variable: the element is read, and the body built, once. On an `ArrayList` the
    /// iterator's local holds the zero word, which nothing reads and whose drop does nothing.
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
        let shared = Type::Reference {
            mutable: false,
            inner: Box::new(self.local_type(collection).clone()),
        };
        let borrow = |builder: &mut Self| {
            let receiver = builder.new_temporary(shared.clone(), span);
            builder.assign(
                Place::local(receiver),
                Rvalue::Borrow {
                    mutable: false,
                    origin: BorrowOrigin::Receiver,
                    place: Place::local(collection),
                },
                span,
            );
            receiver
        };
        // `builtin(&collection, more...)` into `destination`, its borrow in a scope of its own.
        let call = |builder: &mut Self,
                    builtin: BuiltinFunction,
                    more: Vec<Operand>,
                    destination: LocalId| {
            builder.push_scope(span);
            let receiver = borrow(builder);
            let mut arguments = vec![Operand::Move(Place::local(receiver), span)];
            let mut parameters = vec![shared.clone()];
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
        let fast = self.new_temporary(Type::Bool, span);
        let cursor = self.new_temporary(Type::Int, span);
        let expected = self.new_temporary(Type::Int, span);
        let length = self.new_temporary(Type::Int, span);
        let done = self.new_temporary(Type::Bool, span);
        call(self, BuiltinFunction::ArrayListTest, Vec::new(), fast);
        self.assign(
            Place::local(cursor),
            Rvalue::Use(Operand::Constant(Constant::Int(0))),
            span,
        );
        self.assign(
            Place::local(expected),
            Rvalue::Use(Operand::Constant(Constant::Int(0))),
            span,
        );
        // The iterator is live on both paths, so that every path through the loop sees one
        // storage state; on an `ArrayList` it holds the zero word, never read, whose drop
        // when the loop ends tests it and releases nothing (no count pair a loop).
        let iterator = self.declare_binding(protocol.iterator, span);
        let header = self.new_block();
        let (on_array_list, on_other) =
            self.switch_on_bool(Operand::Copy(Place::local(fast), span), span);
        self.current = Some(on_array_list);
        call(
            self,
            BuiltinFunction::ArrayListModifications,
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
        self.current = Some(on_other);
        self.push_scope(span);
        self.expression_into(Some(&Place::local(iterator)), protocol.iterator_call);
        self.pop_scope();
        if self.current.is_some() {
            self.goto(header, span);
        }
        self.current = Some(header);
        let index = self.open_protocol_loop(id, header);
        let (test_array_list, test_other) =
            self.switch_on_bool(Operand::Copy(Place::local(fast), span), span);
        // `hasNext()` of an `ArrayList`: the cursor against the length, the exit first.
        self.current = Some(test_array_list);
        call(self, BuiltinFunction::ArrayListLength, Vec::new(), length);
        self.assign(
            Place::local(done),
            Rvalue::Binary(
                BinaryOperator::Equal,
                Operand::Copy(Place::local(cursor), span),
                Operand::Copy(Place::local(length), span),
            ),
            span,
        );
        let (next_array_list, finished) =
            self.switch_exit_first(Operand::Copy(Place::local(done), span), span);
        self.current = Some(finished);
        let exit = self.loop_exit(index);
        self.goto(exit, span);
        // The iterator's `hasNext()`.
        self.current = Some(test_other);
        let next_other = match self.loop_test(span, |builder, result| {
            builder.expression_into(Some(result), protocol.has_next)
        }) {
            Some((next_other, finished)) => {
                self.current = Some(finished);
                self.goto(exit, span);
                Some(next_other)
            }
            None => None,
        };
        // The iteration's scope, its variable and the element's word, live on both paths.
        self.current = Some(next_array_list);
        let body_exit = self.block_exit_span(body);
        self.push_block_scope(body_exit);
        let variable_local = self.declare_binding(variable, span);
        self.push_scope(span);
        let word = self.declare_binding(array_list.word, span);
        let bound = self.new_block();
        // `next()` of an `ArrayList`: the word at the cursor, after the count's check.
        call(
            self,
            BuiltinFunction::ArrayListNext,
            vec![
                Operand::Copy(Place::local(cursor), span),
                Operand::Copy(Place::local(expected), span),
            ],
            word,
        );
        self.assign(
            Place::local(cursor),
            Rvalue::Binary(
                BinaryOperator::Add,
                Operand::Copy(Place::local(cursor), span),
                Operand::Constant(Constant::Int(1)),
            ),
            span,
        );
        self.goto(bound, span);
        // The iterator's `next()`, its word before the unbox.
        if let Some(next_other) = next_other {
            self.current = Some(next_other);
            self.push_statement(StatementKind::StorageLive(variable_local), span);
            self.push_statement(StatementKind::StorageLive(word), span);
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

    /// Opens the loop of the statement `id` whose header, `continue`'s target, is `header`,
    /// and gives its index.
    fn open_protocol_loop(&mut self, id: StatementId, header: crate::mir::BlockId) -> usize {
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
