//! Kotlin's iteration protocol in `for` loops (D6 of `kotlin-collections`).
//!
//! `for (x in e)` over a type whose `iterator()` is an `operator` member or extension evaluates
//! `e` once into a hidden local, calls `iterator()` on it once into a second hidden local, then
//! `hasNext()` before each iteration and `next()` for each element, each an `operator` member
//! or extension of the iterator's type. The calls are ordinary operator calls over the two
//! locals, so members, interface members, inherited and generic ones are found and dispatched
//! as any call. The cursor protocol of old-model types (D11 of `operator-conventions`) is kept
//! for a type whose `hasNext` takes a cursor. The work is three operator lookups per loop.

use super::operators::OperatorUse;
use super::TypeChecker;
use crate::error::TypeError;
use crate::scope::SymbolKind;
use crate::types::Type;
use crate::Mutability;
use prism_ast::expr::{Expr, ExprKind};
use prism_typed_tree::{
    ArrayListIteration, ExpressionId, ForIteration, IterationProtocol, LocalKind, SpelledOperator,
};

/// The types a `for` loop walks by index when their object is an `ArrayList` (D6 of
/// `kotlin-collections`): the class, and the interfaces it implements, by module and name.
const ARRAY_LIST_VIEWS: [(&str, &str); 7] = [
    ("prism/collections/array_list", "ArrayList"),
    ("prism/collections/iterable", "Iterable"),
    ("prism/collections/iterable", "MutableIterable"),
    ("prism/collections/collection", "Collection"),
    ("prism/collections/collection", "MutableCollection"),
    ("prism/collections/list", "List"),
    ("prism/collections/list", "MutableList"),
];

impl TypeChecker {
    /// Whether a `for` loop over a value of type `collection` takes Kotlin's protocol: the type
    /// has an `iterator` function, and no `hasNext` of its own taking a cursor (which the cursor
    /// protocol of old-model types declares).
    pub(super) fn takes_kotlin_iteration(&self, collection: &Type) -> bool {
        let mut layers = Vec::new();
        let (iterator, _) =
            self.find_extension_through_indirection(collection.clone(), "iterator", &mut layers);
        if matches!(
            iterator,
            super::extensions::ExtensionLookup::None
                | super::extensions::ExtensionLookup::MissingContext(_)
        ) {
            return false;
        }
        let mut layers = Vec::new();
        let (has_next, _) =
            self.find_extension_through_indirection(collection.clone(), "hasNext", &mut layers);
        match has_next {
            super::extensions::ExtensionLookup::Found { extension, .. } => !matches!(
                &extension.symbol.kind,
                SymbolKind::Function { fn_type: Type::Fn { params, .. }, .. } if params.len() == 1
            ),
            _ => true,
        }
    }

    /// The iteration of a `for` loop over `peeled` (the iterable read through its layers) by
    /// Kotlin's protocol: the iterable's node, consumed into the protocol's `collection` local,
    /// the protocol, and the variable's type. A part of the protocol that is missing or not
    /// declared `operator` is `E4002` naming it, and the loop then iterates nothing typed.
    pub(super) fn kotlin_iteration(
        &mut self,
        iterable: &Expr,
        peeled: ExpressionId,
    ) -> (ExpressionId, ForIteration, Type) {
        let span = iterable.span;
        let collection_ty = self.ty(peeled);
        let value = self.consume(peeled);
        let (collection, collection_name) =
            self.hidden_local("collection", collection_ty.clone(), span);
        let iterator_call = self.protocol_operator(
            "iterator",
            &collection_name,
            span,
            &format!("'{}' cannot be iterated by a 'for' loop", iterable),
        );
        let iterator_ty = self.ty(iterator_call);
        let (iterator, iterator_name) = self.hidden_local("iterator", iterator_ty.clone(), span);
        let has_next = self.protocol_operator(
            "hasNext",
            &iterator_name,
            span,
            &format!(
                "the iterator '{}' of '{}' cannot be iterated by a 'for' loop: it needs 'operator fun hasNext(): Boolean'",
                iterator_ty, iterable
            ),
        );
        let has_next_ty = self.ty(has_next);
        if !matches!(has_next_ty, Type::Bool | Type::Error) {
            self.errors.push(TypeError::MissingOperatorFunction {
                message: format!(
                    "the 'hasNext' of the iterator '{}' returns '{}', where a 'for' loop needs 'Boolean'",
                    iterator_ty, has_next_ty
                ),
                receiver: iterator_ty.clone(),
                function: "hasNext".to_string(),
                help: Some("declare 'operator fun hasNext(): Boolean'".to_string()),
                span,
                import_suggestions: Vec::new(),
            });
        }
        let next = self.protocol_operator(
            "next",
            &iterator_name,
            span,
            &format!(
                "the iterator '{}' of '{}' cannot be iterated by a 'for' loop: it needs 'operator fun next()'",
                iterator_ty, iterable
            ),
        );
        let element = self.ty(next);
        let array_list =
            self.array_list_iteration(&collection_ty, &iterator_ty, &element, next, span);
        let protocol = IterationProtocol {
            collection,
            iterator,
            iterator_call,
            has_next,
            next,
            element: element.clone(),
            array_list,
        };
        (value, ForIteration::Protocol(Box::new(protocol)), element)
    }

    /// The index form of a loop over a value of type `collection` whose elements are of type
    /// `element` (D6 of `kotlin-collections`), when `collection` is `ArrayList` or an interface
    /// it implements, or a class with an `@IterationList` member (`state-objects` D11), and
    /// its `iterator()` gives an interface (`iterator`), which an `ArrayList`
    /// can stand for in the iterator's local: a hidden `val` holding each element's word, which
    /// the MIR writes, its read as `element`, moved out, as `next()`'s result is read, and the
    /// word `next()` itself gives (`next`'s call inside its unbox), which the protocol's form
    /// writes into the same `val`, so that both forms read the element once. `None` for any
    /// other type, which the protocol alone iterates. A comparison of names per loop.
    fn array_list_iteration(
        &mut self,
        collection: &Type,
        iterator: &Type,
        element: &Type,
        next: ExpressionId,
        span: prism_ast::Span,
    ) -> Option<ArrayListIteration> {
        if !matches!(iterator, Type::Interface { .. }) {
            return None;
        }
        // `next()` of a generic interface gives a word, unboxed to the element type.
        let next_word = match self.builder.kind(next) {
            prism_typed_tree::ExpressionKind::Coerce { value, kind } if kind.is_unbox() => *value,
            _ => next,
        };
        if self.ty(next_word) != super::generic_members::nullable_any() {
            return None;
        }
        let (Type::Class { id, .. } | Type::Interface { id, .. }) =
            super::ownership::peel_indirection(collection)
        else {
            return None;
        };
        // A class whose member gives the list its loops walk (`state-objects` D11) takes the
        // index form too: its objects are walked by the form of that list.
        let viewed = ARRAY_LIST_VIEWS
            .iter()
            .any(|(module, name)| id.module == *module && id.name == *name)
            || self
                .types
                .class(id)
                .is_some_and(|class| class.iteration_list.is_some());
        if !viewed || *element == Type::Error {
            return None;
        }
        let (word, word_name) =
            self.hidden_local("element", super::generic_members::nullable_any(), span);
        let target = Expr::new(ExprKind::Ident(word_name), span);
        // A `Copy` element is read out of the word in place; any other is moved out of its
        // local, which the element then owns: no count pair per element (a word read as a
        // value would be shared, D-020).
        let read = self.infer_read(&target);
        let element = if self.is_copy(element) {
            self.read_word(read, element, true, span)
        } else {
            let place = self.as_place(read);
            let ty = self.ty(place);
            let moved = self.add(prism_typed_tree::ExpressionKind::Move { place }, ty, span);
            self.read_word(moved, element, false, span)
        };
        Some(ArrayListIteration {
            word,
            element,
            next_word,
        })
    }

    /// Binds a hidden `val` of the loop, named `<role>#<n>`, which no source can name.
    fn hidden_local(
        &mut self,
        role: &str,
        ty: Type,
        span: prism_ast::Span,
    ) -> (prism_typed_tree::LocalId, String) {
        self.synthesized_names += 1;
        let name = format!("{}#{}", role, self.synthesized_names);
        let symbol = self.bind_local(&name, ty, Mutability::Val, LocalKind::Let, span);
        let local = Self::local_of(&symbol).expect("a bound local");
        self.define_local(symbol);
        (local, name)
    }

    /// The call of the protocol's operator `name` on the hidden local `receiver`, or an error
    /// node after `E4002` with `message` when it has none or it is not declared `operator`.
    fn protocol_operator(
        &mut self,
        name: &str,
        receiver: &str,
        span: prism_ast::Span,
        message: &str,
    ) -> ExpressionId {
        let target = Expr::new(ExprKind::Ident(receiver.to_string()), span);
        let receiver_node = self.infer_read(&target);
        let receiver_ty = self.ty(receiver_node);
        if receiver_ty == Type::Error {
            return self.error_node(vec![receiver_node], span);
        }
        let called = self.call_operator(OperatorUse {
            operator: SpelledOperator::For,
            name,
            target: &target,
            receiver: receiver_node,
            is_place: true,
            writable: false,
            args: &[],
            span,
            expected: None,
        });
        match called {
            Ok(call) => call,
            Err(miss) => {
                let reached = super::ownership::peel_indirection(&receiver_ty).clone();
                let declaration = match name {
                    "hasNext" => "operator fun hasNext(): Boolean".to_string(),
                    _ => format!("operator fun {}.{}()", reached, name),
                };
                self.report_missing_operator(
                    miss,
                    message.to_string(),
                    &reached,
                    name,
                    declaration,
                    format!("{}?.{}()", receiver, name),
                    span,
                );
                self.error_node(vec![receiver_node], span)
            }
        }
    }
}
