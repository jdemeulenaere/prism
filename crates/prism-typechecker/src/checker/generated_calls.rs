//! Calls of a data class's generated `copy` and `componentK`, written at the call as what the
//! member computes (`data-enum-sealed`, "What the apply changed"): `copy` constructs the class
//! from the written arguments and the receiver's other properties, and `componentK` reads its
//! property. So no unit compiles these members, the default generators of `copy` or a call of
//! them, and `copy` reads the properties it keeps in place rather than by one generator call
//! each.
//!
//! The receiver is held in a local of a block whose value is the construction or the read: it
//! is evaluated first, as a call's receiver is, then the written arguments in their order, then
//! the reads of the properties left to their defaults, which is when Kotlin's `copy` reads
//! them. A `copy` keeping a property the calling file may not read is called as a function,
//! which its unit then compiles (`prism_ast::ClassDecl::data_copy_has_body`).
//!
//! Compile-time cost: one property read checked per property a call keeps, where the declaring
//! unit compiled a function, and a generator per property, for every data class.

use super::extensions::Extension;
use super::{Origin, TypeChecker};
use crate::scope::{Mutability, SymbolKind};
use crate::types::{NominalId, Type};
use prism_ast::{Expr, ExprKind, GeneratedMember, Span};
use prism_typed_tree::{
    Argument, DeclarationPath, ExpressionId, ExpressionKind, LocalKind,
    StatementKind as TreeStatementKind,
};

/// What a call of a data class's generated `copy` or `componentK` was checked into.
pub(super) struct GeneratedCall<'a> {
    /// The receiver's node, a value the call consumes.
    pub(super) receiver: ExpressionId,
    /// The arguments in parameter order, without the receiver, and the written ones' order.
    pub(super) arguments: &'a [Argument],
    pub(super) evaluation_order: &'a [usize],
    /// The parameter types the arguments were checked against, and as the call records them.
    pub(super) checked: &'a [Type],
    pub(super) recorded: &'a [(Option<String>, Type)],
    /// The call's type.
    pub(super) result: &'a Type,
}

impl TypeChecker {
    /// The generated member of the data class `id` that `extension`, a member named `member`,
    /// is: one the parser declared, not a written overload of its name.
    fn generated_member_of(
        &self,
        id: &NominalId,
        member: &str,
        extension: &Extension,
    ) -> Option<GeneratedMember> {
        let info = self.classes.get(id)?;
        let path = extension.path(member);
        std::iter::once(super::classes::function_key(member))
            .chain(info.overloads.get(member).cloned().unwrap_or_default())
            .find_map(|key| match info.members.get(&key) {
                Some(super::classes::Member::Function(function))
                    if function.generated.is_some() && function.extension.path(member) == path =>
                {
                    function.generated
                }
                _ => None,
            })
    }

    /// The names of the data class `id`'s primary constructor properties, in order: the
    /// parameters of its generated `copy`.
    fn data_property_names(&self, id: &NominalId) -> Option<Vec<String>> {
        let info = self.classes.get(id)?;
        std::iter::once(super::classes::function_key("copy"))
            .chain(info.overloads.get("copy").cloned().unwrap_or_default())
            .find_map(|key| match info.members.get(&key) {
                Some(super::classes::Member::Function(function))
                    if function.generated == Some(GeneratedMember::Copy) =>
                {
                    match &function.extension.symbol.kind {
                        SymbolKind::Function { param_names, .. } => Some(param_names.clone()),
                        _ => None,
                    }
                }
                _ => None,
            })
    }

    /// The property a destructuring entry `index` (from 1) of a value of type `ty` reads in
    /// place of a call of `componentK`: that of a data class's generated `componentK`, when this
    /// file sees it.
    pub(super) fn generated_component_property(&self, ty: &Type, index: usize) -> Option<String> {
        let Type::Class { id, .. } = ty else {
            return None;
        };
        let member = format!("component{}", index);
        let info = self.classes.get(id)?;
        let generated = std::iter::once(super::classes::function_key(&member))
            .chain(info.overloads.get(&member).cloned().unwrap_or_default())
            .any(|key| {
                matches!(info.members.get(&key), Some(super::classes::Member::Function(function))
                    if function.generated == Some(GeneratedMember::Component(index)))
            });
        if !generated {
            return None;
        }
        let name = self.data_property_names(id)?.get(index - 1)?.clone();
        self.class_property(id, &name)?;
        Some(name)
    }

    /// The call `call` of `member` (`extension`) written as what the member computes when it is
    /// a data class's generated `copy` or `componentK`; `None` for any other call, which is
    /// built as a call.
    pub(super) fn expand_generated_call(
        &mut self,
        extension: &Extension,
        member: &str,
        call: GeneratedCall,
        span: Span,
    ) -> Option<ExpressionId> {
        let Type::Class { id, .. } = &extension.receiver else {
            return None;
        };
        let generated = self.generated_member_of(id, member, extension)?;
        let names = self.data_property_names(id)?;
        match generated {
            GeneratedMember::Copy => self.expand_copy(id, &names, call, span),
            GeneratedMember::Component(index) => {
                let name = names.get(index.checked_sub(1)?)?.clone();
                self.class_property(id, &name)?;
                let result = call.result.clone();
                Some(
                    self.held_receiver(call.receiver, span, |checker, receiver| {
                        let read = Expr::new(
                            ExprKind::MemberAccess {
                                target: Box::new(receiver),
                                member: name,
                                is_safe_nav: false,
                            },
                            span,
                        );
                        let read = checker.with_consuming(true, |c| {
                            c.check_argument(&read, &result, Origin::Value)
                        });
                        (read, result)
                    }),
                )
            }
            _ => None,
        }
    }

    /// `copy` as a construction of the class `id`, whose properties are `names`, from the
    /// written arguments and the receiver's other properties.
    fn expand_copy(
        &mut self,
        id: &NominalId,
        names: &[String],
        call: GeneratedCall,
        span: Span,
    ) -> Option<ExpressionId> {
        if names.len() != call.arguments.len() {
            return None;
        }
        // Every property it keeps is read here, so this file must see each.
        for (name, argument) in names.iter().zip(call.arguments) {
            if matches!(argument, Argument::Default(_)) && self.class_property(id, name).is_none() {
                return None;
            }
        }
        // The primary constructor: the one whose parameters are the properties.
        let constructor = self
            .classes
            .get(id)?
            .constructors
            .iter()
            .find(|constructor| {
                matches!(&constructor.symbol.kind, SymbolKind::Function { param_names, .. }
                    if param_names == names)
            })?
            .clone();
        let SymbolKind::Function {
            fn_type: fn_type @ Type::Fn { params, .. },
            ..
        } = &constructor.symbol.kind
        else {
            return None;
        };
        let path = DeclarationPath::new(id.module.clone(), id.name.clone())
            .with_signature(constructor.symbol.signature());
        let result = call.result.clone();
        Some(
            self.held_receiver(call.receiver, span, |checker, receiver| {
                let mut arguments = call.arguments.to_vec();
                let mut order = call.evaluation_order.to_vec();
                for (index, argument) in arguments.iter_mut().enumerate() {
                    if !matches!(argument, Argument::Default(_)) {
                        continue;
                    }
                    let read = Expr::new(
                        ExprKind::MemberAccess {
                            target: Box::new(receiver.clone()),
                            member: names[index].clone(),
                            is_safe_nav: false,
                        },
                        span,
                    );
                    let checked = &call.checked[index];
                    let mut node = checker
                        .with_consuming(true, |c| c.check_argument(&read, checked, Origin::Value));
                    // A property of a type parameter or generic function type is passed in its
                    // erased ABI form; peel an outer `AdaptFunction` whose inner value is already
                    // in that form so `copy()` avoids an unnecessary adapt-out + adapt-back.
                    if params
                        .get(index)
                        .is_some_and(super::generic_members::has_erased_position)
                    {
                        let target = &call.recorded[index].1;
                        let matches_target = matches!(
                            checker.builder.kind(node),
                            ExpressionKind::Coerce {
                                value: inner,
                                kind: prism_typed_tree::CoercionKind::AdaptFunction { .. },
                            } if checker.ty(*inner) == *target
                        );
                        if matches_target {
                            checker.unwrap_adapt_function(node);
                        }
                        node = checker.convert_to_form(node, target, span);
                    }
                    *argument = Argument::Written(node);
                    order.push(index);
                }
                let callee = checker.add(
                    ExpressionKind::FunctionReference(path),
                    fn_type.clone(),
                    span,
                );
                let construction = checker.build_call_with_context(
                    callee,
                    arguments,
                    call.recorded.to_vec(),
                    prism_typed_tree::InlineParameters::NONE,
                    Vec::new(),
                    order,
                    false,
                    false,
                    result.clone(),
                    span,
                );
                (construction, result)
            }),
        )
    }

    /// A block holding `receiver` in a local of its own, whose value is what `body` makes of an
    /// expression reading that local.
    fn held_receiver(
        &mut self,
        receiver: ExpressionId,
        span: Span,
        body: impl FnOnce(&mut Self, Expr) -> (ExpressionId, Type),
    ) -> ExpressionId {
        self.env.enter_scope();
        self.synthesized_names += 1;
        let name = format!("received#{}", self.synthesized_names);
        let ty = self.ty(receiver);
        let symbol = self.bind_local(&name, ty, Mutability::Val, LocalKind::Let, span);
        let local = Self::local_of(&symbol).expect("a bound local");
        self.define_local(symbol);
        let statement = self.builder.add_statement(
            TreeStatementKind::Let {
                local,
                initializer: receiver,
            },
            span,
        );
        let (tail, ty) = body(self, Expr::new(ExprKind::Ident(name), span));
        self.env.exit_scope();
        self.add(
            ExpressionKind::Block {
                statements: vec![statement],
                tail: Some(tail),
                close_brace: span,
            },
            ty,
            span,
        )
    }
}
