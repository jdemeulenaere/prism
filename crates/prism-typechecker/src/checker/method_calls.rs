//! Method calls: `target.member(args)` on a value.
//!
//! The member resolves, in the order of D6 of `extension-methods`, to a field of function
//! type, a built-in member, an extension of the receiver's type or of a type it reaches, or
//! a function value with a receiver. This module finds it, has the receiver passed and
//! builds the call; reads of extension properties, calls of their getters, are here too.

use super::arguments::{parameter_list, CheckedArguments, GenericSignature, NormalizedArguments};
use super::bodies::InferenceKey;
use super::extensions::{Extension, ExtensionLookup, ReceiverKey};
use super::ownership::{
    clone_target, contents_writable, peel_indirection, peel_references, Layer, ReceiverSite,
    UnboxCall, UNBOX,
};
use super::{operator_declarations, operators, Origin, TypeChecker, THIS};
use crate::error::TypeError;
use crate::inference::Unknowns;
use crate::scope::{Symbol, SymbolKind};
use crate::types::{Type, TypeRelations};
use prism_ast::decl::ReceiverMode;
use prism_ast::expr::{CallArg, Expr, ExprKind};
use prism_ast::Span;
use prism_typed_tree::{
    Argument, BorrowOrigin, BuiltinFunction, Call, Callee, ExpressionId, ExpressionKind,
    SafeNavigationOrigin,
};

/// A call `target.member<type_arguments>(args)` whose target is a value, checked against
/// `expected` when the call is checked against a type.
pub(super) struct MethodCall<'a> {
    pub(super) callee: &'a Expr,
    pub(super) target: &'a Expr,
    pub(super) member: &'a str,
    pub(super) is_safe_nav: bool,
    pub(super) type_arguments: &'a [prism_ast::types::Type],
    pub(super) args: &'a [CallArg],
    pub(super) expected: Option<&'a Type>,
}

/// An extension found for a method call, with what the call passes its receiver from.
pub(super) struct FoundExtension<'a> {
    pub(super) extension: Box<Extension>,
    /// Whether it is the file's own extension, whose type may still be inferred.
    pub(super) own: bool,
    /// The type the extension was found on, at the layer whose type constructor has it.
    pub(super) reached: Type,
    /// The receiver's node, a place read in place or a consumed temporary.
    pub(super) receiver: ExpressionId,
    pub(super) receiver_ty: Type,
    pub(super) is_place: bool,
    pub(super) writable: bool,
    /// The layers looked through to reach `reached`, outermost first.
    pub(super) layers: &'a [Layer],
    /// Whether the extension is called on the payload of a nullable.
    pub(super) through_nullable: bool,
}

/// A function value with a receiver that a call passes a receiver to (D5 of
/// `receiver-lambdas`): whether its receiver is mutable, the layers looked through to reach the
/// receiver's type, and that type.
struct ReceiverValue {
    mutable: bool,
    layers: Vec<Layer>,
    reached: Type,
}

impl TypeChecker {
    /// Checks a call `target.member(args)` (or `target?.member(args)`) whose target is a value,
    /// resolving `member` in the order of D6 of `extension-methods`: a field of the receiver's
    /// struct, the built-in `clone()` of a `Clone` type, the built-in `toString()` of a scalar
    /// and `unbox()` of a box (D6 of `heap-boxes`), the file's own extension, the single
    /// import exporting one, and otherwise the built-in `clone()` (`E4018`) or an unknown member
    /// (`E4006`).
    ///
    /// The receiver is classified like an argument before its type is known: a place, or a `?.`
    /// chain of fields over one, is read in place, and anything else is evaluated into a consumed
    /// temporary.
    pub(super) fn infer_method_call(&mut self, call: MethodCall, span: Span) -> ExpressionId {
        let MethodCall {
            callee,
            target,
            member,
            is_safe_nav,
            type_arguments,
            args,
            expected,
        } = call;
        // `super.name(...)` calls the implementation the class inherits (D5 of
        // `interfaces-and-inheritance`), on `this` upcast to the supertype that gives it.
        if let ExprKind::Super { qualifier } = &target.kind {
            let receiver = self.super_class(target.span).and_then(|class| {
                let owner = self.super_target(&class, qualifier.as_ref(), member, span)?;
                // An overloaded name is chosen among the supertype's members by the call's
                // arguments (D3 of `class-constructors-and-overloads`).
                let owner = if self.overloaded_member_names.contains(member) {
                    owner
                } else {
                    self.super_implementer(&owner, &super::classes::function_key(member))
                };
                self.super_receiver(&owner, target.span)
            });
            let Some(receiver) = receiver else {
                let children = args
                    .iter()
                    .map(|arg| self.abandoned_argument(&arg.value))
                    .collect();
                return self.error_node(children, span);
            };
            self.builder.super_receivers.insert(receiver);
            let call = MethodCall {
                callee,
                target,
                member,
                is_safe_nav,
                type_arguments,
                args,
                expected,
            };
            let id = self.method_call_on(call, receiver, false, false, span);
            // The call itself never dispatches; the member calls among its arguments do.
            self.make_direct(id);
            self.redirect_to_any_default(id, member);
            return id;
        }
        let is_place = self.is_place(target) || self.is_optional_place(target);
        let (receiver, writable) = self.with_origin(Origin::Value, |c| {
            if is_place && is_safe_nav {
                // The receiver of `?.` is tested against `null`: its place is read at its
                // declared type (D15 and D29 of `smart-casts`).
                c.infer_declared_place(target)
            } else if is_place {
                c.infer_place(target)
            } else {
                (c.with_consuming(true, |c| c.infer_expr(target)), true)
            }
        });
        let call = MethodCall {
            callee,
            target,
            member,
            is_safe_nav,
            type_arguments,
            args,
            expected,
        };
        self.method_call_on(call, receiver, is_place, writable, span)
    }

    // Also ownership: `clone()`, `unbox()` and the layers of the receiver.
    /// Types the method call `call` on `receiver`, the node of its already inferred target, a
    /// place (`is_place`) that may be written (`writable`) or a value: a field of function type
    /// first, then the built-ins, then an extension (the `extension-functions` spec). A string
    /// template's `toString()` part is resolved here too (D6 of `string-templates`).
    pub(super) fn method_call_on(
        &mut self,
        call: MethodCall,
        mut receiver: ExpressionId,
        mut is_place: bool,
        writable: bool,
        span: Span,
    ) -> ExpressionId {
        let MethodCall {
            callee,
            target,
            member,
            is_safe_nav,
            type_arguments,
            args,
            expected,
        } = call;
        let mut receiver_ty = self.ty(receiver);
        // A member the narrowed type does not have is looked up in the other types known of
        // the path, then its declared type, as Kotlin's intersection types do (D10 of
        // `class-constructors-and-overloads`).
        if let Some(retyped) = self.read_as_type_with_member(receiver, member) {
            receiver_ty = retyped;
        }
        if receiver_ty == Type::Error {
            return self.give_up_call(receiver, args, span);
        }
        // A member of a class or interface whose file is not imported, its own or inherited:
        // `E4014` (owner's decision 6 of `kotlin-collections`).
        match self.receiver_through_imports(receiver, member, callee.span) {
            Ok(Some(upcast)) => {
                receiver = upcast;
                receiver_ty = self.ty(receiver);
                is_place = false;
            }
            Ok(None) => {}
            Err(()) => return self.give_up_call(receiver, args, span),
        }
        // `toString()`, `hashCode()` and `compareTo` of an enum class's value (D9 of
        // `data-enum-sealed`).
        if let (Type::EnumClass(id), false) = (peel_indirection(&receiver_ty), is_safe_nav) {
            let id = id.clone();
            if let Some(call) = self.enum_class_method(&id, receiver, member, args, span) {
                return call;
            }
        }

        // A synthesized interface thunk forwarding to an inherited implementation calls the
        // implementing supertype directly so supertype declaration order cannot cycle back into
        // the thunk's own interface table.
        if let Some((ref thunk_class, ref target_owner, ref target_name)) = self.thunk_target {
            if target_name == member
                && matches!(peel_indirection(&receiver_ty), Type::Class { id, .. } if id == thunk_class)
            {
                let target_owner = target_owner.clone();
                let upcast = self.receiver_upcast_to(receiver, &target_owner);
                let call = MethodCall {
                    callee,
                    target,
                    member,
                    is_safe_nav,
                    type_arguments,
                    args,
                    expected,
                };
                return self.method_call_on(call, upcast, false, false, span);
            }
        }

        // A member the receiver's type inherits is called on the receiver upcast to the
        // supertype that declares it (D6 of `interfaces-and-inheritance`). When an extension
        // of the receiver's own type has the name too, the call chooses among the members and
        // it first, and the receiver is upcast to the chosen member's owner after (D3 of
        // `class-constructors-and-overloads`). Skip upcasting a nullable receiver without `?.`
        // when `/prism/core/pair::to` or `/prism/core/preconditions::use` can accept the nullable
        // receiver directly, preserving its exact subclass type for `T`.
        let nullable_library_fallback = !is_safe_nav
            && matches!(peel_references(&receiver_ty), Type::Nullable(_))
            && args.len() == 1
            && ((member == "to" && type_arguments.is_empty()) || member == "use")
            && self.library_call_as_function(member).is_some();
        let own_extension = matches!(
            peel_indirection(&receiver_ty),
            Type::Class { .. } | Type::Interface { .. }
        ) && !matches!(
            self.find_extension(peel_indirection(&receiver_ty), member),
            ExtensionLookup::None
        );
        if let Some(upcast) = (!own_extension && !nullable_library_fallback)
            .then(|| self.receiver_for_inherited(receiver, member))
            .flatten()
        {
            let call = MethodCall {
                callee,
                target,
                member,
                is_safe_nav,
                type_arguments,
                args,
                expected,
            };
            return self.method_call_on(call, upcast, false, false, span);
        }

        // A member of `Any` on a value of a word type parameter is called on the word it
        // holds; one of its bound's after them (D6 of `generic-classes`).
        if !is_safe_nav {
            if let Type::Parameter(parameter) = peel_indirection(&receiver_ty) {
                if parameter.is_word
                    && self.member(&Type::Any, member).is_none()
                    && parameter.upper_bound.is_some()
                {
                    if let Some(bound) = self.bound_receiver(receiver) {
                        let call = MethodCall {
                            callee,
                            target,
                            member,
                            is_safe_nav,
                            type_arguments,
                            args,
                            expected,
                        };
                        return self.method_call_on(call, bound, false, false, span);
                    }
                }
                if parameter.is_word && self.member(&Type::Any, member).is_some() {
                    let word = self.any_value(receiver);
                    let call = MethodCall {
                        callee,
                        target,
                        member,
                        is_safe_nav,
                        type_arguments,
                        args,
                        expected,
                    };
                    return self.method_call_on(call, word, false, false, span);
                }
            }
        }
        // A member of `Any` is found on a class value after the class's own members and
        // before any extension (D9 and D16 of `classes`): the object is the word it is called
        // on. A safe call (`?.`) unwraps the nullable (including an optional borrow such as
        // `(&List<Int>)?` or `(&T)?`) and runs the same call inside the chain, covering `Any`
        // members, enum class members, and word type parameters' `Any` and upper-bound members.
        if is_safe_nav {
            if let Type::Nullable(inner) = peel_references(&receiver_ty) {
                let through_chain = (member == "use"
                    && args.len() == 1
                    && self.library_call_as_function("use").is_some()
                    && !self.has_field(inner, "use")
                    && self.receiver_value("use", inner).is_none()
                    && matches!(
                        self.find_extension_through_indirection(
                            inner.as_ref().clone(),
                            "use",
                            &mut Vec::new()
                        )
                        .0,
                        ExtensionLookup::None
                    ))
                    || match peel_indirection(inner) {
                        Type::Class { id, .. } | Type::Interface { id, .. } => {
                            self.class_member(id, member).is_none()
                                && self.member(&Type::Any, member).is_some()
                        }
                        Type::EnumClass(_) => {
                            matches!(member, "toString" | "hashCode" | "compareTo")
                        }
                        Type::Parameter(parameter) if parameter.is_word => {
                            self.member(&Type::Any, member).is_some()
                                || matches!(
                                    parameter.upper_bound.as_deref(),
                                    Some(Type::Class { .. } | Type::Interface { .. })
                                )
                        }
                        _ => false,
                    };
                if through_chain {
                    let (joined, unwrapped) = self.open_chain(receiver);
                    let call = MethodCall {
                        callee,
                        target,
                        member,
                        is_safe_nav: false,
                        type_arguments,
                        args,
                        expected,
                    };
                    let receivers = self.chain_receivers(joined, unwrapped);
                    let (result, _) = self.in_operand(&receivers, |c| {
                        c.method_call_on(call, unwrapped, is_place, writable, span)
                    });
                    let chain =
                        self.close_chain(joined, result, SafeNavigationOrigin::Written, span);
                    self.builder.flow.set_chain(chain, receivers);
                    return chain;
                }
            }
        }
        if !is_safe_nav {
            if let Type::Class { id, .. } | Type::Interface { id, .. } =
                peel_indirection(&receiver_ty)
            {
                if self.class_member(id, member).is_none()
                    && self.member(&Type::Any, member).is_some()
                {
                    let object = self.peel_indirection_nodes(receiver);
                    let object = self.consume(object);
                    let word = self.coerce_to(object, &Type::Any);
                    let call = MethodCall {
                        callee,
                        target,
                        member,
                        is_safe_nav,
                        type_arguments,
                        args,
                        expected,
                    };
                    return self.method_call_on(call, word, false, false, span);
                }
            }
        }

        // 1. A field takes precedence over everything else, but a member function of a class
        // named like one of its properties, which is what a call names (D9 of `classes`).
        let member_function = match peel_indirection(&receiver_ty) {
            Type::Class { id, .. } | Type::Interface { id, .. } => {
                self.class_function(id, member).is_some()
            }
            _ => false,
        };
        if !member_function && self.has_field(&receiver_ty, member) {
            let (field, is_var) =
                self.build_member_access(receiver, member, is_safe_nav, callee.span);
            let field_ty = self.ty(field);
            // A field of a type that is not a function type calls its `invoke` (D12 of
            // `operator-conventions`).
            if !is_safe_nav && operators::calls_invoke(&field_ty) {
                let writable = match is_var {
                    // A `var` field is a mutable place whatever its path (D1 of
                    // `mutable-fields-through-references`).
                    Some(is_var) => is_var,
                    None => contents_writable(&receiver_ty, writable),
                };
                return self.invoke_value(callee, field, true, writable, args, expected, span);
            }
            return self.call_with_type(
                callee,
                Some(field),
                field_ty,
                false,
                type_arguments,
                args,
                expected,
                span,
                None,
            );
        }

        // A drop hook is a member of its type that is never called by name (D3 of
        // `drop-and-clone-hooks`), through any `&`, `&mut`, `Heap<T>` or `?.`.
        if member == "drop" {
            let target_ty = clone_target(&receiver_ty, is_safe_nav).0;
            if let Some(id) = peel_indirection(&target_ty).nominal_id() {
                if self.types.has_drop_hook(id) {
                    let type_name = peel_indirection(&target_ty).to_string();
                    let call = self.give_up_call(receiver, args, span);
                    self.errors.push(TypeError::DropHookCalled {
                        type_name,
                        span: callee.span,
                    });
                    return call;
                }
            }
        }

        // A collection is an object, shared: `clone()` would give the same list, so it is
        // rejected with the copy to write (D11 of `kotlin-collections`).
        if member == "clone" && self.is_collection(peel_references(&receiver_ty)) {
            self.errors.push(TypeError::UnknownField {
                target_type: peel_references(&receiver_ty).clone(),
                field_name: member.to_string(),
                span: callee.span,
                help: Some(
                    "a collection is an object, shared rather than cloned: copy its elements with 'toList()' or 'toMutableList()' ('import /prism/collections/to_list')"
                        .to_string(),
                ),
                import_suggestions: Vec::new(),
            });
            return self.error_node(vec![receiver], span);
        }
        // 2. The built-in `clone()` of a `Clone` type. A scalar's `toString()` is a member of
        // `/prism/core`, called as any member (D4 of `core-library-in-prism`).
        if member == "clone" && self.is_clone(&clone_target(&receiver_ty, is_safe_nav).0) {
            return self.infer_clone_call(receiver, is_safe_nav, args, span);
        }
        // The built-in `invoke(...)` of a function value (`f.invoke(...)`, `f?.invoke(...)`).
        if member == "invoke"
            && matches!(clone_target(&receiver_ty, is_safe_nav).0, Type::Fn { .. })
        {
            let (fn_ty, nullable) = clone_target(&receiver_ty, is_safe_nav);
            let call_expected = if nullable {
                expected.and_then(|ty| match ty {
                    Type::Nullable(inner) => Some(inner.as_ref()),
                    _ => None,
                })
            } else {
                expected
            };
            // Direct `?.invoke(...)` on an adapted nullable generic function value (e.g.
            // `button.onClick?.invoke(42)`): unwrap the adapter before opening the safe-nav
            // chain so the stored erased closure is called directly with zero adapter allocation.
            if nullable {
                let peeled = self.peel_reference_nodes(receiver);
                let is_nullable_fn_adapter = matches!(
                    self.builder.kind(peeled),
                    ExpressionKind::Coerce {
                        value: inner,
                        kind: prism_typed_tree::CoercionKind::AdaptFunction { .. },
                    } if matches!(self.ty(*inner), Type::Nullable(ref f) if matches!(**f, Type::Fn { .. }))
                );
                if is_nullable_fn_adapter {
                    if let Some((unwrapped, Type::Nullable(erased_fn))) =
                        self.unwrap_adapt_function(peeled)
                    {
                        let (joined, base) = self.open_chain(unwrapped);
                        let call = self.call_fn_value_in_form(
                            callee,
                            base,
                            fn_ty,
                            *erased_fn,
                            type_arguments,
                            args,
                            span,
                        );
                        return self.close_chain(joined, call, SafeNavigationOrigin::Written, span);
                    }
                }
            }
            let (joined, base) = if nullable {
                self.open_chain(receiver)
            } else {
                (None, receiver)
            };
            let callee_node = self.peel_reference_nodes(base);
            let call = self.call_with_type(
                callee,
                Some(callee_node),
                fn_ty,
                false,
                type_arguments,
                args,
                call_expected,
                span,
                None,
            );
            return if nullable {
                self.close_chain(joined, call, SafeNavigationOrigin::Written, span)
            } else {
                call
            };
        }
        // `toString()`, `hashCode()` and `equals(other)` on a function value (D8 of
        // `shared-function-values`), taking the receiver by borrow so frame or borrowing
        // closures are not promoted.
        if matches!(member, "toString" | "hashCode" | "equals")
            && type_arguments.is_empty()
            && matches!(clone_target(&receiver_ty, is_safe_nav).0, Type::Fn { .. })
        {
            let builtin = match (member, args) {
                ("toString", []) => Some(BuiltinFunction::FunctionText),
                ("hashCode", []) => Some(BuiltinFunction::FunctionHash),
                ("equals", [_]) => Some(BuiltinFunction::FunctionEquals),
                _ => None,
            };
            if let Some(builtin) = builtin {
                let (_, nullable) = clone_target(&receiver_ty, is_safe_nav);
                let (joined, base) = if nullable {
                    self.open_chain(receiver)
                } else {
                    (None, receiver)
                };
                let base = self.peel_reference_nodes(base);
                let arguments = if builtin == BuiltinFunction::FunctionEquals {
                    let arg = &args[0];
                    let checked = self.with_consuming(true, |c| {
                        c.with_origin(Origin::Argument, |c| {
                            c.check_expr(&arg.value, &Type::Any.nullable())
                        })
                    });
                    vec![checked]
                } else {
                    Vec::new()
                };
                let call = self.builtin_member_call(builtin, base, arguments, span);
                return if nullable {
                    self.close_chain(joined, call, SafeNavigationOrigin::Written, span)
                } else {
                    call
                };
            }
        }
        // The built-in `unbox()` of a box behind references (D6 of `heap-boxes`).
        if member == UNBOX && matches!(clone_target(&receiver_ty, is_safe_nav).0, Type::Heap(_)) {
            let call = UnboxCall {
                target,
                receiver,
                is_place,
                is_safe_nav,
                type_arguments,
                args,
            };
            return self.infer_unbox_call(call, span);
        }

        // 3. A local or parameter of a function type with a receiver of the receiver's type,
        // behind any `&`, `&mut` and `Heap<T>` (D5 of `receiver-lambdas`).
        if !is_safe_nav {
            if let Some(value) = self.receiver_value(member, &receiver_ty) {
                let site = ReceiverSite {
                    expr: target,
                    ty: &receiver_ty,
                    is_place,
                    writable,
                    layers: &value.layers,
                    through_nullable: false,
                };
                let argument = self.pass_value_receiver(&site, receiver, &value, member);
                let name = Expr::new(ExprKind::Ident(member.to_string()), callee.span);
                let callee_node = self.infer_expr(&name);
                return self.call_receiver_value(
                    callee,
                    callee_node,
                    argument,
                    type_arguments,
                    args,
                    true,
                    span,
                );
            }
        }

        // 4. An extension on the receiver's type, behind any `&`, `&mut` and `Heap<T>`.
        let (payload, through_nullable) = match peel_references(&receiver_ty) {
            Type::Nullable(inner) => (inner.as_ref().clone(), true),
            other => (other.clone(), false),
        };
        let mut layers = Vec::new();
        let start = if through_nullable {
            // The references around the nullable are looked through too.
            let mut outer = &receiver_ty;
            while let Type::Reference { mutable, inner } = outer {
                layers.push(Layer::Reference { mutable: *mutable });
                outer = inner;
            }
            payload
        } else {
            receiver_ty.clone()
        };
        let (mut lookup, mut reached) =
            self.find_extension_through_indirection(start.clone(), member, &mut layers);
        // A type with only a `mut` accessor is called by its name too (D9 of
        // `operator-conventions`).
        if matches!(lookup, ExtensionLookup::None) && (member == "get" || member == "next") {
            layers.clear();
            if through_nullable {
                let mut outer = &receiver_ty;
                while let Type::Reference { mutable, inner } = outer {
                    layers.push(Layer::Reference { mutable: *mutable });
                    outer = inner;
                }
            }
            let mutable = operator_declarations::mutable_accessor_name(member);
            (lookup, reached) =
                self.find_extension_through_indirection(start, &mutable, &mut layers);
        }
        // An extension found on an ancestor of the receiver's class or interface receives the
        // value as that ancestor (Kotlin's extension resolution), and likewise for a scalar or
        // string reaching an extension on `Comparable<T>`.
        if !matches!(lookup, ExtensionLookup::None) && !through_nullable {
            let value_type = peel_references(&receiver_ty).clone();
            let needs_upcast = match (&value_type, &reached) {
                (
                    Type::Class { id, .. } | Type::Interface { id, .. },
                    Type::Class { id: owner, .. } | Type::Interface { id: owner, .. },
                ) => id != owner && self.types.ancestors(id).contains(owner),
                (found, Type::Interface { id: owner, .. }) => {
                    found.is_comparable_builtin() && owner.is_comparable()
                }
                _ => false,
            };
            if needs_upcast {
                if let Some((upcast, target)) =
                    self.upcast_to_owner(receiver, &value_type, &reached.clone())
                {
                    receiver = upcast;
                    receiver_ty = target.clone();
                    reached = target;
                    is_place = false;
                    layers.clear();
                }
            }
        }
        // A property is read, and the value read is called, as for a field (D6 of
        // `core-library-in-prism`).
        if self.names_extension_property(&reached, member) {
            lookup = ExtensionLookup::None;
        }
        // Several extensions of the name: the call's arguments choose (D9 of `overloads`).
        let mut overloaded = None;
        if matches!(lookup, ExtensionLookup::Overloaded) {
            let name = self.overloaded_table_name(&reached, member);
            if through_nullable && !is_safe_nav {
                // Reported below, as for one extension.
                lookup = match self.any_overload(&reached, &name) {
                    Some(extension) => ExtensionLookup::Found {
                        extension: Box::new(extension),
                        own: false,
                    },
                    None => ExtensionLookup::None,
                };
            } else {
                match self.choose_extension(
                    lookup,
                    &reached,
                    &name,
                    type_arguments,
                    args,
                    false,
                    span,
                ) {
                    Ok((found, call)) => {
                        // A member a supertype declares receives the object as that supertype,
                        // as an inherited member does (D3 of
                        // `class-constructors-and-overloads`).
                        if let ExtensionLookup::Found { extension, .. } = &found {
                            if through_nullable {
                                if let Some(target) =
                                    self.owner_target(&reached, &extension.receiver)
                                {
                                    reached = target;
                                }
                            } else if let Some((upcast, target)) =
                                self.upcast_to_owner(receiver, &reached, &extension.receiver)
                            {
                                receiver = upcast;
                                receiver_ty = target.clone();
                                reached = target;
                                is_place = false;
                            }
                        }
                        lookup = found;
                        overloaded = call.map(|call| (call, name));
                    }
                    Err(mut children) => {
                        children.insert(0, receiver);
                        return self.error_node(children, span);
                    }
                }
            }
        }
        let id = self.call_looked_up_extension(
            MethodCall {
                callee,
                target,
                member,
                is_safe_nav,
                type_arguments,
                args,
                expected,
            },
            lookup,
            reached.clone(),
            receiver,
            receiver_ty,
            is_place,
            writable,
            &layers,
            through_nullable,
            span,
        );
        if let Some((call, name)) = overloaded {
            let source = super::overloads::Source::Extension {
                reached: &reached,
                name: &name,
                operators: false,
            };
            self.finish_overloaded_call(&source, &call, type_arguments, args, false, span);
        }
        id
    }

    /// The name the overloads of `member` on `reached` are kept under in the extension
    /// tables: `member`, or the `mut` accessor's own name when only it is declared.
    fn overloaded_table_name(&self, reached: &Type, member: &str) -> String {
        let mutable = operator_declarations::mutable_accessor_name(member);
        let declared =
            |name: &str| !matches!(self.find_extension(reached, name), ExtensionLookup::None);
        if !declared(member) && (member == "get" || member == "next") && declared(&mutable) {
            mutable
        } else {
            member.to_string()
        }
    }

    /// One of the extensions `member` of `reached`, for an error that names the extension
    /// whichever it is.
    pub(super) fn any_overload(&self, reached: &Type, member: &str) -> Option<Extension> {
        let key = (ReceiverKey::of(reached), member.to_string());
        self.extension_layers(&key)
            .into_iter()
            .find_map(|(_, extensions, _)| self.context_choice(extensions).first())
            .map(|(_, extension)| extension.clone())
    }

    /// Calls what the lookup `lookup` of the extension `call.member` on `reached` found, or
    /// reports why there is nothing to call.
    #[allow(clippy::too_many_arguments)]
    fn call_looked_up_extension(
        &mut self,
        call: MethodCall,
        lookup: ExtensionLookup,
        reached: Type,
        receiver: ExpressionId,
        receiver_ty: Type,
        is_place: bool,
        writable: bool,
        layers: &[Layer],
        through_nullable: bool,
        span: Span,
    ) -> ExpressionId {
        let MethodCall {
            callee,
            target,
            member,
            is_safe_nav,
            type_arguments,
            args,
            expected,
        } = call;
        match lookup {
            ExtensionLookup::Overloaded => self.give_up_call(receiver, args, span),
            ExtensionLookup::Ambiguous(modules) => {
                let call = self.give_up_call(receiver, args, span);
                self.errors.push(TypeError::AmbiguousImport {
                    name: format!("{}.{}", reached, member),
                    modules,
                    span: callee.span,
                });
                call
            }
            ExtensionLookup::MissingContext(needed) => {
                let call = self.give_up_call(receiver, args, span);
                let found = self.describe_context();
                self.errors.push(TypeError::MissingContext {
                    function: member.to_string(),
                    needed,
                    found,
                    span: callee.span,
                });
                call
            }
            ExtensionLookup::Found { .. } if through_nullable && !is_safe_nav => {
                // Before rejecting a non-null member/extension on a nullable receiver without
                // `?.`, try `/prism/core/pair::to` (`a to b` on `T?`) and
                // `/prism/core/preconditions::use` (`r.use { ... }` on `Closeable?`), which
                // accept nullable receivers directly (D16 of `kotlin-collections`, D7 of
                // `exceptions-surface`).
                if args.len() == 1
                    && ((member == "to" && type_arguments.is_empty()) || member == "use")
                {
                    if let Some(id) = self.call_as_function(
                        member,
                        callee,
                        target,
                        receiver,
                        is_place,
                        type_arguments,
                        args,
                        expected,
                        span,
                    ) {
                        return id;
                    }
                }
                // The safe call first, then why no test narrowed the receiver (D12 of
                // `smart-casts`).
                let narrowing = self.unnarrowed_help(receiver);
                let call = self.give_up_call(receiver, args, span);
                self.errors.push(TypeError::UnknownField {
                    target_type: receiver_ty.clone(),
                    field_name: member.to_string(),
                    span: callee.span,
                    help: Some(format!(
                        "'{}' may be null: call the extension with a safe call, '{}?.{}()'; {}",
                        target, target, member, narrowing
                    )),
                    import_suggestions: Vec::new(),
                });
                call
            }
            ExtensionLookup::Found { extension, own } => self.call_found_extension(
                MethodCall {
                    callee,
                    target,
                    member,
                    is_safe_nav,
                    type_arguments,
                    args,
                    expected,
                },
                FoundExtension {
                    extension,
                    own,
                    reached,
                    receiver,
                    receiver_ty,
                    is_place,
                    writable,
                    layers,
                    through_nullable,
                },
                span,
            ),
            // 5. Nothing matched.
            ExtensionLookup::None if member == "clone" => {
                self.infer_clone_call(receiver, is_safe_nav, args, span)
            }
            ExtensionLookup::None => {
                // `a to b` / `a.to(b)` and `r.use { ... }` call `/prism/core/pair::to` and
                // `/prism/core/preconditions::use` only after fields, members, receiver values,
                // and extensions have all been checked (D16 of `kotlin-collections`, D7 of
                // `exceptions-surface`).
                if !is_safe_nav
                    && args.len() == 1
                    && ((member == "to" && type_arguments.is_empty()) || member == "use")
                {
                    if let Some(id) = self.call_as_function(
                        member,
                        callee,
                        target,
                        receiver,
                        is_place,
                        type_arguments,
                        args,
                        expected,
                        span,
                    ) {
                        return id;
                    }
                }
                let errors_before = self.errors.len();
                let (member_node, _) =
                    self.build_member_access(receiver, member, is_safe_nav, callee.span);
                if self.errors.len() > errors_before {
                    let narrowed = self.narrowed_member_help(receiver, member, true);
                    let read_only = self.read_only_collection_help(&reached, member);
                    if let Some(TypeError::UnknownField {
                        help: help @ None, ..
                    }) = self.errors.last_mut()
                    {
                        *help = super::numbers::narrowing_conversion_help(target, &reached, member)
                            .or(narrowed)
                            .or(read_only)
                            .or_else(|| {
                                Some(format!(
                                    "no field or extension function '{}' is declared on '{}' in this file or exported by its imports",
                                    member,
                                    peel_indirection(&reached)
                                ))
                            });
                    }
                }
                let member_ty = self.ty(member_node);
                self.call_with_type(
                    callee,
                    Some(member_node),
                    member_ty,
                    false,
                    type_arguments,
                    args,
                    expected,
                    span,
                    None,
                )
            }
        }
    }

    /// The file's own extension `extension`, kept under `name` for `reached`, once its type
    /// is inferred if it comes from its body (D5 of `typechecker-soundness`): the extension
    /// declared where `extension` is, which tells the overloads of a name apart (D15 of
    /// `overloads`).
    pub(super) fn inferred_own_extension(
        &mut self,
        extension: Box<Extension>,
        reached: &Type,
        name: &str,
        span: Span,
    ) -> Box<Extension> {
        if self.inference.is_empty() {
            return extension;
        }
        let table = (ReceiverKey::of(reached), name.to_string());
        let key = InferenceKey::Extension {
            receiver: table.0.clone(),
            name: name.to_string(),
            context: extension.context.clone(),
            at: extension.symbol.span.start,
        };
        self.ensure_key_inferred(&key, span);
        // Inference may have refined the return type.
        self.own_extensions
            .get(&table)
            .and_then(|all| {
                all.of_context(&extension.context)
                    .iter()
                    .find(|(_, declared)| declared.symbol.span == extension.symbol.span)
            })
            .map(|(_, declared)| Box::new(declared.clone()))
            .unwrap_or(extension)
    }

    /// Calls the extension `found` found for the method call `call` on its receiver: refines an
    /// own extension's inferred type, checks visibility and the receiver's type, passes the
    /// receiver by its mode and checks the arguments (`call_extension`), inside the `?.` chain
    /// of a safe call.
    pub(super) fn call_found_extension(
        &mut self,
        call: MethodCall,
        found: FoundExtension,
        span: Span,
    ) -> ExpressionId {
        let MethodCall {
            callee,
            target,
            member,
            is_safe_nav,
            type_arguments,
            args,
            expected,
        } = call;
        let FoundExtension {
            extension,
            own,
            reached,
            receiver,
            receiver_ty,
            is_place,
            writable,
            layers,
            through_nullable,
        } = found;
        // A member function of a class (D9 and D14 of `classes`): one of this file whose
        // result is left to its body is inferred first; one of another file must write it.
        let extension = match &reached {
            Type::Class { id, .. } | Type::Interface { id, .. }
                if self.class_member(id, member).is_some() =>
            {
                let id = id.clone();
                // Private to `this` by name: every overload of a private name that breaks
                // variance is (D8 of `generic-classes`).
                self.check_private_to_this(&id, &format!("{}()", member), receiver, callee.span);
                // The member function the call chose, among the overloads of its name.
                let chosen = self
                    .member_function_like(&id, member, &extension)
                    .map(|function| (function.span, function.written));
                if self.classes.get(&id).is_some_and(|info| info.own) {
                    let key = InferenceKey::Extension {
                        receiver: ReceiverKey::Nominal(id.clone()),
                        name: member.to_string(),
                        context: None,
                        at: match chosen {
                            Some((span, _)) => span.start,
                            None => self
                                .class_function(&id, member)
                                .map_or(0, |function| function.span.start),
                        },
                    };
                    self.ensure_key_inferred(&key, callee.span);
                    let refined = match chosen {
                        Some(_) => self
                            .member_function_like(&id, member, &extension)
                            .map(|function| function.extension.clone()),
                        // An extension, or a member another type declares: the one chosen.
                        None => None,
                    };
                    match refined {
                        Some(refined) => Box::new(refined),
                        None => extension,
                    }
                } else if match chosen {
                    Some((_, written)) => !written,
                    None => false,
                } {
                    self.report_unwritten_member(&id, member, callee.span);
                    return self.give_up_call(receiver, args, span);
                } else {
                    extension
                }
            }
            _ => extension,
        };
        let extension = if own {
            let name = extension.table_name(member);
            self.inferred_own_extension(extension, &reached, &name, callee.span)
        } else {
            extension
        };
        if !self.check_visibility(&extension.symbol, callee.span) {
            return self.give_up_call(receiver, args, span);
        }
        // The receiver must match the declared one, at the layer whose type constructor
        // has the extension (D10 of `generics`).
        if !self.receiver_matches(&extension, &reached) {
            let call = self.give_up_call(receiver, args, span);
            self.errors.push(TypeError::UnknownField {
                target_type: reached.clone(),
                field_name: member.to_string(),
                span: callee.span,
                help: Some(format!(
                    "the extension '{}' is declared on '{}', not on '{}'",
                    member, extension.receiver, reached
                )),
                import_suggestions: Vec::new(),
            });
            return call;
        }
        let receiver_site = ReceiverSite {
            expr: target,
            ty: &receiver_ty,
            is_place,
            writable,
            layers,
            through_nullable,
        };
        let reported = self.errors.len();
        let adjustment = self.pass_receiver(
            &receiver_site,
            extension.mode,
            extension.builtin.is_some(),
            member,
        );
        if self.errors.len() > reported {
            self.explain_accessor_write(receiver);
        }
        let (joined, mut receiver_argument) =
            self.apply_receiver_adjustment(receiver, adjustment, &reached);
        // A safe call (`?.`) opens the nullable chain here before calling an extension found
        // on a supertype or `Comparable<T>`: upcast or box the unwrapped receiver to `reached`
        // inside the chain so `null` skips boxing and non-null matches the extension's ABI.
        if through_nullable {
            let arg_ty = self.ty(receiver_argument);
            if arg_ty != reached && arg_ty.is_assignable_in(&reached, &self.types) {
                receiver_argument = self.coerce_to(receiver_argument, &reached);
            }
        }
        let call = MethodCall {
            callee,
            target,
            member,
            is_safe_nav,
            type_arguments,
            args,
            expected,
        };
        if !through_nullable {
            return self.call_extension(call, &extension, &reached, receiver_argument, span);
        }
        // A safe call evaluates its arguments inside the chain (D7 of `typed-tree`), where
        // every receiver of the chain is known not to be `null`: they are checked under those
        // facts, observed before they run (D2 and D8 of `smart-casts`).
        let receivers = self.chain_receivers(joined, receiver_argument);
        let (call, _) = self.in_operand(&receivers, |c| {
            c.call_extension(call, &extension, &reached, receiver_argument, span)
        });
        let chain = self.close_chain(joined, call, SafeNavigationOrigin::Written, span);
        self.builder.flow.set_chain(chain, receivers);
        chain
    }

    /// Gives up on a call whose callee cannot be resolved: its arguments are still checked, and
    /// the call is an error node keeping the receiver and them.
    pub(super) fn give_up_call(
        &mut self,
        receiver: ExpressionId,
        args: &[CallArg],
        span: Span,
    ) -> ExpressionId {
        let mut children = vec![receiver];
        for arg in args {
            children.push(self.abandoned_argument(&arg.value));
        }
        self.error_node(children, span)
    }

    // Also ownership: the layers looked through to the receiver's type.
    /// The local or parameter `name` that a method call `value.name(...)` on a value of type
    /// `receiver_ty` calls (D5 of `receiver-lambdas`): the innermost binding of `name`, when it
    /// has a function type with a receiver whose type is `receiver_ty` behind its `&`, `&mut`
    /// and `Heap<T>` layers. An intrinsic member found on the way wins over it.
    fn receiver_value(&self, name: &str, receiver_ty: &Type) -> Option<ReceiverValue> {
        if !self.env.resolves_to_local(name) {
            return None;
        }
        let SymbolKind::Variable { ty, .. } = &self.env.lookup(name)?.kind else {
            return None;
        };
        let Type::Fn {
            receiver: true,
            params,
            ..
        } = peel_indirection(ty)
        else {
            return None;
        };
        let Some(Type::Reference { mutable, inner }) = params.first() else {
            return None;
        };
        let mut layers = Vec::new();
        let mut reached = receiver_ty.clone();
        loop {
            if self.member(&reached, name).is_some_and(|m| !m.property) {
                return None;
            }
            if reached.is_assignable_in(inner, &self.types)
                && inner.is_assignable_in(&reached, &self.types)
            {
                return Some(ReceiverValue {
                    mutable: *mutable,
                    layers,
                    reached,
                });
            }
            match reached {
                Type::Reference { mutable, inner } => {
                    layers.push(Layer::Reference { mutable });
                    reached = *inner;
                }
                Type::Heap(inner) => {
                    layers.push(Layer::Heap);
                    reached = *inner;
                }
                Type::Rc(inner) => {
                    layers.push(Layer::Rc);
                    reached = *inner;
                }
                _ => return None,
            }
        }
    }

    // Also ownership: the receiver is borrowed as the function type's receiver mode says.
    /// The receiver argument of a call of a function value with a receiver: `receiver`, the
    /// node of `site`, borrowed as a `fun` or `mut fun` extension's receiver is, through its
    /// layers (`references`, "Receivers of Function Values Are Borrowed Like Extension
    /// Receivers"), reporting a mutable receiver that is no mutable place (`E4003`).
    fn pass_value_receiver(
        &mut self,
        site: &ReceiverSite,
        receiver: ExpressionId,
        value: &ReceiverValue,
        name: &str,
    ) -> ExpressionId {
        let mode = if value.mutable {
            ReceiverMode::Mutable
        } else {
            ReceiverMode::Shared
        };
        self.pass_receiver(site, mode, false, name);
        let place = self.deref_until(receiver, &value.reached);
        self.borrow(value.mutable, BorrowOrigin::Receiver, place)
    }

    // Also compose: the composable context of the call (`E4008`).
    /// The call of the function value `callee_node` (written `callee`), of a type with a
    /// receiver, with `receiver_argument` as its receiver and `args` as its other arguments
    /// (D9 of `receiver-lambdas`): a call of the value whose first argument is the receiver.
    /// The composable context is checked unless the caller did (`check_compose`).
    #[allow(clippy::too_many_arguments)]
    fn call_receiver_value(
        &mut self,
        callee: &Expr,
        callee_node: ExpressionId,
        receiver_argument: ExpressionId,
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
        check_compose: bool,
        span: Span,
    ) -> ExpressionId {
        let callee_node = self.peel_indirection_nodes(callee_node);
        let Type::Fn {
            is_compose,
            params,
            ret,
            ..
        } = self.ty(callee_node)
        else {
            return self.error_node(vec![callee_node, receiver_argument], span);
        };
        if check_compose && is_compose && !self.is_in_compose() {
            self.report_compose_context(callee.to_string(), span);
        }
        self.reject_type_arguments(&format!("'{}'", callee), type_arguments);
        match self.check_call_arguments(&params[1..], &[], &[], None, args, span) {
            Err(CheckedArguments(children)) => {
                let mut all = vec![callee_node, receiver_argument];
                all.extend(children);
                self.error_node(all, span)
            }
            Ok(NormalizedArguments {
                arguments,
                evaluation_order,
            }) => {
                // The receiver is the first argument, evaluated first.
                let mut all_arguments = vec![Argument::Written(receiver_argument)];
                all_arguments.extend(arguments);
                let mut order = vec![0];
                order.extend(evaluation_order.iter().map(|index| index + 1));
                let parameters = parameter_list(&[], &params);
                self.build_call(
                    callee_node,
                    all_arguments,
                    parameters,
                    Vec::new(),
                    order,
                    is_compose,
                    *ret,
                    span,
                )
            }
        }
    }

    // Also ownership: `this` is reborrowed as the receiver.
    /// A call `f(a)` of the function value `callee_node`, of a type with a receiver, written
    /// without its receiver (D5 of `receiver-lambdas`): the innermost `this`, when its type is
    /// the receiver's, is passed as a reborrow; otherwise the call is `E4004`, saying how to
    /// pass one.
    pub(super) fn call_receiver_value_with_this(
        &mut self,
        callee: &Expr,
        callee_node: ExpressionId,
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
        span: Span,
    ) -> ExpressionId {
        let receiver_parameter = match peel_indirection(&self.ty(callee_node)) {
            Type::Fn { params, .. } => params.first().cloned(),
            _ => None,
        };
        let Some(Type::Reference {
            mutable,
            inner: receiver_ty,
        }) = receiver_parameter
        else {
            return self.error_node(vec![callee_node], span);
        };
        let this_type = match self.env.lookup(THIS).map(|sym| &sym.kind) {
            Some(SymbolKind::Variable { ty, .. }) => Some(ty.clone()),
            _ => None,
        };
        let reached = this_type.as_ref().map(|ty| peel_references(ty).clone());
        let matches = reached.as_ref().is_some_and(|reached| {
            reached.is_assignable_in(&receiver_ty, &self.types)
                && receiver_ty.is_assignable_in(reached, &self.types)
        });
        if !matches {
            self.errors.push(TypeError::MissingFunctionValueReceiver {
                callee: callee.to_string(),
                receiver: (*receiver_ty).clone(),
                mutable,
                innermost: reached.clone(),
                span,
            });
            let mut children = vec![callee_node];
            for arg in args {
                children.push(self.infer_expr(&arg.value));
            }
            return self.error_node(children, span);
        }
        let this_expr = Expr::new(ExprKind::This, callee.span);
        let (this_node, writable) = self.with_origin(Origin::Value, |c| c.infer_place(&this_expr));
        let this_ty = self.ty(this_node);
        let mut layers = Vec::new();
        let mut layer = &this_ty;
        while let Type::Reference { mutable, inner } = layer {
            layers.push(Layer::Reference { mutable: *mutable });
            layer = inner;
        }
        let value = ReceiverValue {
            mutable,
            layers,
            reached: reached.expect("matched above"),
        };
        let site = ReceiverSite {
            expr: &this_expr,
            ty: &this_ty,
            is_place: true,
            writable,
            layers: &value.layers,
            through_nullable: false,
        };
        let mode = if mutable {
            ReceiverMode::Mutable
        } else {
            ReceiverMode::Shared
        };
        self.pass_receiver(&site, mode, false, &callee.to_string());
        let place = self.deref_until(this_node, &value.reached);
        let argument = self.borrow(mutable, BorrowOrigin::Argument, place);
        // The composable context was checked with the callee.
        self.call_receiver_value(
            callee,
            callee_node,
            argument,
            type_arguments,
            args,
            false,
            span,
        )
    }

    /// Whether `reached`, the type an extension call reaches, matches the extension's declared
    /// receiver: equals it, for a concrete receiver, or instantiates it, for a generic one.
    pub(super) fn receiver_matches(&self, extension: &Extension, reached: &Type) -> bool {
        let type_parameters = extension.symbol.type_parameters();
        // A member of a generic class or interface is called on a value of the class with any
        // arguments, which the call substitutes (D3 of `generic-classes`).
        if type_parameters.is_empty() {
            if let (
                Type::Class {
                    id: declared,
                    arguments,
                }
                | Type::Interface {
                    id: declared,
                    arguments,
                },
                Type::Class { id, .. } | Type::Interface { id, .. },
            ) = (&extension.receiver, reached)
            {
                if !arguments.is_empty() && declared == id {
                    return true;
                }
            }
        }
        let declared = if type_parameters.is_empty() {
            extension.receiver.clone()
        } else {
            let mut unknowns = Unknowns::new(type_parameters.len());
            unknowns.match_exact(&extension.receiver, reached);
            extension.receiver.substitute(&unknowns.partial())
        };
        reached.is_assignable_in(&declared, &self.types)
            && declared.is_assignable_in(reached, &self.types)
    }

    // Also ownership (the type of `this` by receiver mode) and compose (`E4008`).
    /// Checks the arguments of a call of `extension` against its parameters, and its compose
    /// context (`E4008`), building the call with `receiver_argument` as its first argument. A
    /// generic extension's type arguments are inferred from the receiver first (D8 of
    /// `generics`).
    pub(super) fn call_extension(
        &mut self,
        call: MethodCall,
        extension: &Extension,
        reached: &Type,
        receiver_argument: ExpressionId,
        span: Span,
    ) -> ExpressionId {
        let MethodCall {
            callee,
            member,
            type_arguments,
            args,
            expected,
            ..
        } = call;
        let SymbolKind::Function {
            fn_type:
                Type::Fn {
                    is_compose,
                    params,
                    ret,
                    ..
                },
            param_names,
            defaults,
            type_parameters,
            vararg,
            inline_parameters,
            ..
        } = &extension.symbol.kind
        else {
            return self.error_node(vec![receiver_argument], span);
        };
        if *is_compose && !self.is_in_compose() {
            self.report_compose_context(callee.to_string(), span);
        }
        // An extension with a context parameter takes its context argument first (D7 of
        // `receiver-lambdas`).
        let context = match &extension.context {
            Some(context_ty) => match self.context_argument(member, context_ty, callee.span) {
                Some(argument) => Some((argument, context_ty.clone())),
                None => {
                    let mut children = vec![receiver_argument];
                    for arg in args {
                        children.push(self.abandoned_argument(&arg.value));
                    }
                    return self.error_node(children, span);
                }
            },
            None => None,
        };
        let (is_compose, params, param_names, defaults, ret, vararg, inline_parameters) = (
            *is_compose,
            params.clone(),
            param_names.clone(),
            defaults.clone(),
            (**ret).clone(),
            *vararg,
            inline_parameters.clone(),
        );
        // A member of a generic class or interface: the arguments are checked against its
        // declared types with the receiver's arguments substituted, and the call records the
        // declared form, a word at each word position (D3 of `generic-classes`).
        let class_arguments = match &extension.receiver {
            Type::Class { id, .. } | Type::Interface { id, .. } if type_parameters.is_empty() => {
                self.member_arguments(reached, id)
            }
            _ => None,
        };
        // An override in the form of the member it overrides is checked against its written
        // signature, and passes words where its function takes them (D9 of `generic-classes`).
        let written_view = if type_parameters.is_empty() {
            match self.written_views.get(&extension.path(member)) {
                Some(Type::Fn {
                    params: written_params,
                    ret: written_ret,
                    ..
                }) => Some((written_params.clone(), (**written_ret).clone())),
                _ => None,
            }
        } else {
            None
        };
        let declared_signature = (class_arguments.is_some() || written_view.is_some())
            .then(|| (params.clone(), ret.clone()));
        let (params, ret) = match written_view {
            Some(view) => view,
            None => (params, ret),
        };
        let (params, ret) = match &class_arguments {
            Some(arguments) => (
                params
                    .iter()
                    .map(|param| param.substitute_projected(arguments, false))
                    .collect::<Vec<_>>(),
                ret.substitute_projected(arguments, true),
            ),
            None => (params, ret),
        };
        // The declared type of `this`, which the call records like every declared parameter type.
        let declared_receiver = match &class_arguments {
            Some(arguments) => extension.receiver.substitute(arguments),
            None => extension.receiver.clone(),
        };
        let this_ty = match extension.mode {
            ReceiverMode::Shared => Type::Reference {
                mutable: false,
                inner: Box::new(declared_receiver),
            },
            ReceiverMode::Mutable => Type::Reference {
                mutable: true,
                inner: Box::new(declared_receiver),
            },
            ReceiverMode::Consuming => declared_receiver,
        };
        let checked = if type_parameters.is_empty() {
            self.reject_type_arguments(&format!("extension '{}'", member), type_arguments);
            let erased_params: Option<Vec<Type>> =
                declared_signature.as_ref().map(|(declared, _)| {
                    let class_args = class_arguments.as_deref().unwrap_or(&[]);
                    declared
                        .iter()
                        .zip(&params)
                        .map(|(declared, checked)| {
                            if super::generic_members::has_erased_position(declared)
                                || super::generic_members::crosses_form(declared, checked)
                            {
                                super::generic_members::erased_member_type(declared, class_args)
                            } else {
                                checked.clone()
                            }
                        })
                        .collect()
                });
            self.check_call_arguments_in_form(
                &params,
                erased_params.as_deref(),
                &param_names,
                &defaults,
                vararg,
                args,
                span,
            )
            .map(|normalized| (normalized, params, ret, Vec::new()))
        } else {
            let signature = GenericSignature {
                owner: format!("extension '{}.{}'", extension.receiver, member),
                type_parameters: type_parameters.clone(),
                params,
                ret,
                receiver: Some((extension.receiver.clone(), reached.clone())),
            };
            self.check_generic_call_arguments(
                &signature,
                type_arguments,
                expected,
                &param_names,
                &defaults,
                vararg,
                args,
                span,
            )
            .map(|(normalized, solution)| {
                let ret = signature.ret.substitute(&solution);
                (normalized, signature.params, ret, solution)
            })
        };
        match checked {
            Err(CheckedArguments(children)) => {
                let mut all = vec![receiver_argument];
                all.extend(children);
                self.error_node(all, span)
            }
            Ok((
                NormalizedArguments {
                    arguments,
                    evaluation_order,
                },
                params,
                ret,
                type_arguments,
            )) => {
                // Values given for word or erased function positions take their ABI form (D3 of
                // `generic-classes`, D13 of `shared-function-values`).
                let mut arguments = arguments;
                let recorded_params = match &declared_signature {
                    Some((declared, _)) => {
                        let class_arguments = class_arguments.clone().unwrap_or_default();
                        let mut recorded = Vec::with_capacity(declared.len());
                        for ((argument, declared), checked) in
                            arguments.iter_mut().zip(declared).zip(&params)
                        {
                            let erased = super::generic_members::erased_member_type(
                                declared,
                                &class_arguments,
                            );
                            let converts = super::generic_members::has_erased_position(declared)
                                || super::generic_members::crosses_form(declared, checked);
                            if let (Argument::Written(node), true) = (argument, converts) {
                                let node_span = self.builder.span_of(*node);
                                *node = self.convert_to_form(*node, &erased, node_span);
                            }
                            recorded.push(if converts {
                                erased
                            } else {
                                super::generic_members::recorded_type(declared, &class_arguments)
                            });
                        }
                        recorded
                    }
                    None => params.clone(),
                };
                // A data class's generated `copy` and `componentK` are what they compute, at
                // the call (`data-enum-sealed`).
                if extension.builtin.is_none() && context.is_none() {
                    let recorded = parameter_list(&param_names, &recorded_params);
                    let generated = super::generated_calls::GeneratedCall {
                        receiver: receiver_argument,
                        arguments: &arguments,
                        evaluation_order: &evaluation_order,
                        checked: &params,
                        recorded: &recorded,
                        result: &ret,
                    };
                    if let Some(expanded) =
                        self.expand_generated_call(extension, member, generated, span)
                    {
                        return expanded;
                    }
                }
                // The receiver is the first argument, evaluated first (D8 of `typed-tree`).
                let mut all_arguments = vec![Argument::Written(receiver_argument)];
                all_arguments.extend(arguments);
                let mut order = vec![0];
                order.extend(evaluation_order.iter().map(|index| index + 1));
                let mut parameters = vec![(Some(THIS.to_string()), this_ty)];
                parameters.extend(parameter_list(&param_names, &recorded_params));
                let mut fact_path = None;
                let callee = match extension.builtin {
                    Some(builtin) => Callee::Builtin(builtin),
                    None => {
                        let path = extension.path(member);
                        if self.drives_composition.contains(&path) {
                            self.reject_driving_call(&path, span);
                        }
                        if !self.fact_functions.is_empty() {
                            fact_path = Some(path.clone());
                        }
                        // A member that tracks its caller is passed the call's location
                        // (`state-objects` D10).
                        if let Some((id, key)) = Self::member_key(extension, member) {
                            if self.member_tracks_caller(&id, &key) {
                                self.track_caller.insert(path.clone());
                            }
                        }
                        // An open member dispatches (D9 of `interfaces-and-inheritance`).
                        self.member_callee(extension, member, path, receiver_argument)
                    }
                };
                let has_context = context.is_some();
                if let Some(context) = context {
                    Self::prepend_context(context, &mut all_arguments, &mut parameters, &mut order);
                }
                let call = Call {
                    callee,
                    arguments: all_arguments,
                    parameters,
                    inline_parameters: inline_parameters.shifted(1 + usize::from(has_context)),
                    type_arguments,
                    evaluation_order: order,
                    has_receiver: true,
                    has_context,
                    is_compose,
                    operator: None,
                    keeps: Vec::new(),
                };
                // A result read out of a word or erased function position is converted back to
                // the substituted written type (D3 of `generic-classes`, D13 of
                // `shared-function-values`).
                let erased_result = declared_signature.as_ref().and_then(|(_, declared)| {
                    if super::generic_members::has_erased_position(declared)
                        || super::generic_members::crosses_form(declared, &ret)
                    {
                        let class_args = class_arguments.as_deref().unwrap_or(&[]);
                        Some(super::generic_members::erased_member_type(
                            declared, class_args,
                        ))
                    } else {
                        None
                    }
                });
                let call_type = erased_result.clone().unwrap_or_else(|| ret.clone());
                let call = self.add(ExpressionKind::Call(call), call_type, span);
                // An annotated extension gives facts about its receiver (D11 of
                // `smart-casts`).
                if let Some(path) = fact_path {
                    self.learn_from_fact_call(&path, call);
                }
                if erased_result.is_some() {
                    return self.read_from_form(call, &ret, false, span);
                }
                call
            }
        }
    }

    /// Whether `expr` was checked as a read of an extension property, a call of its getter.
    pub(super) fn is_property_read(&self, expr: &Expr) -> bool {
        matches!(expr.kind, ExprKind::MemberAccess { .. })
            && self.builder.property_read_spans.contains(&expr.span)
    }

    // Also ownership: the receiver is read through its layers and borrowed.
    /// A read of the property `member` with a getter on `target` (D6 of
    /// `core-library-in-prism`): a member property of a built-in type that `/prism/core` writes
    /// in Prism, else an extension property of the file or of an import, on the type reached
    /// through every `&`, `&mut` and `Heap<T>` layer, and through a nullable with `?.`. The read
    /// is a call of the getter with a shared receiver borrow, whose type arguments the receiver
    /// solves, inside the chain of a `?.`. `None` when `member` names no such property: a field,
    /// a variant, a state's value, a built-in property or an unknown name, which
    /// [`Self::member_type`] types or reports.
    pub(super) fn extension_property_read(
        &mut self,
        target: ExpressionId,
        member: &str,
        is_safe_nav: bool,
        span: Span,
    ) -> Option<ExpressionId> {
        let target_ty = self.ty(target);
        let navigated = match peel_references(&target_ty) {
            nullable @ Type::Nullable(_) if is_safe_nav => nullable,
            _ => &target_ty,
        };
        let (base_ty, through_nullable) = match navigated {
            Type::Nullable(inner) => (inner.as_ref(), true),
            other => (other, false),
        };
        // Borrowed until a property is found, so a field read pays no clone.
        let reached = peel_indirection(base_ty).clone();
        if let Type::Class { id, .. } = &reached {
            let owner = self
                .inherited_owner(id, member)
                .unwrap_or_else(|| id.clone());
            self.ensure_property_inferred(&owner, member, span);
        }
        let is_delegated_property = matches!(
            &reached,
            Type::Class { id, .. }
                if self
                    .class_property(id, member)
                    .is_some_and(|property| property.is_delegated)
        );
        let is_weak_property = matches!(
            &reached,
            Type::Class { id, .. }
                if self
                    .class_property(id, member)
                    .is_some_and(|property| property.is_weak)
        );
        let field_or_variant = match &reached {
            // A hidden field leaves the name to properties (D5 of `field-visibility`).
            Type::Struct { id, .. } => self.visible_field_index(id, member).is_some(),
            Type::Enum { id, .. } => self.variant_index(id, member).is_some(),
            // A property of a class with the default getter is read as its backing field.
            Type::Class { id, .. } | Type::Interface { id, .. } => self
                .class_property(id, member)
                .is_some_and(|property| property.default_getter),
            Type::Error | Type::Nullable(_) => true,
            _ => false,
        };
        if field_or_variant {
            return None;
        }
        // A property the struct lacks is read on its embedded field (D7 of `library-state`),
        // or on a supertype / `Comparable<T>` for a built-in scalar or string.
        let mut reached = reached;
        let mut through_embedded = false;
        let mut through_ancestor = false;
        let extension = match self.member(&reached, member) {
            Some(found) if found.property && found.builtin.is_none() => found.clone(),
            Some(_) => return None,
            None if self.names_extension_property(&reached, member) => {
                match self.find_extension(&reached, member) {
                    ExtensionLookup::Found { extension, .. } if extension.property => *extension,
                    ExtensionLookup::Ambiguous(modules) => {
                        self.errors.push(TypeError::AmbiguousImport {
                            name: format!("{}.{}", reached, member),
                            modules,
                            span,
                        });
                        return Some(self.error_node(vec![target], span));
                    }
                    _ => return None,
                }
            }
            None => match self.embedded_field(&reached) {
                Some((_, _, field_ty)) if self.names_extension_property(&field_ty, member) => {
                    reached = field_ty;
                    through_embedded = true;
                    match self.find_extension(&reached, member) {
                        ExtensionLookup::Found { extension, .. } if extension.property => {
                            *extension
                        }
                        ExtensionLookup::Ambiguous(modules) => {
                            self.errors.push(TypeError::AmbiguousImport {
                                name: format!("{}.{}", reached, member),
                                modules,
                                span,
                            });
                            return Some(self.error_node(vec![target], span));
                        }
                        _ => return None,
                    }
                }
                _ => match self.ancestor_extension(&reached, member) {
                    Some((ExtensionLookup::Found { extension, .. }, ancestor))
                        if extension.property =>
                    {
                        reached = ancestor;
                        through_ancestor = true;
                        *extension
                    }
                    Some((ExtensionLookup::Ambiguous(modules), ancestor)) => {
                        self.errors.push(TypeError::AmbiguousImport {
                            name: format!("{}.{}", ancestor, member),
                            modules,
                            span,
                        });
                        return Some(self.error_node(vec![target], span));
                    }
                    _ => return None,
                },
            },
        };
        if through_nullable && !is_safe_nav && through_ancestor {
            return None;
        }
        if (!through_ancestor
            && !self.inherited_receivers.contains(&target)
            && self.reject_unimported_members(&reached, span))
            || !self.check_visibility(&extension.symbol, span)
        {
            return Some(self.error_node(vec![target], span));
        }
        if !self.receiver_matches(&extension, &reached) {
            self.errors.push(TypeError::UnknownField {
                target_type: reached.clone(),
                field_name: member.to_string(),
                span,
                help: Some(format!(
                    "the extension property '{}' is declared on '{}', not on '{}'",
                    member, extension.receiver, reached
                )),
                import_suggestions: Vec::new(),
            });
            return Some(self.error_node(vec![target], span));
        }
        let (joined, base) = if through_nullable {
            self.open_chain(target)
        } else {
            (None, target)
        };
        let base = self.peel_indirection_nodes(base);
        let base = if through_embedded {
            self.embedded_place(base)
        } else {
            base
        };
        let base = {
            let base_ty = self.ty(base);
            if base_ty != reached && base_ty.is_assignable_in(&reached, &self.types) {
                let consumed = self.consume(base);
                self.coerce_to(consumed, &reached)
            } else {
                base
            }
        };
        let weak_base_text = is_weak_property.then(|| self.place_text(base)).flatten();
        let receiver = self.accessor_receiver(&extension, base);
        // The getter takes no argument, no type argument and no context, so the call's
        // written parts are empty.
        let name = Expr::new(ExprKind::Ident(member.to_string()), span);
        let call = MethodCall {
            callee: &name,
            target: &name,
            member,
            is_safe_nav,
            type_arguments: &[],
            args: &[],
            expected: None,
        };
        let read = self.call_extension(call, &extension, &reached, receiver, span);
        self.builder.property_read_spans.insert(span);
        if is_weak_property {
            let shown = member.strip_suffix("@capture").unwrap_or(member);
            let display = match weak_base_text {
                Some(base) if base != super::THIS => format!("{}.{}", base, shown),
                _ => shown.to_string(),
            };
            self.builder.weak_read_spans.insert(span, display);
        }
        if is_delegated_property {
            let shown = member.strip_suffix("@capture").unwrap_or(member);
            self.builder
                .delegated_read_spans
                .insert(span, shown.to_string());
        }
        Some(if through_nullable {
            self.close_chain(joined, read, SafeNavigationOrigin::Written, span)
        } else {
            read
        })
    }
}

impl TypeChecker {
    /// Returns the bundled library function symbol eligible for method-syntax dispatch
    /// (`/prism/core/pair::to` for `a to b` / `a.to(b)` and `/prism/core/preconditions::use` for
    /// `r.use { ... }`), or `None` when that library module is not imported or `name` is another
    /// identifier. Never matches user-declared top-level functions.
    fn library_call_as_function(&self, name: &str) -> Option<Symbol> {
        let expected_module = match name {
            "to" => "prism/core/pair",
            "use" => "prism/core/preconditions",
            _ => return None,
        };
        self.env
            .lookup_library_function(&self.module_path, expected_module, name)
            .cloned()
    }

    /// Types `target.name(arg)` as `name(target, arg)` for `/prism/core/pair::to` (D16 of
    /// `kotlin-collections`) and `/prism/core/preconditions::use` (D7 of `exceptions-surface`)
    /// after fields, members, receiver values, and extensions have been ruled out. Resolves the
    /// library symbol directly without shadowing locals named `to` or `use`, and forwards
    /// `expected` into generic type-argument inference.
    #[allow(clippy::too_many_arguments)]
    fn call_as_function(
        &mut self,
        name: &str,
        callee: &Expr,
        target: &Expr,
        receiver: ExpressionId,
        is_place: bool,
        type_arguments: &[prism_ast::Type],
        args: &[CallArg],
        expected: Option<&Type>,
        span: Span,
    ) -> Option<ExpressionId> {
        let function = self.library_call_as_function(name)?;
        if !self.check_visibility(&function, callee.span) {
            return Some(self.give_up_call(receiver, args, span));
        }
        let first = CallArg {
            name: None,
            value: target.clone(),
            span: target.span,
            is_trailing_lambda: false,
            is_spread: false,
        };
        let all_args = [first, args[0].clone()];
        let key = &all_args[0].value as *const Expr as usize;
        self.preinferred_arguments.insert(key, (receiver, is_place));
        let ident_callee = Expr::new(ExprKind::Ident(name.to_string()), callee.span);
        self.generic_callee = true;
        let declared = function.name.clone();
        let callee_node = self.symbol_node(&function, &declared, callee.span);
        self.generic_callee = false;
        let callee_ty = self.ty(callee_node);
        let id = self.call_with_type(
            &ident_callee,
            Some(callee_node),
            callee_ty,
            false,
            type_arguments,
            &all_args,
            expected,
            span,
            Some(&function),
        );
        self.preinferred_arguments.remove(&key);
        Some(id)
    }
}

impl TypeChecker {
    /// Whether `ty` is a collection: a class or interface that is or implements Kotlin's
    /// `Collection` or `Map` (D11 of `kotlin-collections`).
    pub(super) fn is_collection(&self, ty: &Type) -> bool {
        let (Type::Class { id, .. } | Type::Interface { id, .. }) = ty else {
            return false;
        };
        let collection = |id: &prism_typed_tree::NominalId| {
            (id.module == "prism/collections/collection" && id.name == "Collection")
                || (id.module == "prism/collections/maps" && id.name == "Map")
        };
        collection(id) || self.types.ancestors(id).iter().any(collection)
    }

    /// The help of `E4006` for a member that changes a collection, called on a read-only one
    /// (`listOf(1).add(2)`): build a mutable one (D11 of `kotlin-collections`).
    fn read_only_collection_help(&self, reached: &Type, member: &str) -> Option<String> {
        let reached = peel_indirection(reached);
        if !self.is_collection(reached) {
            return None;
        }
        let (Type::Class { id, .. } | Type::Interface { id, .. }) = reached else {
            return None;
        };
        let changes = matches!(
            member,
            "add" | "addAll" | "remove" | "removeAt" | "set" | "clear" | "put" | "putAll"
        );
        let removed = matches!(member, "insert" | "removeLast" | "reverse");
        match (id.name.as_str(), changes, removed) {
            ("List", true, _) => Some(
                "a 'List' is read-only: build a 'MutableList' with 'mutableListOf()' ('import /prism/collections/mutable_list_of') to change it".to_string(),
            ),
            ("Set", true, _) => Some(
                "a 'Set' is read-only: build a 'MutableSet' with 'mutableSetOf()' ('import /prism/collections/set_of') to change it".to_string(),
            ),
            ("Map", true, _) => Some(
                "a 'Map' is read-only: build a 'MutableMap' with 'mutableMapOf()' ('import /prism/collections/map_of') to change it".to_string(),
            ),
            (_, _, true) => Some(format!(
                "Kotlin's lists have no '{}': write 'add(index, element)', 'removeAt(lastIndex)' or 'reversed()' instead",
                member
            )),
            _ => None,
        }
    }
}
