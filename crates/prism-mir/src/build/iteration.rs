//! `for` loops over Kotlin's iteration protocol (D6 of `kotlin-collections`).

use super::{Builder, LoopContext};
use crate::mir::Place;
use prism_ast::Span;
use prism_typed_tree::{ExpressionId, IterationProtocol, LocalId as TreeLocalId, StatementId};

impl Builder<'_> {
    /// `for (x in y)` by Kotlin's protocol: `y` is evaluated once into the loop's `collection`
    /// local and `iterator()` once into its `iterator` local, both in the scope of the `for`
    /// statement, released when the loop ends; the header, `continue`'s target, evaluates
    /// `hasNext()` and leaves the loop when it is `false`; each iteration binds the variable,
    /// in a fresh scope released at the iteration's end, to `next()`'s result.
    pub(super) fn lower_protocol_for(
        &mut self,
        id: StatementId,
        variable: TreeLocalId,
        iterable: ExpressionId,
        protocol: &IterationProtocol,
        body: ExpressionId,
        span: Span,
    ) {
        self.let_binding(protocol.collection, iterable, span);
        if self.current.is_none() {
            return;
        }
        self.let_binding(protocol.iterator, protocol.iterator_call, span);
        if self.current.is_none() {
            return;
        }
        let header = self.new_block();
        self.goto(header, span);
        self.current = Some(header);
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
        let index = self.loops.len() - 1;
        let tested = self.branch_on(span, |builder, result| {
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

    /// Declares the hidden local `binding` in the innermost scope and evaluates `value` into
    /// it, as a `val` declaration does.
    fn let_binding(&mut self, binding: TreeLocalId, value: ExpressionId, span: Span) {
        let local = self.declare_binding(binding, span);
        self.push_scope(span);
        self.expression_into(Some(&Place::local(local)), value);
        self.pop_scope();
    }
}
