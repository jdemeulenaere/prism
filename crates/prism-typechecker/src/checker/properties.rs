//! Writable extension properties (`writable-extension-properties`).
//!
//! A `var` extension property has a setter, checked and compiled as the extension function
//! `name#set` with a shared receiver and one parameter (D3 and D8). An assignment of the
//! property calls the setter (D4); a compound assignment binds a shared borrow of its receiver
//! to a local, reads through the getter on it, and calls the setter with the result (D7). Both
//! cost one lookup of the setter's name per assignment target that is not a field, and nothing
//! else per use.

use super::extensions::ExtensionLookup;
use super::method_calls::MethodCall;
use super::ownership::peel_indirection;
use super::TypeChecker;
use crate::error::TypeError;
use crate::scope::Mutability;
use crate::types::Type;
use prism_ast::decl::{ExtensionPropertyDecl, SETTER_SUFFIX};
use prism_ast::expr::{BinaryOp, CallArg, Expr, ExprKind, Literal};
use prism_ast::Span;
use prism_typed_tree::{
    BorrowOrigin, ExpressionId, ExpressionKind, LocalKind, SpelledOperator, StatementId,
    StatementKind as TreeStatementKind,
};

/// The name of the setter of the property `name`, as the extension tables keep it.
pub(super) fn setter_name(name: &str) -> String {
    format!("{}{}", name, SETTER_SUFFIX)
}

impl TypeChecker {
    /// `base.member = value`, or `base.member op= value` with `compound`, when `member` is a
    /// writable extension property of the type `base` reaches: a call of its setter, or for a
    /// compound assignment a block binding a borrow of the receiver, then that call with the
    /// getter's read combined with the value. Returns `None`, leaving `base` inferred for the
    /// assignment's own checks, when `member` names no property with a setter.
    pub(super) fn check_property_write(
        &mut self,
        base: &Expr,
        member: &str,
        compound: Option<BinaryOp>,
        value: &Expr,
        span: Span,
    ) -> Option<StatementId> {
        // Most targets are fields: only a name some setter has is looked up further.
        if !self.setter_names.contains(member) || self.type_name_symbol(base).is_some() {
            return None;
        }
        if let ExprKind::Super { qualifier } = &base.kind {
            return self.check_super_property_write(
                base,
                qualifier.as_ref(),
                member,
                compound,
                value,
                span,
            );
        }
        let (base_id, writable) = self.infer_place(base);
        // A synthesized interface setter thunk forwarding to an inherited implementation writes
        // to the implementing supertype directly so supertype declaration order cannot cycle back
        // into the thunk's own interface table.
        if let Some((ref thunk_class, ref target_owner, ref target_name)) = self.thunk_target {
            if target_name == member
                && matches!(peel_indirection(&self.ty(base_id)), Type::Class { id, .. } if id == thunk_class)
            {
                let target_owner = target_owner.clone();
                let upcast = self.receiver_upcast_to(base_id, &target_owner);
                let reached = peel_indirection(&self.ty(upcast)).clone();
                let Some(setter) = self.property_setter(&reached, member, span) else {
                    self.preinferred_places
                        .insert(base as *const Expr as usize, (upcast, true, writable));
                    return None;
                };
                let setter_member = setter_name(member);
                let base_place = self.peel_indirection_nodes(upcast);
                let receiver = self.accessor_receiver(&setter, base_place);
                let call =
                    self.call_setter(&setter, &setter_member, &reached, receiver, value, span);
                let kind = TreeStatementKind::Expression { value: call };
                return Some(self.builder.add_statement(kind, span));
            }
        }
        // A member of a narrowed path or a bounded type parameter (D10 of
        // `class-constructors-and-overloads`, D6 of `generic-classes`).
        let narrowed = self.read_as_type_with_member(base_id, member);
        let lookup_ty = narrowed
            .as_ref()
            .map(|ty| peel_indirection(ty).clone())
            .unwrap_or_else(|| peel_indirection(&self.ty(base_id)).clone());
        let lookup_ty = match &lookup_ty {
            Type::Parameter(param) => param
                .upper_bound
                .as_deref()
                .filter(|b| matches!(b, Type::Class { .. } | Type::Interface { .. }))
                .cloned()
                .unwrap_or(lookup_ty),
            _ => lookup_ty,
        };
        let Some(setter) = self.property_setter(&lookup_ty, member, span) else {
            self.preinferred_places
                .insert(base as *const Expr as usize, (base_id, true, writable));
            return None;
        };
        let base_id = self.bound_receiver(base_id).unwrap_or(base_id);
        let (base_id, setter) = match self.receiver_through_imports(base_id, member, span) {
            Ok(Some(upcast)) => {
                let upcast_reached = peel_indirection(&self.ty(upcast)).clone();
                let Some(upcast_setter) = self.property_setter(&upcast_reached, member, span)
                else {
                    self.preinferred_places
                        .insert(base as *const Expr as usize, (upcast, true, writable));
                    return None;
                };
                (upcast, upcast_setter)
            }
            Ok(None) => (base_id, setter),
            Err(()) => {
                let error = self.error_node(vec![base_id], span);
                let kind = TreeStatementKind::Expression { value: error };
                return Some(self.builder.add_statement(kind, span));
            }
        };
        // Check setter visibility against the declaring owner (for an inherited class property,
        // `owner` is the superclass or interface declaring `member`, not the subtype).
        let (owner_ty, inherited_class_owner) = match peel_indirection(&self.ty(base_id)) {
            Type::Class { id, .. } | Type::Interface { id, .. } => {
                match self.inherited_owner(id, member) {
                    Some(owner) => {
                        let ty = match (
                            self.object_type(&owner),
                            self.arguments_toward(&self.ty(base_id), &owner),
                        ) {
                            (Type::Class { id, .. }, Some(arguments)) => {
                                Type::Class { id, arguments }
                            }
                            (Type::Interface { id, .. }, Some(arguments)) => {
                                Type::Interface { id, arguments }
                            }
                            (target, _) => target,
                        };
                        (ty, Some(owner))
                    }
                    None => (peel_indirection(&self.ty(base_id)).clone(), None),
                }
            }
            other => (other.clone(), None),
        };
        let base_reached = peel_indirection(&self.ty(base_id)).clone();
        // For an inherited class/interface property, `receiver_through_imports` already enforced
        // the import boundary on both the receiver and the declaring owner: if `base_reached` is
        // unimported but the declaring `owner` IS imported, the write is valid through `owner`.
        let owner_imported = inherited_class_owner
            .as_ref()
            .is_some_and(|owner| !self.is_unimported(owner));
        if (!owner_imported
            && !self.inherited_receivers.contains(&base_id)
            && self.reject_unimported_members(&base_reached, span))
            || !self.check_visibility(&setter.symbol, span)
            || !self.check_setter_visibility(&owner_ty, member, span)
        {
            let error = self.error_node(vec![base_id], span);
            let kind = TreeStatementKind::Expression { value: error };
            return Some(self.builder.add_statement(kind, span));
        }
        let setter_member = setter_name(member);
        let Some(operator) = compound else {
            let target_base = self
                .receiver_for_inherited(base_id, member)
                .unwrap_or(base_id);
            let reached = peel_indirection(&self.ty(target_base)).clone();
            let base_place = self.peel_indirection_nodes(target_base);
            let receiver = self.accessor_receiver(&setter, base_place);
            let call = self.call_setter(&setter, &setter_member, &reached, receiver, value, span);
            let kind = TreeStatementKind::Expression { value: call };
            return Some(self.builder.add_statement(kind, span));
        };
        // The receiver is evaluated once, into a local the getter and the setter both read
        // (D7). Keeping the local at the receiver's own type preserves import visibility when
        // reading an inherited member of an imported subtype whose supertype file is not imported.
        let base_place = self.peel_indirection_nodes(base_id);
        self.env.enter_scope();
        let borrow = self.borrow(false, BorrowOrigin::Written, base_place);
        self.synthesized_names += 1;
        let name = format!("receiver#{}", self.synthesized_names);
        let base_span = base.span;
        let symbol = self.bind_local(
            &name,
            self.ty(borrow),
            Mutability::Val,
            LocalKind::Let,
            base_span,
        );
        let local = Self::local_of(&symbol).expect("a bound local");
        self.define_local(symbol);
        let binding = self.builder.add_statement(
            TreeStatementKind::Let {
                local,
                initializer: borrow,
            },
            base_span,
        );
        let receiver_name = Expr::new(ExprKind::Ident(name), base_span);
        let (receiver_id, _) = self.infer_place(&receiver_name);
        let target_receiver = self
            .receiver_for_inherited(receiver_id, member)
            .unwrap_or(receiver_id);
        let reached = peel_indirection(&self.ty(target_receiver)).clone();
        let receiver_place = self.peel_indirection_nodes(target_receiver);
        let receiver = self.accessor_receiver(&setter, receiver_place);
        let read = Expr::new(
            ExprKind::MemberAccess {
                target: Box::new(receiver_name),
                member: member.to_string(),
                is_safe_nav: false,
            },
            span,
        );
        let combined = Expr::new(
            ExprKind::Binary {
                op: operator,
                left: Box::new(read),
                right: Box::new(value.clone()),
            },
            span,
        );
        let call = self.call_setter(&setter, &setter_member, &reached, receiver, &combined, span);
        self.env.exit_scope();
        let ty = self.ty(call);
        let block = self.add(
            ExpressionKind::Block {
                statements: vec![binding],
                tail: Some(call),
                close_brace: span,
            },
            ty,
            span,
        );
        let kind = TreeStatementKind::Expression { value: block };
        Some(self.builder.add_statement(kind, span))
    }

    /// `super.member = value` or `super.member op= value` (with `compound`), calling the
    /// supertype's setter directly without virtual dispatch (D5 of `interfaces-and-inheritance`,
    /// D2 of `property-delegation`).
    fn check_super_property_write(
        &mut self,
        base: &Expr,
        qualifier: Option<&(String, Span)>,
        member: &str,
        compound: Option<BinaryOp>,
        value: &Expr,
        span: Span,
    ) -> Option<StatementId> {
        let error_stmt = |c: &mut Self| {
            let error = c.error_node(Vec::new(), span);
            c.builder
                .add_statement(TreeStatementKind::Expression { value: error }, span)
        };
        let Some(class) = self.super_class(base.span) else {
            return Some(error_stmt(self));
        };
        let Some(owner) = self.super_target(&class, qualifier, member, span) else {
            return Some(error_stmt(self));
        };
        let setter_member = setter_name(member);
        // Resolve the concrete supertype declaring the setter: first through virtual-table
        // implementations (for open/override properties), falling back to `inherited_owner`
        // (for a final delegated or custom-setter `var` inherited through intermediate classes).
        let implementer = self.super_implementer(&owner, &setter_member);
        let implementer = if self.class_property(&implementer, member).is_some() {
            implementer
        } else {
            self.inherited_owner(&owner, member).unwrap_or(implementer)
        };
        let Some(receiver) = self.super_receiver(&implementer, base.span) else {
            return Some(error_stmt(self));
        };
        self.builder.super_receivers.insert(receiver);
        let reached = peel_indirection(&self.ty(receiver)).clone();
        let Some(setter) = self.property_setter(&reached, member, span) else {
            self.preinferred_places
                .insert(base as *const Expr as usize, (receiver, true, true));
            return None;
        };
        if !self.check_visibility(&setter.symbol, span)
            || !self.check_setter_visibility(&reached, member, span)
        {
            let error = self.error_node(vec![receiver], span);
            let kind = TreeStatementKind::Expression { value: error };
            return Some(self.builder.add_statement(kind, span));
        }
        let base_place = self.peel_indirection_nodes(receiver);
        let receiver_arg = self.accessor_receiver(&setter, base_place);
        self.builder.super_receivers.insert(receiver_arg);
        let call = match compound {
            None => self.call_setter(&setter, &setter_member, &reached, receiver_arg, value, span),
            Some(operator) => {
                // `super` has no side effects (it is `this`), so reading `super.<member>`
                // directly keeps both the read and the write non-dispatched.
                let read = Expr::new(
                    ExprKind::MemberAccess {
                        target: Box::new(base.clone()),
                        member: member.to_string(),
                        is_safe_nav: false,
                    },
                    span,
                );
                let combined = Expr::new(
                    ExprKind::Binary {
                        op: operator,
                        left: Box::new(read),
                        right: Box::new(value.clone()),
                    },
                    span,
                );
                self.call_setter(
                    &setter,
                    &setter_member,
                    &reached,
                    receiver_arg,
                    &combined,
                    span,
                )
            }
        };
        let kind = TreeStatementKind::Expression { value: call };
        Some(self.builder.add_statement(kind, span))
    }

    /// `base.member op= value` where `member` is a class's property of a type parameter that
    /// `base`'s arguments give a type (`b.value += 1` for a `Box<Int>`, D3 of
    /// `generic-classes`): a block binding a borrow of the receiver, then the assignment of the
    /// property with its read combined with the value, each crossing of the word converted once
    /// as in any read and write. Returns `None`, leaving `base` inferred for the assignment's
    /// own checks, for any other target.
    pub(super) fn check_compound_word_property(
        &mut self,
        base: &Expr,
        member: &str,
        operator: BinaryOp,
        value: &Expr,
        span: Span,
    ) -> Option<StatementId> {
        if self.type_name_symbol(base).is_some() {
            return None;
        }
        let key = base as *const Expr as usize;
        let (base_id, writable) = match self.preinferred_places.remove(&key) {
            Some((base_id, _, writable)) => (base_id, writable),
            None => self.infer_place(base),
        };
        // A property the class inherits, through the supertype that declares it.
        let owner = match peel_indirection(&self.ty(base_id)) {
            Type::Class { id, .. } => self.inherited_owner(id, member),
            _ => None,
        };
        let reached = match &owner {
            Some(owner) => match self.arguments_toward(&self.ty(base_id), owner) {
                Some(arguments) => Type::Class {
                    id: owner.clone(),
                    arguments,
                },
                None => self.object_type(owner),
            },
            None => peel_indirection(&self.ty(base_id)).clone(),
        };
        let substituted = match &reached {
            Type::Class { id, .. } => {
                self.ensure_property_inferred(id, member, span);
                let declared = self
                    .class_property(id, member)
                    .filter(|property| property.field.is_some() && !property.is_delegated)
                    .and_then(|property| property.ty.clone())
                    .filter(super::generic_members::is_word_position);
                declared
                    .zip(self.member_arguments(&reached, id))
                    .map(|(ty, arguments)| ty.substitute(&arguments))
            }
            _ => None,
        };
        // `++` and `--` add the number one of the property's type.
        let value = match &substituted {
            Some(ty) if super::assignments::is_increment_unit(value) => {
                let literal = match ty {
                    Type::Int => Some(Literal::Int(1)),
                    Type::Long => Some(Literal::Long(1)),
                    Type::Float => Some(Literal::Float(1.0)),
                    Type::Double => Some(Literal::Double(1.0)),
                    _ => None,
                };
                literal.map(|literal| Expr::new(ExprKind::Literal(literal), value.span))
            }
            Some(_) => Some(value.clone()),
            None => None,
        };
        let Some(value) = value else {
            self.preinferred_places
                .insert(key, (base_id, true, writable));
            return None;
        };
        // The receiver is evaluated once, into a local the read and the write both use.
        self.env.enter_scope();
        let base_place = self.peel_indirection_nodes(base_id);
        let borrow = self.borrow(false, BorrowOrigin::Written, base_place);
        self.synthesized_names += 1;
        let name = format!("receiver#{}", self.synthesized_names);
        let base_span = base.span;
        let symbol = self.bind_local(
            &name,
            self.ty(borrow),
            Mutability::Val,
            LocalKind::Let,
            base_span,
        );
        let local = Self::local_of(&symbol).expect("a bound local");
        self.define_local(symbol);
        let binding = self.builder.add_statement(
            TreeStatementKind::Let {
                local,
                initializer: borrow,
            },
            base_span,
        );
        let target = Expr::new(
            ExprKind::MemberAccess {
                target: Box::new(Expr::new(ExprKind::Ident(name), base_span)),
                member: member.to_string(),
                is_safe_nav: false,
            },
            span,
        );
        let combined = Expr::new(
            ExprKind::Binary {
                op: operator,
                left: Box::new(target.clone()),
                right: Box::new(value),
            },
            span,
        );
        let assignment = self.check_assignment(&target, &combined, span);
        self.env.exit_scope();
        let block = self.add(
            ExpressionKind::Block {
                statements: vec![binding, assignment],
                tail: None,
                close_brace: span,
            },
            Type::Unit,
            span,
        );
        let kind = TreeStatementKind::Expression { value: block };
        Some(self.builder.add_statement(kind, span))
    }

    /// The setter of the property `member` of `reached`, when the property the file reads by
    /// that name has one: a member property of a built-in type, else an extension property of
    /// the file or of an import, whose setter is declared by the getter's module. `None` for a
    /// field, a variant, a state's value, a property without a setter or an unknown name.
    fn property_setter(
        &mut self,
        reached: &Type,
        member: &str,
        span: Span,
    ) -> Option<super::extensions::Extension> {
        // A property of a class or interface with a written or synthesized setter, own or
        // inherited (D11 of `classes`, D2 of `property-delegation`).
        if let Type::Class { id, .. } | Type::Interface { id, .. } = reached {
            let owner = self
                .inherited_owner(id, member)
                .unwrap_or_else(|| id.clone());
            self.ensure_property_inferred(&owner, member, span);
            if let Some(property) = self.class_property(&owner, member) {
                return property.setter.clone();
            }
        }
        let field_or_variant = match reached {
            Type::Struct { id, .. } => self.visible_field_index(id, member).is_some(),
            Type::Enum { id, .. } => self.variant_index(id, member).is_some(),
            Type::Error | Type::Nullable(_) => true,
            _ => false,
        };
        if field_or_variant {
            return None;
        }
        let setter = setter_name(member);
        let (getter, setter) = match self.member(reached, member) {
            Some(getter) if getter.property && getter.builtin.is_none() => {
                (getter.clone(), self.member(reached, &setter)?.clone())
            }
            Some(_) => return None,
            None => {
                let ExtensionLookup::Found {
                    extension: getter, ..
                } = self.find_extension(reached, member)
                else {
                    return None;
                };
                let ExtensionLookup::Found {
                    extension: setter, ..
                } = self.find_extension(reached, &setter)
                else {
                    return None;
                };
                (*getter, *setter)
            }
        };
        (getter.property
            && getter.module == setter.module
            && self.receiver_matches(&setter, reached))
        .then_some(setter)
    }

    /// A call of the setter `setter` (named `setter_member`) of `reached`, with the receiver
    /// borrow `receiver` and `value`, marked as an assignment.
    fn call_setter(
        &mut self,
        setter: &super::extensions::Extension,
        setter_member: &str,
        reached: &Type,
        receiver: ExpressionId,
        value: &Expr,
        span: Span,
    ) -> ExpressionId {
        let name = Expr::new(ExprKind::Ident(setter_member.to_string()), span);
        let args = [CallArg {
            name: None,
            span: value.span,
            value: value.clone(),
            is_trailing_lambda: false,
            is_spread: false,
        }];
        let call = MethodCall {
            callee: &name,
            target: &name,
            member: setter_member,
            is_safe_nav: false,
            type_arguments: &[],
            args: &args,
            expected: None,
        };
        let reported = self.errors.len();
        let call = self.call_extension(call, setter, reached, receiver, span);
        // The value is assigned, not passed: a value of another type is the type mismatch of
        // an assignment (`E4002`), with the argument check's help.
        for error in &mut self.errors[reported..] {
            if let TypeError::ArgumentTypeMismatch {
                expected,
                found,
                span: at,
                help,
            } = error
            {
                if *at == value.span {
                    *error = TypeError::TypeMismatch {
                        expected: expected.clone(),
                        found: found.clone(),
                        span: *at,
                        help: help.take(),
                    };
                }
            }
        }
        if let ExpressionKind::Call(call) = &mut self.builder.expression_mut(call).kind {
            call.operator = Some(SpelledOperator::Assign);
        }
        call
    }

    /// Reports `E4002` when the setter of `p` writes its parameter's type (`set(value: T)`) and
    /// it is not the type the setter takes: the property's, or `T` for a property of type `&T`
    /// (D2).
    pub(super) fn check_setter_parameter(&mut self, p: &ExtensionPropertyDecl) {
        let Some(written) = p.setter.as_ref().and_then(|s| s.parameter_type.as_ref()) else {
            return;
        };
        let expected = p.setter_parameter_type();
        let parameters = super::declarations::type_parameters_of(&p.type_parameters);
        let (written_ty, expected_ty) = self.with_type_parameters(parameters, |c| {
            c.check_annotation_names(written);
            (c.lower_type(written), c.lower_type(&expected))
        });
        if written_ty == Type::Error || expected_ty == Type::Error || written_ty == expected_ty {
            return;
        }
        let help = if expected.span == p.ty.span {
            format!(
                "the setter of '{}' takes a value of the property's type, '{}'",
                p.name, expected_ty
            )
        } else {
            format!(
                "the setter of '{}' takes the new value, a '{}', which its getter lends as a '{}'",
                p.name, expected_ty, p.ty
            )
        };
        self.errors.push(TypeError::TypeMismatch {
            expected: expected_ty,
            found: written_ty,
            span: written.span,
            help: Some(help),
        });
    }
}
