//! `for` loops over Kotlin's iteration protocol (D6 of `kotlin-collections`).

use super::{Builder, LoopContext};
use crate::mir::{BorrowOrigin, Callee, Constant, LocalId, Operand, Place, Rvalue};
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
    /// body (D6 of `kotlin-collections`): when the object is an `ArrayList` (the built-in
    /// `ArrayListTest`, which reads its class id), the loop walks it by index as Java's
    /// `ArrayList.Itr` does, the count of changes read once into `expected`, the length tested
    /// against the cursor before each iteration, and `ArrayListNext` raising
    /// `ConcurrentModificationException` when the count moved or the cursor passed the length;
    /// any other object takes the protocol, its iterator made only then. `fast` is tested at
    /// the loop's start, before each test and before each element, so the body is built once.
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
        let has_next = self.new_temporary(Type::Bool, span);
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
        // storage state: on an `ArrayList` it holds a share of the collection, never read,
        // released with it when the loop ends, so that no path drops a value never written.
        let iterator = self.declare_binding(protocol.iterator, span);
        let started = self.new_block();
        let (on_array_list, on_other) =
            self.switch_on_bool(Operand::Copy(Place::local(fast), span), span);
        self.current = Some(on_array_list);
        call(
            self,
            BuiltinFunction::ArrayListModifications,
            Vec::new(),
            expected,
        );
        // The iterator is an interface's word; a collection of class type is shared and upcast.
        let collection_ty = self.local_type(collection).clone();
        if *self.local_type(iterator) == collection_ty {
            self.assign(
                Place::local(iterator),
                Rvalue::Share(Place::local(collection)),
                span,
            );
        } else {
            let shared = self.new_temporary(collection_ty, span);
            self.assign(
                Place::local(shared),
                Rvalue::Share(Place::local(collection)),
                span,
            );
            self.assign(
                Place::local(iterator),
                Rvalue::Subtype(Operand::Move(Place::local(shared), span)),
                span,
            );
        }
        self.goto(started, span);
        self.current = Some(on_other);
        self.push_scope(span);
        self.expression_into(Some(&Place::local(iterator)), protocol.iterator_call);
        self.pop_scope();
        if self.current.is_some() {
            self.goto(started, span);
        }
        self.current = Some(started);
        let header = self.new_block();
        self.goto(header, span);
        self.current = Some(header);
        let index = self.open_protocol_loop(id, header);
        // `hasNext()`: the cursor against the length, or the iterator's.
        let tested = self.new_block();
        let (test_array_list, test_other) =
            self.switch_on_bool(Operand::Copy(Place::local(fast), span), span);
        self.current = Some(test_array_list);
        call(self, BuiltinFunction::ArrayListLength, Vec::new(), length);
        self.assign(
            Place::local(has_next),
            Rvalue::Binary(
                BinaryOperator::NotEqual,
                Operand::Copy(Place::local(cursor), span),
                Operand::Copy(Place::local(length), span),
            ),
            span,
        );
        self.goto(tested, span);
        self.current = Some(test_other);
        self.push_scope(span);
        self.expression_into(Some(&Place::local(has_next)), protocol.has_next);
        self.pop_scope();
        if self.current.is_some() {
            self.goto(tested, span);
        }
        self.current = Some(tested);
        let (iteration, finished) =
            self.switch_on_bool(Operand::Copy(Place::local(has_next), span), span);
        self.current = Some(finished);
        let exit = self.loop_exit(index);
        self.goto(exit, span);
        self.current = Some(iteration);
        let body_exit = self.block_exit_span(body);
        self.push_block_scope(body_exit);
        let variable_local = self.declare_binding(variable, span);
        // `next()`: the element at the cursor, read as the variable's type, or the iterator's.
        let bound = self.new_block();
        let (next_array_list, next_other) =
            self.switch_on_bool(Operand::Copy(Place::local(fast), span), span);
        self.current = Some(next_array_list);
        self.push_scope(span);
        let word = self.declare_binding(array_list.word, span);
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
        self.expression_into(Some(&Place::local(variable_local)), array_list.element);
        self.pop_scope();
        if self.current.is_some() {
            self.goto(bound, span);
        }
        self.current = Some(next_other);
        self.push_scope(span);
        self.expression_into(Some(&Place::local(variable_local)), protocol.next);
        self.pop_scope();
        if self.current.is_some() {
            self.goto(bound, span);
        }
        self.current = Some(bound);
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
