//! Operator uses in the type checker (D4, D7 to D10, D12 and D13 of `operator-conventions`).
//!
//! Where the built-in operator does not apply, operator syntax calls the `operator` function
//! of its convention, found by name on the receiver's type through the file and its imports:
//! binary and unary operators, orderings through `compareTo`, membership through `contains`,
//! compound assignments, `invoke`, indexing through `get` and `set`, and `for` loops through
//! the cursor protocol. The conventions and the checks of `operator` declarations are in
//! `operator_declarations`.

use super::extensions::ExtensionLookup;
use super::method_calls::{FoundExtension, MethodCall};
use super::operator_declarations::{mutable_accessor_name, served, MUTABLE_ACCESSOR_SUFFIX};
use super::{Origin, TypeChecker};
use crate::error::TypeError;
use crate::scope::{Mutability, SymbolKind};
use crate::types::Type;
use prism_ast::decl::ReceiverMode;
use prism_ast::expr::{BinaryOp, CallArg, Expr, ExprKind, Literal, UnaryOp};
use prism_ast::Span;
use prism_typed_tree::{
    Argument, BorrowOrigin, BuiltinFunction, Call, Callee, ExpressionId, ExpressionKind, LocalKind,
    ParameterKind, SpelledOperator, StatementId, UnaryOperator,
};

/// An operator use whose function is looked up on its receiver: the receiver already inferred,
/// the other operands as the arguments of the call it spells (D4).
pub(super) struct OperatorUse<'a> {
    /// The operator the call is marked with.
    pub(super) operator: SpelledOperator,
    /// The convention's name (`plus`), or the `mut` accessor's table name (`get#mut`).
    pub(super) name: &'a str,
    /// The receiver as written, and its node: a place read in place or a consumed temporary.
    pub(super) target: &'a Expr,
    pub(super) receiver: ExpressionId,
    pub(super) is_place: bool,
    pub(super) writable: bool,
    pub(super) args: &'a [CallArg],
    pub(super) span: Span,
    pub(super) expected: Option<&'a Type>,
}

/// Why no operator function served an operator use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum OperatorMiss {
    /// No function of the convention's name on the receiver's type.
    Missing,
    /// A function of that name not declared `operator`.
    Unmarked,
    /// A nullable receiver, whose payload's type has the operator function.
    Nullable,
}

impl TypeChecker {
    /// Whether `expr` stands for an operand already inferred.
    pub(super) fn is_preinferred(&self, expr: &Expr) -> bool {
        self.preinferred_arguments
            .contains_key(&(expr as *const Expr as usize))
    }

    /// The node of the operand `expr` stands for, if it was inferred before its operator
    /// function was looked up, with whether it is a place read in place.
    pub(super) fn take_preinferred(&mut self, expr: &Expr) -> Option<(ExpressionId, bool)> {
        if self.preinferred_arguments.is_empty() {
            return None;
        }
        self.preinferred_arguments
            .remove(&(expr as *const Expr as usize))
    }

    /// Infers an operand of an operator as `infer_read` does (a place read in place, anything
    /// else a consumed temporary), without peeling its `&`, `&mut` and `Heap<T>` layers, and
    /// says whether it was read in place.
    pub(super) fn infer_operator_operand(&mut self, expr: &Expr) -> (ExpressionId, bool) {
        let read_in_place = self.is_place(expr)
            || self.implicit_this_field(expr).is_some()
            || matches!(&expr.kind, ExprKind::MemberAccess { target, .. }
                if self.type_name_symbol(target).is_none());
        let id = self.with_origin(Origin::Value, |c| c.infer_read(expr));
        (id, read_in_place)
    }

    /// Calls the operator function `use_.name` of the receiver's type, found as a method call
    /// finds an extension (members, then the file's own extensions, then its imports', through
    /// `&`, `&mut` and `Heap<T>` layers), and marks the call with the operator. A function of
    /// that name not declared `operator`, none at all, or a nullable receiver is a miss, which
    /// the caller reports; an ambiguous import is `E4012`.
    pub(super) fn call_operator(
        &mut self,
        mut use_: OperatorUse,
    ) -> Result<ExpressionId, OperatorMiss> {
        // A member of a class or interface whose file is not imported (owner's decision 6 of
        // `kotlin-collections`). A `for` loop's protocol is the loop's, not a use the file
        // writes: `iterator()`, `hasNext()` and `next()` are found on whatever type the loop
        // is given, every one of which the file's imports reach.
        let through_imports = if matches!(use_.operator, SpelledOperator::For) {
            Ok(None)
        } else {
            self.receiver_through_imports(use_.receiver, use_.name, use_.span)
        };
        if let Ok(Some(upcast)) = through_imports {
            use_.receiver = upcast;
            use_.is_place = false;
        }
        if through_imports.is_err() {
            let mut children = vec![use_.receiver];
            for arg in use_.args {
                children.push(self.abandoned_argument(&arg.value));
            }
            return Ok(self.error_node(children, use_.span));
        }
        // An operator member the receiver's class inherits is called on the receiver upcast
        // to the supertype that declares it, as a method call is (D13 of `generic-classes`).
        if let Some(upcast) = self.receiver_for_inherited(use_.receiver, use_.name) {
            use_.receiver = upcast;
            use_.is_place = false;
        }
        let receiver_ty = self.ty(use_.receiver);
        if let Type::Nullable(payload) = super::ownership::peel_references(&receiver_ty) {
            let mut layers = Vec::new();
            let (lookup, _) = self.find_extension_through_indirection(
                payload.as_ref().clone(),
                use_.name,
                &mut layers,
            );
            return Err(match lookup {
                ExtensionLookup::Found { extension, .. } if extension.is_operator => {
                    OperatorMiss::Nullable
                }
                ExtensionLookup::Overloaded => OperatorMiss::Nullable,
                _ => OperatorMiss::Missing,
            });
        }
        let mut layers = Vec::new();
        let (lookup, mut reached) =
            self.find_extension_through_indirection(receiver_ty.clone(), use_.name, &mut layers);
        // An operator extension found on an ancestor of the receiver's class or interface
        // receives the value as that ancestor, as a method call's does (`xs + ys` on a
        // `List<Int>` calls `Iterable<T>.plus`), and likewise for a scalar or string reaching
        // an operator extension on `Comparable<T>`.
        if !matches!(lookup, ExtensionLookup::None) {
            let value_type = super::ownership::peel_references(&receiver_ty).clone();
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
                    self.upcast_to_owner(use_.receiver, &value_type, &reached.clone())
                {
                    use_.receiver = upcast;
                    use_.is_place = false;
                    reached = target;
                }
            }
        }
        // Operator functions overloaded on their operands: the operands choose, as the
        // arguments of the call the operator spells (D9 of `overloads`).
        let several = matches!(lookup, ExtensionLookup::Overloaded);
        let (lookup, overloaded) = match self.choose_extension(
            lookup,
            &reached,
            use_.name,
            &[],
            use_.args,
            true,
            use_.span,
        ) {
            Ok((lookup, overloaded)) => (
                lookup,
                overloaded.map(|overloaded| (overloaded, reached.clone())),
            ),
            Err(mut children) => {
                children.insert(0, use_.receiver);
                return Ok(self.error_node(children, use_.span));
            }
        };
        let (extension, own) = match lookup {
            ExtensionLookup::Overloaded => return Err(OperatorMiss::Missing),
            // Several functions of the name, none of them declared `operator`.
            ExtensionLookup::None if several => return Err(OperatorMiss::Unmarked),
            ExtensionLookup::None | ExtensionLookup::MissingContext(_) => {
                return Err(OperatorMiss::Missing)
            }
            ExtensionLookup::Ambiguous(modules) => {
                let call = self.give_up_call(use_.receiver, use_.args, use_.span);
                self.errors.push(TypeError::AmbiguousImport {
                    name: format!("{}.{}", reached, use_.name),
                    modules,
                    span: use_.span,
                });
                return Ok(call);
            }
            ExtensionLookup::Found { extension, .. }
                if !extension.is_operator
                    && !self.member_overrides_operator(&extension, use_.name) =>
            {
                return Err(OperatorMiss::Unmarked)
            }
            ExtensionLookup::Found { extension, own } => (extension, own),
        };
        let member = use_
            .name
            .trim_end_matches(MUTABLE_ACCESSOR_SUFFIX)
            .to_string();
        let callee = Expr::new(ExprKind::Ident(member.clone()), use_.span);
        let call = self.call_found_extension(
            MethodCall {
                callee: &callee,
                target: use_.target,
                member: &member,
                is_safe_nav: false,
                type_arguments: &[],
                args: use_.args,
                expected: use_.expected,
            },
            FoundExtension {
                extension,
                own,
                reached,
                receiver: use_.receiver,
                receiver_ty,
                is_place: use_.is_place,
                writable: use_.writable,
                layers: &layers,
                through_nullable: false,
            },
            use_.span,
        );
        if let ExpressionKind::Call(call) = &mut self.builder.expression_mut(call).kind {
            call.operator = Some(use_.operator);
        }
        if let Some((overloaded, reached)) = overloaded {
            let source = super::overloads::Source::Extension {
                reached: &reached,
                name: use_.name,
                operators: true,
            };
            self.finish_overloaded_call(&source, &overloaded, &[], use_.args, true, use_.span);
        }
        Ok(call)
    }

    /// The operand `id`, a value of a word type parameter bounded by a class or an interface,
    /// as a value of its bound, whose operator members then serve it; `None` for any other.
    fn operand_as_bound(&mut self, id: ExpressionId) -> Option<ExpressionId> {
        let ty = self.ty(id);
        let Type::Parameter(parameter) = super::ownership::peel_indirection(&ty) else {
            return None;
        };
        if !parameter.is_word
            || !matches!(
                parameter.upper_bound.as_deref(),
                Some(Type::Class { .. } | Type::Interface { .. })
            )
        {
            return None;
        }
        self.bound_receiver(id)
    }

    /// Whether `extension`, a member function of a class or an interface named `name`,
    /// overrides an operator member: then it is an operator too (D13 of `generic-classes`).
    fn member_overrides_operator(
        &self,
        extension: &super::extensions::Extension,
        name: &str,
    ) -> bool {
        match &extension.receiver {
            Type::Class { id, .. } | Type::Interface { id, .. } => {
                self.overrides_operator(id, &super::classes::function_key(name))
            }
            _ => false,
        }
    }

    /// Reports `E4002` for the operator use `use_text` (`a * b`) whose receiver of type
    /// `receiver` has no operator function `function` serving it: with help naming the
    /// declaration to add (`declaration`), saying to mark an existing function `operator`, or
    /// suggesting a safe call `safe_call` on a nullable receiver.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn report_missing_operator(
        &mut self,
        miss: OperatorMiss,
        message: String,
        receiver: &Type,
        function: &str,
        declaration: String,
        safe_call: String,
        span: Span,
    ) {
        let reached = super::ownership::peel_indirection(receiver).clone();
        let help = match miss {
            OperatorMiss::Missing => match self.unimported_module_help(&reached) {
                // The function may well exist where the type does (D3): say so first.
                Some(import) => format!(
                    "{} if it declares '{}', or declare '{}'",
                    import, function, declaration
                ),
                None => format!("declare '{}'", declaration),
            },
            OperatorMiss::Unmarked => format!(
                "'{}' must be declared 'operator fun {}.{}' to serve {}",
                function,
                reached,
                function,
                served(function)
            ),
            OperatorMiss::Nullable => format!(
                "the receiver may be null: call the operator function with a safe call, '{}'",
                safe_call
            ),
        };
        self.errors.push(TypeError::MissingOperatorFunction {
            message,
            receiver: reached,
            function: function.to_string(),
            help: Some(help),
            span,
            import_suggestions: Vec::new(),
        });
    }

    /// Registers `node`, inferred from `operand`, as the argument `argument` stands for (a
    /// clone of `operand` in the operator's call), returning its address key.
    fn preinfer(&mut self, argument: &Expr, node: ExpressionId, is_place: bool) -> usize {
        let key = argument as *const Expr as usize;
        self.preinferred_arguments.insert(key, (node, is_place));
        key
    }

    /// Infers `left op right` for an arithmetic or ordering operator (D3, D4 and D7): the
    /// built-in operator when it accepts the operand types, else the operator function of the
    /// left operand's type (`plus`, or `compareTo` compared with `0`). The left operand is the
    /// receiver; the right one is checked as the function's argument, or, when the left one
    /// has a built-in type, was inferred before and is passed on as it is.
    pub(super) fn infer_operator_binary(
        &mut self,
        op: BinaryOp,
        left: &Expr,
        right: &Expr,
        span: Span,
    ) -> ExpressionId {
        let (left_raw, left_in_place) = self.infer_operator_operand(left);
        // A value of a type parameter bounded by a class or an interface takes the operators
        // its bound declares, called on it as the bound (D6 and D13 of `generic-classes`).
        let (left_raw, left_in_place) = match self.operand_as_bound(left_raw) {
            Some(bound) => (bound, false),
            None => (left_raw, left_in_place),
        };
        let left_ty = super::ownership::peel_indirection(&self.ty(left_raw)).clone();
        // The unit of an increment through `get` and `set` or through a setter, added to the
        // element or the property read (D10 of `kotlin-spellings`): typed by it, and never an
        // argument of an operator function.
        if super::assignments::is_increment_unit(right) {
            let left_id = self.peel_indirection_nodes(left_raw);
            return match self.increment_unit(&left_ty, right.span) {
                // An increment keeps its operand's type (D5 of `numeric-tower`).
                Some(unit) => {
                    let kind = ExpressionKind::Binary {
                        operator: super::expressions::binary_operator(op),
                        left: left_id,
                        right: unit,
                    };
                    self.add(kind, left_ty.clone(), span)
                }
                None => {
                    self.report_increment_mismatch(&left_ty, None, span);
                    self.error_node(vec![left_id], span)
                }
            };
        }
        let name = match op {
            BinaryOp::Add => "plus",
            BinaryOp::Sub => "minus",
            BinaryOp::Mul => "times",
            BinaryOp::Div => "div",
            BinaryOp::Mod => "rem",
            _ => "compareTo",
        };
        let spelled = spelled_binary(op);
        let ordering = name == "compareTo";
        let argument = CallArg {
            name: None,
            value: right.clone(),
            span: right.span,
            is_trailing_lambda: false,
            is_spread: false,
        };
        let args = std::slice::from_ref(&argument);
        if has_builtin_operators(&left_ty) {
            let (right_raw, right_in_place) = self.infer_operator_operand(right);
            let right_ty = super::ownership::peel_indirection(&self.ty(right_raw)).clone();
            let builtin = left_ty == Type::Error
                || right_ty == Type::Error
                || if ordering {
                    super::expressions::ordering_type(&left_ty, &right_ty).is_some()
                } else {
                    super::expressions::arithmetic_result(op, &left_ty, &right_ty).is_some()
                };
            // `String + x` for any `x` with a text form is the template `"$a$b"` (D15 of
            // `strings-as-objects`), Kotlin's `String.plus(Any?)`, a member that no extension
            // overrides.
            if !builtin && op == BinaryOp::Add && left_ty == Type::String && right_ty != Type::Error
            {
                use super::templates::TextFormUse;
                let left_part = self.check_text_form(
                    left,
                    left_raw,
                    left_in_place,
                    TextFormUse::Template { following: "" },
                );
                let right_part = self.check_text_form(
                    right,
                    right_raw,
                    right_in_place,
                    TextFormUse::Template { following: "" },
                );
                let parts = vec![
                    prism_typed_tree::TemplatePart::Value(left_part),
                    prism_typed_tree::TemplatePart::Value(right_part),
                ];
                return self.add(ExpressionKind::Template { parts }, Type::String, span);
            }
            if !builtin {
                // An operator function of a built-in type for other operand types
                // (`Int.times(Dp)`), with the right operand already inferred.
                let key = self.preinfer(&argument.value, right_raw, right_in_place);
                let called = self.call_operator(OperatorUse {
                    operator: spelled,
                    name,
                    target: left,
                    receiver: left_raw,
                    is_place: left_in_place,
                    writable: true,
                    args,
                    span,
                    expected: None,
                });
                self.preinferred_arguments.remove(&key);
                match called {
                    Ok(call) => return self.finish_ordering(op, call, ordering, span),
                    Err(OperatorMiss::Unmarked) => {
                        let (left_id, right_id) = (
                            self.peel_indirection_nodes(left_raw),
                            self.peel_indirection_nodes(right_raw),
                        );
                        self.report_missing_operator(
                            OperatorMiss::Unmarked,
                            operator_message(op, &left_ty, &right_ty),
                            &left_ty,
                            name,
                            String::new(),
                            String::new(),
                            span,
                        );
                        return self.error_node(vec![left_id, right_id], span);
                    }
                    Err(_) => {}
                }
            }
            let left_id = self.peel_indirection_nodes(left_raw);
            let right_id = self.peel_indirection_nodes(right_raw);
            return self.builtin_binary(op, left_id, right_id, span);
        }
        let called = self.call_operator(OperatorUse {
            operator: spelled,
            name,
            target: left,
            receiver: left_raw,
            is_place: left_in_place,
            writable: true,
            args,
            span,
            expected: None,
        });
        match called {
            Ok(call) => self.finish_ordering(op, call, ordering, span),
            Err(miss) => {
                let right_id = self.infer_operand(right);
                let right_ty = self.ty(right_id);
                let left_id = self.peel_indirection_nodes(left_raw);
                if left_ty != Type::Error && right_ty != Type::Error {
                    let parameter = if ordering {
                        format!("&{}", right_ty)
                    } else {
                        right_ty.to_string()
                    };
                    let result = if ordering {
                        ": Int".to_string()
                    } else {
                        String::new()
                    };
                    self.report_missing_operator(
                        miss,
                        operator_message(op, &left_ty, &right_ty),
                        &left_ty,
                        name,
                        format!(
                            "operator fun {}.{}(other: {}){}",
                            left_ty, name, parameter, result
                        ),
                        format!("{}?.{}({})", left, name, right),
                        span,
                    );
                }
                self.error_node(vec![left_id, right_id], span)
            }
        }
    }

    /// The value of an operator use whose call is `call`: the call itself, or for an ordering
    /// operator the built-in comparison of the call's `Int` with `0` (D7).
    fn finish_ordering(
        &mut self,
        op: BinaryOp,
        call: ExpressionId,
        ordering: bool,
        span: Span,
    ) -> ExpressionId {
        if !ordering || self.ty(call) == Type::Error {
            return call;
        }
        let zero = self.add(ExpressionKind::Literal(Literal::Int(0)), Type::Int, span);
        let kind = ExpressionKind::Binary {
            operator: super::expressions::binary_operator(op),
            left: call,
            right: zero,
        };
        self.add(kind, Type::Bool, span)
    }

    /// Infers `left in right` or `left !in right` (D8): the built-in range test on a `Range`,
    /// else `right.contains(left)` (a list's intrinsic member or an operator function), with
    /// `left` evaluated first; `!in` negates it.
    pub(super) fn infer_membership(
        &mut self,
        op: BinaryOp,
        left: &Expr,
        right: &Expr,
        span: Span,
    ) -> ExpressionId {
        let spelled = if op == BinaryOp::In {
            SpelledOperator::In
        } else {
            SpelledOperator::NotIn
        };
        let (right_raw, right_in_place) = self.infer_operator_operand(right);
        let (right_raw, right_in_place) = match self.operand_as_bound(right_raw) {
            Some(bound) => (bound, false),
            None => (right_raw, right_in_place),
        };
        let right_ty = super::ownership::peel_indirection(&self.ty(right_raw)).clone();
        let test = if right_ty == Type::Error {
            let left_id = self.infer_operand(left);
            let right_id = self.peel_indirection_nodes(right_raw);
            return self.error_node(vec![left_id, right_id], span);
        } else if matches!(&right_ty, Type::Struct { id, .. } if *id == prism_typed_tree::NominalId::builtin_range())
        {
            let element = self.check_operand(left, &Type::Int);
            let range = self.peel_indirection_nodes(right_raw);
            let range = self.consume(range);
            let range_ty = self.ty(range);
            let call = Call {
                callee: Callee::Builtin(BuiltinFunction::RangeContains),
                arguments: vec![Argument::Written(range), Argument::Written(element)],
                parameters: vec![
                    (Some(super::THIS.to_string()), range_ty),
                    (Some("element".to_string()), Type::Int),
                ],
                parameter_kinds: vec![ParameterKind::Plain, ParameterKind::Plain],
                inline_parameters: prism_typed_tree::InlineParameters::NONE,
                type_arguments: Vec::new(),
                // The element is written first.
                evaluation_order: vec![1, 0],
                has_receiver: false,
                has_context: false,
                is_compose: false,
                operator: Some(spelled),
                keeps: Vec::new(),
            };
            self.add(ExpressionKind::Call(call), Type::Bool, span)
        } else {
            let argument = CallArg {
                name: None,
                value: left.clone(),
                span: left.span,
                is_trailing_lambda: false,
                is_spread: false,
            };
            let called = self.call_operator(OperatorUse {
                operator: spelled,
                name: "contains",
                target: right,
                receiver: right_raw,
                is_place: right_in_place,
                writable: true,
                args: std::slice::from_ref(&argument),
                span,
                expected: None,
            });
            match called {
                Ok(call) => {
                    // `a in b` evaluates `a` first, as written (D4).
                    if let ExpressionKind::Call(call) = &mut self.builder.expression_mut(call).kind
                    {
                        let receiver = usize::from(call.has_context);
                        call.evaluation_order.retain(|&index| index != receiver);
                        call.evaluation_order.push(receiver);
                    }
                    call
                }
                Err(miss) => {
                    let left_id = self.infer_operand(left);
                    let left_ty = self.ty(left_id);
                    let right_id = self.peel_indirection_nodes(right_raw);
                    if left_ty != Type::Error {
                        self.report_missing_operator(
                            miss,
                            format!(
                                "operator '{}' cannot be applied to '{}' and '{}'",
                                op.as_str(),
                                left_ty,
                                right_ty
                            ),
                            &right_ty,
                            "contains",
                            format!(
                                "operator fun {}.contains(element: &{}): Boolean",
                                right_ty, left_ty
                            ),
                            format!("{}?.contains({})", right, left),
                            span,
                        );
                    }
                    return self.error_node(vec![left_id, right_id], span);
                }
            }
        };
        if op == BinaryOp::NotIn && self.ty(test) != Type::Error {
            let kind = ExpressionKind::Unary {
                operator: UnaryOperator::Not,
                operand: test,
            };
            return self.add(kind, Type::Bool, span);
        }
        test
    }

    /// Infers `-operand` or `!operand` (D4): the built-in negation of an `Int` or `Double` or
    /// `!` of a `Bool`, else `unaryMinus()` or `not()` of the operand's type.
    pub(super) fn infer_operator_unary(
        &mut self,
        op: UnaryOp,
        operand: &Expr,
        span: Span,
    ) -> ExpressionId {
        let (raw, in_place) = self.infer_operator_operand(operand);
        let ty = super::ownership::peel_indirection(&self.ty(raw)).clone();
        let negate = op == UnaryOp::Neg;
        let builtin = match ty {
            Type::Error | Type::Nothing => true,
            ref ty if ty.is_number() => negate,
            Type::Bool => !negate,
            _ => false,
        };
        if builtin || has_builtin_operators(&ty) {
            let id = self.peel_indirection_nodes(raw);
            return self.builtin_unary(op, id, span);
        }
        let (name, spelled) = if negate {
            ("unaryMinus", SpelledOperator::Negate)
        } else {
            ("not", SpelledOperator::Not)
        };
        let called = self.call_operator(OperatorUse {
            operator: spelled,
            name,
            target: operand,
            receiver: raw,
            is_place: in_place,
            writable: true,
            args: &[],
            span,
            expected: None,
        });
        match called {
            Ok(call) => call,
            Err(miss) => {
                let id = self.peel_indirection_nodes(raw);
                self.report_missing_operator(
                    miss,
                    format!("operator '{}' cannot be applied to '{}'", op.as_str(), ty),
                    &ty,
                    name,
                    format!("operator fun {}.{}(): {}", ty, name, ty),
                    format!("{}?.{}()", operand, name),
                    span,
                );
                self.error_node(vec![id], span)
            }
        }
    }
}

/// Whether a built-in operator may accept operands of type `ty`, so its own diagnostics apply
/// when no operator function serves the use: the scalars, `String`, the types that stand for
/// none (errors, `Nothing`, type parameters, unresolved names), and nullables of them.
pub(super) fn has_builtin_operators(ty: &Type) -> bool {
    if let Type::Nullable(inner) = ty {
        return has_builtin_operators(inner);
    }
    ty.is_number()
        || matches!(
            ty,
            Type::Bool
                | Type::Char
                | Type::EnumClass(_)
                | Type::String
                | Type::Unit
                | Type::Error
                | Type::Nothing
                | Type::Parameter(_)
                | Type::Opaque(_)
        )
}

/// The marked operator of an arithmetic or ordering operator.
fn spelled_binary(op: BinaryOp) -> SpelledOperator {
    match op {
        BinaryOp::Add => SpelledOperator::Add,
        BinaryOp::Sub => SpelledOperator::Subtract,
        BinaryOp::Mul => SpelledOperator::Multiply,
        BinaryOp::Div => SpelledOperator::Divide,
        BinaryOp::Mod => SpelledOperator::Remainder,
        BinaryOp::Lt => SpelledOperator::Less,
        BinaryOp::LtEq => SpelledOperator::LessOrEqual,
        BinaryOp::Gt => SpelledOperator::Greater,
        _ => SpelledOperator::GreaterOrEqual,
    }
}

/// `operator '*' cannot be applied to 'Point' and 'Point'`.
fn operator_message(op: BinaryOp, left: &Type, right: &Type) -> String {
    format!(
        "operator '{}' cannot be applied to '{}' and '{}'",
        op.as_str(),
        left,
        right
    )
}

/// The convention name of an arithmetic operator (`plus` for `+`).
pub(super) fn arithmetic_name(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "plus",
        BinaryOp::Sub => "minus",
        BinaryOp::Mul => "times",
        BinaryOp::Div => "div",
        _ => "rem",
    }
}

impl TypeChecker {
    /// The operator function a compound assignment `target op= value` calls on a target of type
    /// `target_ty` when its operator is not built in (D13): the function of the convention on
    /// the target's type, its argument checked from `value` (or the operand `preinferred`
    /// already inferred), and its result of the target's type (`E4002` otherwise). The target
    /// is the receiver, borrowed or moved by the function's mode. A miss is the caller's to
    /// report; `Err(None)` means a diagnostic was reported here.
    pub(super) fn compound_function(
        &mut self,
        operator: BinaryOp,
        target: &Expr,
        target_ty: &Type,
        value: &Expr,
        preinferred: Option<(ExpressionId, bool)>,
        span: Span,
    ) -> Result<(ExpressionId, prism_typed_tree::CompoundFunction), Option<OperatorMiss>> {
        let argument = CallArg {
            name: None,
            value: value.clone(),
            span: value.span,
            is_trailing_lambda: false,
            is_spread: false,
        };
        let result =
            self.compound_function_with(operator, target, target_ty, &argument, preinferred, span);
        // The side tables are keyed by the argument's address, which ends here, also when
        // the function chosen among overloads was not called after all (a consuming one
        // whose target cannot be moved, one that is not visible).
        self.forget_arguments(std::slice::from_ref(&argument));
        result
    }

    /// [`Self::compound_function`], whose value is the argument `argument` of the function's
    /// call.
    fn compound_function_with(
        &mut self,
        operator: BinaryOp,
        target: &Expr,
        target_ty: &Type,
        argument: &CallArg,
        preinferred: Option<(ExpressionId, bool)>,
        span: Span,
    ) -> Result<(ExpressionId, prism_typed_tree::CompoundFunction), Option<OperatorMiss>> {
        let name = arithmetic_name(operator);
        let args = std::slice::from_ref(argument);
        if let Type::Nullable(payload) = target_ty {
            let mut layers = Vec::new();
            let (lookup, _) = self.find_extension_through_indirection(
                payload.as_ref().clone(),
                name,
                &mut layers,
            );
            return Err(Some(match lookup {
                ExtensionLookup::Found { extension, .. } if extension.is_operator => {
                    OperatorMiss::Nullable
                }
                _ => OperatorMiss::Missing,
            }));
        }
        let mut layers = Vec::new();
        let (lookup, reached) =
            self.find_extension_through_indirection(target_ty.clone(), name, &mut layers);
        // Operator functions overloaded on their operand: the operand chooses (D9 of
        // `overloads`).
        let mut overloaded = None;
        let lookup = if matches!(lookup, ExtensionLookup::Overloaded) {
            if let Some((node, is_place)) = preinferred {
                self.preinfer(&argument.value, node, is_place);
            }
            match self.choose_extension(lookup, &reached, name, &[], args, true, span) {
                // Several functions of the name, none of them declared `operator`.
                Ok((ExtensionLookup::None, _)) => return Err(Some(OperatorMiss::Unmarked)),
                Ok((lookup, call)) => {
                    overloaded = call;
                    lookup
                }
                Err(_) => return Err(None),
            }
        } else {
            lookup
        };
        let extension = match lookup {
            // The target is the receiver itself, never reached through a reference or box.
            ExtensionLookup::Found { .. } if !layers.is_empty() => {
                return Err(Some(OperatorMiss::Missing))
            }
            ExtensionLookup::Found { extension, .. } if !extension.is_operator => {
                return Err(Some(OperatorMiss::Unmarked))
            }
            ExtensionLookup::Found { extension, own } => {
                if own {
                    self.inferred_own_extension(extension, &reached, name, span)
                } else {
                    extension
                }
            }
            ExtensionLookup::Ambiguous(modules) => {
                self.errors.push(TypeError::AmbiguousImport {
                    name: format!("{}.{}", reached, name),
                    modules,
                    span,
                });
                return Err(None);
            }
            // Chosen by the caller, which has the operand.
            ExtensionLookup::Overloaded => return Err(Some(OperatorMiss::Missing)),
            ExtensionLookup::None | ExtensionLookup::MissingContext(_) => {
                return Err(Some(OperatorMiss::Missing))
            }
        };
        if !self.check_visibility(&extension.symbol, span)
            || !self.receiver_matches(&extension, &reached)
        {
            return Err(None);
        }
        // A consuming function moves the target out and the result is assigned back: only a
        // whole binding can be moved (no partial moves, and none out of a borrow or a list).
        if extension.mode == ReceiverMode::Consuming {
            let before = self.errors.len();
            self.check_move_source(target, target_ty);
            if self.errors.len() > before {
                if let Some(TypeError::CannotMoveOut { source, span, .. }) = self.errors.last() {
                    let (source, span) = (source.clone(), *span);
                    self.errors.pop();
                    self.errors.push(TypeError::ConsumingCompoundTarget {
                        source,
                        function: format!("{}.{}", reached, name),
                        operator: operator.as_str().to_string(),
                        span,
                    });
                }
                return Err(None);
            }
        }
        let SymbolKind::Function {
            fn_type: Type::Fn { params, ret, .. },
            param_names,
            defaults,
            type_parameters,
            vararg,
            ..
        } = &extension.symbol.kind
        else {
            return Err(None);
        };
        let (params, param_names, defaults, ret, type_parameters, vararg) = (
            params.clone(),
            param_names.clone(),
            defaults.clone(),
            (**ret).clone(),
            type_parameters.clone(),
            *vararg,
        );
        if let Some((node, is_place)) = preinferred.filter(|_| overloaded.is_none()) {
            self.preinfer(&argument.value, node, is_place);
        }
        let checked = if type_parameters.is_empty() {
            self.check_call_arguments(&params, &param_names, &defaults, vararg, args, span)
                .map(|normalized| (normalized, params.clone(), ret.clone(), Vec::new()))
        } else {
            let signature = super::arguments::GenericSignature {
                owner: format!("extension '{}.{}'", extension.receiver, name),
                type_parameters,
                params: params.clone(),
                ret: ret.clone(),
                receiver: Some((extension.receiver.clone(), reached.clone())),
            };
            self.check_generic_call_arguments(
                &signature,
                &[],
                Some(target_ty),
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
        if let Some(call) = overloaded {
            let source = super::overloads::Source::Extension {
                reached: &reached,
                name,
                operators: true,
            };
            self.finish_overloaded_call(&source, &call, &[], args, true, span);
        }
        let (normalized, params, ret, type_arguments) = match checked {
            Ok(checked) => checked,
            Err(_) => return Err(None),
        };
        let Some(Argument::Written(value_node)) = normalized.arguments.first().cloned() else {
            return Err(None);
        };
        if &ret != target_ty && ret != Type::Error {
            self.errors.push(TypeError::TypeMismatch {
                expected: target_ty.clone(),
                found: ret.clone(),
                span,
                help: Some(format!(
                    "'{}=' assigns the result of '{}.{}' to its target, so the function must return '{}'",
                    operator.as_str(),
                    extension.receiver,
                    name,
                    target_ty
                )),
            });
            return Err(None);
        }
        let this_ty = match extension.mode {
            ReceiverMode::Shared => Type::Reference {
                mutable: false,
                inner: Box::new(extension.receiver.clone()),
            },
            ReceiverMode::Mutable => Type::Reference {
                mutable: true,
                inner: Box::new(extension.receiver.clone()),
            },
            ReceiverMode::Consuming => extension.receiver.clone(),
        };
        let mut parameters = vec![(Some(super::THIS.to_string()), this_ty)];
        parameters.extend(super::arguments::parameter_list(&param_names, &params));
        let inline_parameters = extension.symbol.inline_parameters().shifted(1);
        Ok((
            value_node,
            prism_typed_tree::CompoundFunction {
                path: extension.path(name),
                mode: extension.mode,
                parameters,
                inline_parameters,
                type_arguments,
            },
        ))
    }
}

/// Whether a call of a value of type `ty` calls its `invoke` (D12): a type that is not a
/// function type after its `&`, `&mut` and `Heap<T>` layers, nor one that cannot be called at
/// all for another reason (an error, `Nothing`, a scalar or `String`, which have no `invoke`).
pub(super) fn calls_invoke(ty: &Type) -> bool {
    !matches!(
        super::ownership::peel_indirection(ty),
        Type::Fn { .. } | Type::Error | Type::Nothing
    ) && !has_builtin_operators(super::ownership::peel_indirection(ty))
}

impl TypeChecker {
    /// The call `callee(args)` of the value `node` of a type that is not a function type,
    /// through that type's `invoke` (D12): the value is the receiver, borrowed or moved by the
    /// function's mode (`is_place` and `writable` describe it), and the call's arguments are
    /// `invoke`'s. Without one, the value cannot be called (`E4004`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn invoke_value(
        &mut self,
        callee: &Expr,
        node: ExpressionId,
        is_place: bool,
        writable: bool,
        args: &[CallArg],
        expected: Option<&Type>,
        span: Span,
    ) -> ExpressionId {
        let called = self.call_operator(OperatorUse {
            operator: SpelledOperator::Invoke,
            name: "invoke",
            target: callee,
            receiver: node,
            is_place,
            writable,
            args,
            span,
            expected,
        });
        match called {
            Ok(call) => call,
            Err(miss) => {
                let ty = self.ty(node);
                let reason = match miss {
                    OperatorMiss::Missing => match self.unimported_module_help(&ty) {
                        Some(import) => format!("; {} if it declares 'invoke'", import),
                        None => String::new(),
                    },
                    OperatorMiss::Unmarked => {
                        ": its 'invoke' is not declared 'operator'".to_string()
                    }
                    OperatorMiss::Nullable => {
                        format!(": it may be null; call '{}?.invoke(...)'", callee)
                    }
                };
                self.errors.push(TypeError::CallSignatureMismatch {
                    message: format!("type '{}' cannot be called as a function{}", ty, reason),
                    span,
                });
                self.error_node(vec![node], span)
            }
        }
    }
}

impl TypeChecker {
    /// `target[indices]` on a type other than `List` and `String` (D9): a call of its `get`
    /// operator with the indices as arguments, the shared one (else the `mut` one when it is the
    /// only one). A `get` returning a borrow makes the element the place behind it,
    /// `Deref(Temporary(call))`, writable when the indexed value is and a `mut` `get` agreeing
    /// with the shared one exists, which a write then switches to
    /// ([`Self::make_accessors_mutable`]); a `get` returning a value makes the element that
    /// value. Without `get`, the target cannot be indexed (`E4002`).
    pub(super) fn infer_accessor_index(
        &mut self,
        target: &Expr,
        indexed: (ExpressionId, bool, bool),
        indices: &[Expr],
        span: Span,
    ) -> (ExpressionId, bool) {
        let (target_id, is_place, target_writable) = indexed;
        let target_ty = self.ty(target_id);
        let args: Vec<CallArg> = indices
            .iter()
            .map(|index| CallArg {
                name: None,
                value: index.clone(),
                span: index.span,
                is_trailing_lambda: false,
                is_spread: false,
            })
            .collect();
        let use_of = |name| OperatorUse {
            operator: SpelledOperator::Index,
            name,
            target,
            receiver: target_id,
            is_place,
            writable: target_writable,
            args: &args,
            span,
            expected: None,
        };
        let mutable_name = mutable_accessor_name("get");
        let (called, only_mutable) = match self.call_operator(use_of("get")) {
            Err(OperatorMiss::Missing) => (self.call_operator(use_of(&mutable_name)), true),
            other => (other, false),
        };
        let call = match called {
            Ok(call) => call,
            Err(miss) => {
                let mut children = vec![self.peel_indirection_nodes(target_id)];
                let mut index_types = Vec::new();
                for index in indices {
                    let node = self.infer_operand(index);
                    index_types.push(self.ty(node).to_string());
                    children.push(node);
                }
                let indexed = super::ownership::peel_indirection(&target_ty).clone();
                if indexed != Type::Error {
                    let parameters: Vec<String> = match &index_types[..] {
                        [only] => vec![format!("index: {}", only)],
                        many => many
                            .iter()
                            .enumerate()
                            .map(|(i, ty)| format!("index{}: {}", i + 1, ty))
                            .collect(),
                    };
                    let explain = miss == OperatorMiss::Missing;
                    self.report_missing_operator(
                        miss,
                        format!("'{}' cannot be indexed", indexed),
                        &indexed,
                        "get",
                        format!(
                            "operator fun {}.get({}): &E",
                            indexed,
                            parameters.join(", ")
                        ),
                        format!("{}?.get(...)", target),
                        span,
                    );
                    if let Some(TypeError::MissingOperatorFunction {
                        help: Some(help), ..
                    }) = self.errors.last_mut().filter(|_| explain)
                    {
                        help.push_str(
                            ", returning a borrow of the element 'E' or the element itself",
                        );
                    }
                }
                return (self.error_node(children, span), false);
            }
        };
        let Type::Reference { inner, .. } = self.ty(call) else {
            // A `get` returning a value: the element is that value, a temporary.
            return (call, false);
        };
        let element = inner.as_ref().clone();
        let temporary = self.as_place(call);
        let place = self.deref(temporary);
        if only_mutable {
            // The receiver is a mutable borrow already, checked as one.
            return (place, true);
        }
        let (mutable, needed) = self.mutable_accessor(call, &target_ty, &element);
        let writable =
            mutable.is_some() && super::ownership::contents_writable(&target_ty, target_writable);
        self.builder.accessor_places.insert(
            place,
            crate::builder::AccessorPlace {
                temporary,
                call,
                mutable,
                writable,
                needed,
            },
        );
        (place, writable)
    }

    /// The `mut` `get` the shared accessor call `call` on a value of type `target_ty` switches
    /// to, if the indexed type has one taking the same parameters and returning `&mut element`;
    /// and the declaration a write needs otherwise.
    fn mutable_accessor(
        &mut self,
        call: ExpressionId,
        target_ty: &Type,
        element: &Type,
    ) -> (Option<crate::builder::MutableAccessor>, String) {
        let ExpressionKind::Call(shared) = self.builder.kind(call).clone() else {
            return (None, String::new());
        };
        let declared: Vec<String> = shared
            .parameters
            .iter()
            .skip(1)
            .map(|(name, ty)| format!("{}: {}", name.clone().unwrap_or_default(), ty))
            .collect();
        let mut layers = Vec::new();
        let (lookup, reached) = self.find_extension_through_indirection(
            target_ty.clone(),
            &mutable_accessor_name("get"),
            &mut layers,
        );
        let declaration = format!(
            "operator mut fun {}.get({}): &mut {}",
            reached,
            declared.join(", "),
            element
        );
        let needed = format!("declare '{}' to change the element", declaration);
        let extension = match lookup {
            ExtensionLookup::Found { extension, .. } => extension,
            // The `mut` accessor of the same indices as the shared one called.
            ExtensionLookup::Overloaded => {
                let indices: Vec<Type> = shared
                    .parameters
                    .iter()
                    .skip(1)
                    .map(|(_, ty)| ty.clone())
                    .collect();
                match self.overload_with_parameters(
                    &reached,
                    &mutable_accessor_name("get"),
                    &indices,
                ) {
                    Some(extension) => Box::new(extension),
                    None => return (None, needed),
                }
            }
            _ => return (None, needed),
        };
        if !extension.is_operator {
            return (None, needed);
        }
        let SymbolKind::Function {
            fn_type: Type::Fn { params, ret, .. },
            param_names,
            type_parameters,
            ..
        } = &extension.symbol.kind
        else {
            return (None, needed);
        };
        let type_arguments = if type_parameters.is_empty() {
            Vec::new()
        } else {
            let mut unknowns = crate::inference::Unknowns::new(type_parameters.len());
            unknowns.match_exact(&extension.receiver, &reached);
            unknowns.partial()
        };
        let result = ret.substitute(&type_arguments);
        let agrees = matches!(&result, Type::Reference { mutable: true, inner } if inner.as_ref() == element)
            && params.len() + 1 == shared.parameters.len()
            && params.iter().zip(shared.parameters.iter().skip(1)).all(
                |(mutable, (_, declared))| {
                    mutable.substitute(&type_arguments)
                        == declared.substitute(&shared.type_arguments)
                },
            );
        if !agrees {
            // A `mut` `get` of another file may disagree with the shared one (D9).
            let help = format!(
                "the 'mut' 'get' of '{}' disagrees with its shared 'get': declare it as '{}'",
                reached, declaration
            );
            return (None, help);
        }
        let mut parameters = vec![(
            Some(super::THIS.to_string()),
            Type::Reference {
                mutable: true,
                inner: Box::new(extension.receiver.clone()),
            },
        )];
        parameters.extend(super::arguments::parameter_list(param_names, params));
        (
            Some(crate::builder::MutableAccessor {
                path: extension.path("get"),
                parameters,
                type_arguments,
                result,
            }),
            needed,
        )
    }

    /// Switches every accessor place the place `id` is reached through to its `mut` `get`
    /// (D9), for a write, a mutable borrow or a `mut fun` receiver: the call's callee, its
    /// receiver borrow (now mutable) and the types of the call and its temporary. The
    /// indexed value's own place is made mutable in turn.
    pub(super) fn make_accessors_mutable(&mut self, mut id: ExpressionId) {
        // Below a `var` field, which is a mutable place whatever its path, an accessor switches
        // only where the indexed value is a mutable place, so that a write through a `&mut`
        // stays exclusive; elsewhere the shared `get` serves it (D1 of
        // `mutable-fields-through-references`).
        let mut optional = false;
        loop {
            match self.builder.kind(id).clone() {
                ExpressionKind::Field { base, index, .. } => {
                    optional |= self.is_var_field(base, index);
                    id = base
                }
                ExpressionKind::NonNullPayload { nullable } => id = nullable,
                ExpressionKind::SmartCast { place } => id = place,
                ExpressionKind::Deref { .. } => {
                    if optional
                        && !self
                            .builder
                            .accessor_places
                            .get(&id)
                            .is_some_and(|place| place.writable)
                    {
                        return;
                    }
                    let Some(place) = self.builder.accessor_places.remove(&id) else {
                        return;
                    };
                    let Some(mutable) = place.mutable else {
                        return;
                    };
                    let ExpressionKind::Call(mut call) = self.builder.kind(place.call).clone()
                    else {
                        return;
                    };
                    let Some(Argument::Written(receiver)) = call.arguments.first().cloned() else {
                        return;
                    };
                    call.callee = Callee::Function(mutable.path);
                    call.parameters = mutable.parameters;
                    call.type_arguments = mutable.type_arguments;
                    self.builder.expression_mut(place.call).kind = ExpressionKind::Call(call);
                    self.builder.expression_mut(place.call).ty = mutable.result.clone();
                    self.builder.expression_mut(place.temporary).ty = mutable.result;
                    let ExpressionKind::Borrow {
                        origin,
                        place: borrowed,
                        ..
                    } = self.builder.kind(receiver).clone()
                    else {
                        return;
                    };
                    let referent = self.ty(borrowed);
                    let expression = self.builder.expression_mut(receiver);
                    expression.kind = ExpressionKind::Borrow {
                        mutable: true,
                        origin,
                        place: borrowed,
                    };
                    expression.ty = Type::Reference {
                        mutable: true,
                        inner: Box::new(referent),
                    };
                    id = borrowed;
                }
                _ => return,
            }
        }
    }

    /// The help of a write to the place `id` that is not writable because an accessor place it
    /// is reached through has no `mut` `get`: the declaration to add.
    pub(super) fn accessor_write_help(&self, mut id: ExpressionId) -> Option<String> {
        loop {
            match self.builder.kind(id) {
                ExpressionKind::Field { base, index, .. } => {
                    if self.is_var_field(*base, *index) {
                        return None;
                    }
                    id = *base
                }
                ExpressionKind::NonNullPayload { nullable } => id = *nullable,
                ExpressionKind::SmartCast { place } => id = *place,
                ExpressionKind::Deref { .. } => {
                    let place = self.builder.accessor_places.get(&id)?;
                    if place.mutable.is_none() {
                        return Some(place.needed.clone());
                    }
                    let ExpressionKind::Call(call) = self.builder.kind(place.call) else {
                        return None;
                    };
                    let Some(Argument::Written(receiver)) = call.arguments.first() else {
                        return None;
                    };
                    let ExpressionKind::Borrow { place, .. } = self.builder.kind(*receiver) else {
                        return None;
                    };
                    id = *place;
                }
                _ => return None,
            }
        }
    }

    /// Whether field `index` of the struct value `base` is a `var` field.
    pub(super) fn is_var_field(&self, base: ExpressionId, index: usize) -> bool {
        let Type::Struct { id, .. } = self.ty(base) else {
            return false;
        };
        self.types
            .struct_fields(&id)
            .and_then(|fields| fields.get(index))
            .is_some_and(|(_, is_var, _)| *is_var)
    }

    /// Adds the help of [`Self::accessor_write_help`] to the last error when it is an
    /// `E4003` without help, about writing the place `id`.
    pub(super) fn explain_accessor_write(&mut self, id: ExpressionId) {
        let Some(fix) = self.accessor_write_help(id) else {
            return;
        };
        if let Some(TypeError::ImmutabilityViolation { help, .. }) = self.errors.last_mut() {
            *help = Some(fix);
        }
    }
}

impl TypeChecker {
    /// Infers the target of an index expression as `infer_index` does: a place read in place,
    /// or a consumed temporary; with whether it is a place and may be written.
    pub(super) fn infer_index_target(&mut self, target: &Expr) -> (ExpressionId, bool, bool) {
        if let Some(inferred) = self
            .preinferred_places
            .remove(&(target as *const Expr as usize))
        {
            return inferred;
        }
        let is_place = self.is_place(target);
        let (id, writable) = if is_place {
            self.infer_place(target)
        } else {
            (self.with_consuming(true, |c| c.infer_expr(target)), true)
        };
        (id, is_place, writable)
    }

    /// `indexed[indices] = value`, or `indexed[indices] op= value` with `compound`, through the
    /// indexed type's `set` operator when it has one (D10): a call statement of `set` with the
    /// indices and the value, or for a compound assignment a block evaluating each index once
    /// into a local, then calling `set` with `get`'s element combined with the value. Returns
    /// `None`, leaving the target inferred for the assignment's own checks, when the type has
    /// no `set`.
    pub(super) fn check_indexed_set(
        &mut self,
        indexed: &Expr,
        indices: &[Expr],
        compound: Option<BinaryOp>,
        value: &Expr,
        span: Span,
    ) -> Option<prism_typed_tree::StatementId> {
        let (receiver, is_place, writable) = self.infer_index_target(indexed);
        let receiver_ty = self.ty(receiver);
        let has_set = !matches!(
            super::ownership::peel_indirection(&receiver_ty),
            Type::String | Type::Error
        ) && {
            let mut layers = Vec::new();
            !matches!(
                self.find_extension_through_indirection(receiver_ty.clone(), "set", &mut layers)
                    .0,
                ExtensionLookup::None | ExtensionLookup::MissingContext(_)
            )
        };
        if !has_set {
            self.preinferred_places.insert(
                indexed as *const Expr as usize,
                (receiver, is_place, writable),
            );
            return None;
        }
        let as_argument = |value: Expr| CallArg {
            name: None,
            span: value.span,
            value,
            is_trailing_lambda: false,
            is_spread: false,
        };
        // The value is `set`'s last parameter. After a vararg of indices it is passed by that
        // parameter's name, since every further positional argument would be an index (D3 of
        // `vararg`).
        let value_name = self.set_value_after_vararg(&receiver_ty);
        let as_value = |value: Expr| CallArg {
            name: value_name.clone(),
            ..as_argument(value)
        };
        let Some(operator) = compound else {
            let mut args: Vec<CallArg> = indices.iter().cloned().map(as_argument).collect();
            args.push(as_value(value.clone()));
            let call = self.call_set(indexed, (receiver, is_place, writable), &args, span);
            let kind = prism_typed_tree::StatementKind::Expression { value: call };
            return Some(self.builder.add_statement(kind, span));
        };
        let peeled_ty = super::ownership::peel_indirection(&receiver_ty);
        let is_shared = peeled_ty.is_shared_value();
        // A single-owner receiver (a struct with `mut fun set`) is read twice, by `get` and
        // `set`, and cannot be moved into a `val` local: only a variable or a field path reads
        // the same value twice.
        if !is_shared && !is_variable_path(indexed) {
            self.errors.push(TypeError::ImmutabilityViolation {
                message: format!(
                    "cannot assign through '{}' with '{}=': the value indexed is computed, not a variable or a field",
                    indexed,
                    operator.as_str()
                ),
                span,
                help: Some("hold it in a 'var' first".to_string()),
            });
            let mut children = vec![receiver];
            for index in indices {
                children.push(self.infer_operand(index));
            }
            children.push(self.infer_operand(value));
            let error = self.error_node(children, span);
            let kind = prism_typed_tree::StatementKind::Expression { value: error };
            return Some(self.builder.add_statement(kind, span));
        }
        // The receiver (when shared and not already a stable immutable local) and each index are
        // evaluated once left-to-right into locals passed to `get` and `set`.
        self.env.enter_scope();
        let mut statements = Vec::new();
        let (target_expr, set_receiver) =
            if is_shared && !self.is_stable_local_receiver(indexed, receiver, indices) {
                let bound = self.bind_shared_receiver(receiver, indexed.span, &mut statements);
                let set_receiver = self.infer_index_target(&bound);
                (bound, set_receiver)
            } else {
                (indexed.clone(), (receiver, is_place, writable))
            };
        let mut names = Vec::new();
        for index in indices {
            self.synthesized_names += 1;
            let name = format!("index#{}", self.synthesized_names);
            let local = prism_ast::statement::Statement::new(
                prism_ast::statement::StatementKind::Local {
                    is_var: false,
                    name: name.clone(),
                    ty: None,
                    initializer: index.clone(),
                    delegate: None,
                },
                index.span,
            );
            statements.push(self.check_statement(&local));
            names.push(Expr::new(ExprKind::Ident(name), index.span));
        }
        // An index passed by value to both functions must be `Copy` or a shared value.
        for (index, name) in indices.iter().zip(&names) {
            let ExprKind::Ident(local) = &name.kind else {
                continue;
            };
            let ty = match self.env.lookup(local).map(|symbol| &symbol.kind) {
                Some(SymbolKind::Variable { ty, .. }) => ty.clone(),
                _ => continue,
            };
            if ty != Type::Error
                && !self.is_copy(&ty)
                && !ty.is_shared_value()
                && !self.set_index_is_borrowed(&receiver_ty)
            {
                self.errors.push(TypeError::CannotMoveOut {
                    source: format!(
                        "the index '{}', which '{}=' passes to both 'get' and 'set'",
                        index,
                        operator.as_str()
                    ),
                    ty,
                    borrow: None,
                    clone: None,
                    destructure: None,
                    unbox: None,
                    remove: None,
                    captured: false,
                    span: index.span,
                });
            }
        }
        let element = Expr::new(
            ExprKind::Index {
                target: Box::new(target_expr.clone()),
                indices: names.clone(),
            },
            span,
        );
        let combined = Expr::new(
            ExprKind::Binary {
                op: operator,
                left: Box::new(element),
                right: Box::new(value.clone()),
            },
            span,
        );
        let mut args: Vec<CallArg> = names.into_iter().map(as_argument).collect();
        args.push(as_value(combined));
        let call = self.call_set(indexed, set_receiver, &args, span);
        self.env.exit_scope();
        let kind = ExpressionKind::Block {
            statements,
            tail: Some(call),
            close_brace: span,
        };
        let ty = self.ty(call);
        let block = self.add(kind, ty, span);
        let kind = prism_typed_tree::StatementKind::Expression { value: block };
        Some(self.builder.add_statement(kind, span))
    }

    /// The name of the value parameter of the `set` of `receiver_ty` when its indices end with
    /// a vararg, which positional arguments would fill; `None` otherwise.
    fn set_value_after_vararg(&self, receiver_ty: &Type) -> Option<String> {
        let mut layers = Vec::new();
        let ExtensionLookup::Found { extension, .. } = self
            .find_extension_through_indirection(receiver_ty.clone(), "set", &mut layers)
            .0
        else {
            return None;
        };
        let SymbolKind::Function {
            param_names,
            vararg: Some(vararg),
            ..
        } = &extension.symbol.kind
        else {
            return None;
        };
        (vararg + 1 < param_names.len())
            .then(|| param_names.last().cloned())
            .flatten()
    }

    /// Whether every index parameter of the `set` of `receiver_ty` is a borrow, so an index
    /// local is lent rather than moved.
    fn set_index_is_borrowed(&self, receiver_ty: &Type) -> bool {
        let mut layers = Vec::new();
        let ExtensionLookup::Found { extension, .. } = self
            .find_extension_through_indirection(receiver_ty.clone(), "set", &mut layers)
            .0
        else {
            return false;
        };
        let SymbolKind::Function {
            fn_type: Type::Fn { params, .. },
            ..
        } = &extension.symbol.kind
        else {
            return false;
        };
        params
            .split_last()
            .is_some_and(|(_, indices)| indices.iter().all(|p| matches!(p, Type::Reference { .. })))
    }

    /// A call of the `set` operator of the indexed value `receiver` with `args`, marked as an
    /// indexed assignment; a missing or unmarked `set` is `E4002`.
    fn call_set(
        &mut self,
        indexed: &Expr,
        receiver: (ExpressionId, bool, bool),
        args: &[CallArg],
        span: Span,
    ) -> ExpressionId {
        let (node, is_place, writable) = receiver;
        let called = self.call_operator(OperatorUse {
            operator: SpelledOperator::IndexAssign,
            name: "set",
            target: indexed,
            receiver: node,
            is_place,
            writable,
            args,
            span,
            expected: None,
        });
        match called {
            Ok(call) => call,
            Err(miss) => {
                let ty = super::ownership::peel_indirection(&self.ty(node)).clone();
                self.report_missing_operator(
                    miss,
                    format!("'{}' cannot be assigned by index", ty),
                    &ty,
                    "set",
                    format!("operator mut fun {}.set(...)", ty),
                    format!("{}?.set(...)", indexed),
                    span,
                );
                self.give_up_call(node, args, span)
            }
        }
    }
    /// Whether `expr` is a pure index expression that cannot mutate a `&mut` reference binding.
    pub(super) fn is_pure_index_expr(expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Ident(_) | ExprKind::Literal(_) => true,
            ExprKind::Unary { op, expr } if !matches!(op, UnaryOp::BorrowMut | UnaryOp::Deref) => {
                Self::is_pure_index_expr(expr)
            }
            ExprKind::Binary { left, right, .. } => {
                Self::is_pure_index_expr(left) && Self::is_pure_index_expr(right)
            }
            _ => false,
        }
    }

    /// Whether `receiver` (already inferred for `indexed`) is an immutable local/parameter whose
    /// value cannot change while `indices` are evaluated.
    pub(super) fn is_stable_local_receiver(
        &self,
        indexed: &Expr,
        receiver: ExpressionId,
        indices: &[Expr],
    ) -> bool {
        if !matches!(self.builder.kind(receiver), ExpressionKind::Local(_)) {
            return false;
        }
        let Some(name) = super::names::binding_name(indexed) else {
            return false;
        };
        let Some(symbol) = self.env.lookup(name) else {
            return false;
        };
        let SymbolKind::Variable {
            mutability: Mutability::Val,
            ty,
            ..
        } = &symbol.kind
        else {
            return false;
        };
        if matches!(ty, Type::Reference { mutable: true, .. }) {
            return indices.iter().all(Self::is_pure_index_expr);
        }
        true
    }

    /// Whether `expr` names a local/parameter binding that needs no `receiver#N` binding before
    /// `indices` are evaluated: either a non-shared local (a single-owner struct, which must not
    /// be mutably borrowed across `indices`) or an immutable shared local/parameter (never a
    /// `var`, top-level `val`, narrowed nullable, or implicit `this` member).
    pub(super) fn is_stable_local_expr(&self, expr: &Expr, indices: &[Expr]) -> bool {
        if !matches!(expr.kind, ExprKind::Ident(_)) || self.implicit_this_field(expr).is_some() {
            return false;
        }
        let Some(name) = super::names::binding_name(expr) else {
            return false;
        };
        let Some(symbol) = self.env.lookup(name) else {
            return false;
        };
        let SymbolKind::Variable {
            mutability,
            ty,
            local: Some(_),
            ..
        } = &symbol.kind
        else {
            return false;
        };
        if matches!(ty, Type::Nullable(_)) {
            return false;
        }
        if !super::ownership::peel_indirection(ty).is_shared_value() {
            return true;
        }
        if *mutability != Mutability::Val {
            return false;
        }
        if matches!(ty, Type::Reference { mutable: true, .. }) {
            return indices.iter().all(Self::is_pure_index_expr);
        }
        true
    }

    /// Binds an already-inferred shared `receiver` into a fresh `val receiver#N` local in the
    /// current scope and pushes its `Let` statement onto `statements`.
    pub(super) fn bind_shared_receiver(
        &mut self,
        receiver: ExpressionId,
        span: Span,
        statements: &mut Vec<StatementId>,
    ) -> Expr {
        let peeled = self.peel_indirection_nodes(receiver);
        let bound_ty = self.ty(peeled);
        let initializer = self.consume(peeled);
        self.synthesized_names += 1;
        let name = format!("receiver#{}", self.synthesized_names);
        let sym = self.bind_local(&name, bound_ty, Mutability::Val, LocalKind::Let, span);
        let local = Self::local_of(&sym).expect("a bound local");
        self.define_local(sym);
        statements.push(self.builder.add_statement(
            prism_typed_tree::StatementKind::Let { local, initializer },
            span,
        ));
        Expr::new(ExprKind::Ident(name), span)
    }

    /// Binds an already-inferred single-owner place `receiver` by reference into a fresh
    /// `val receiver#N: &(mut) T` local so it is evaluated once before index expressions.
    pub(super) fn bind_borrowed_receiver(
        &mut self,
        receiver: ExpressionId,
        mutable: bool,
        span: Span,
        statements: &mut Vec<StatementId>,
    ) -> Expr {
        let peeled = self.peel_indirection_nodes(receiver);
        let place = self.as_place(peeled);
        let inner_ty = self.ty(place);
        let ref_ty = Type::Reference {
            mutable,
            inner: Box::new(inner_ty),
        };
        let borrow = self.add(
            ExpressionKind::Borrow {
                mutable,
                place,
                origin: BorrowOrigin::Written,
            },
            ref_ty.clone(),
            span,
        );
        self.synthesized_names += 1;
        let name = format!("receiver#{}", self.synthesized_names);
        let sym = self.bind_local(&name, ref_ty, Mutability::Val, LocalKind::Let, span);
        let local = Self::local_of(&sym).expect("a bound local");
        self.define_local(sym);
        statements.push(self.builder.add_statement(
            prism_typed_tree::StatementKind::Let {
                local,
                initializer: borrow,
            },
            span,
        ));
        Expr::new(ExprKind::Ident(name), span)
    }
}

/// Whether `expr` is a variable or a field path over one, which reads the same value each time.
pub(super) fn is_variable_path(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Ident(_) | ExprKind::This => true,
        ExprKind::MemberAccess {
            target,
            is_safe_nav: false,
            ..
        } => is_variable_path(target),
        _ => false,
    }
}

impl TypeChecker {
    /// The `operator` extension `name` (a table name) of `ty` or of what it reaches through its
    /// `&`, `&mut` and `Heap<T>` layers, with its own inferred type refreshed, and the type it
    /// was found on; or why there is none.
    fn operator_extension(
        &mut self,
        ty: &Type,
        name: &str,
        span: Span,
    ) -> Result<(Box<super::extensions::Extension>, Type), OperatorMiss> {
        let mut layers = Vec::new();
        let (lookup, reached) =
            self.find_extension_through_indirection(ty.clone(), name, &mut layers);
        match lookup {
            ExtensionLookup::Found { extension, .. } if !extension.is_operator => {
                Err(OperatorMiss::Unmarked)
            }
            ExtensionLookup::Found { extension, own } => {
                let extension = if own {
                    self.inferred_own_extension(extension, &reached, name, span)
                } else {
                    extension
                };
                Ok((extension, reached))
            }
            _ => Err(OperatorMiss::Missing),
        }
    }

    /// The protocol call of the extension `extension` found on `reached`: its path, parameters
    /// (`this` borrowed by its mode first), type arguments solved from the receiver, and its
    /// result.
    fn protocol_call(
        &self,
        extension: &super::extensions::Extension,
        name: &str,
        reached: &Type,
    ) -> Option<(prism_typed_tree::ProtocolCall, Type)> {
        let SymbolKind::Function {
            fn_type: Type::Fn { params, ret, .. },
            param_names,
            type_parameters,
            ..
        } = &extension.symbol.kind
        else {
            return None;
        };
        let type_arguments = if type_parameters.is_empty() {
            Vec::new()
        } else {
            let mut unknowns = crate::inference::Unknowns::new(type_parameters.len());
            unknowns.match_exact(&extension.receiver, reached);
            unknowns.partial()
        };
        let this_ty = Type::Reference {
            mutable: extension.mode == ReceiverMode::Mutable,
            inner: Box::new(extension.receiver.clone()),
        };
        let mut parameters = vec![(Some(super::THIS.to_string()), this_ty)];
        parameters.extend(super::arguments::parameter_list(param_names, params));
        let result = ret.substitute(&type_arguments);
        Some((
            prism_typed_tree::ProtocolCall {
                path: extension.path(name),
                parameters,
                type_arguments,
            },
            result,
        ))
    }

    /// The iteration of a `for` loop over `peeled`, an iterable of a type other than `Range`
    /// and `List` read in place (`iterable_ty` before its layers were peeled), through the
    /// cursor protocol (D11): its `iterator`, `hasNext` and `next` operators (the `mut` `next`
    /// for a `&mut` iterable), whose cursor types must agree. The iterable is borrowed for the
    /// loop. A missing or mismatched part is `E4002`, a `&mut` iterable without a `mut` `next`
    /// `E4003`. Returns `None` when the type has no `iterator`, which the caller reports.
    pub(super) fn cursor_iteration(
        &mut self,
        iterable: &Expr,
        peeled: ExpressionId,
        iterable_ty: &Type,
    ) -> Option<(ExpressionId, prism_typed_tree::ForIteration, Type)> {
        let collection = self.ty(peeled);
        let span = iterable.span;
        let (iterator, reached) = match self.operator_extension(&collection, "iterator", span) {
            Ok(found) => found,
            Err(OperatorMiss::Unmarked) => {
                self.report_missing_operator(
                    OperatorMiss::Unmarked,
                    format!("'{}' cannot be iterated by a 'for' loop", collection),
                    &collection,
                    "iterator",
                    String::new(),
                    String::new(),
                    span,
                );
                return Some((
                    self.wrap_error(peeled),
                    prism_typed_tree::ForIteration::Range,
                    Type::Error,
                ));
            }
            Err(_) => return None,
        };
        let mut mutable = matches!(iterable_ty, Type::Reference { mutable: true, .. })
            && super::ownership::contents_writable(iterable_ty, false);
        // A `&mut` value iterates shared when the type has no `mut` `next`, unless the loop
        // asks for mutable iteration with a written `&mut`.
        let written_mutable = matches!(
            iterable.kind,
            ExprKind::Unary {
                op: UnaryOp::BorrowMut,
                ..
            }
        );
        if mutable
            && !written_mutable
            && self
                .operator_extension(&collection, &mutable_accessor_name("next"), span)
                .is_err()
        {
            mutable = false;
        }
        let (iterator_call, cursor) = self.protocol_call(&iterator, "iterator", &reached)?;
        let cursor_ref = |mutable: bool| Type::Reference {
            mutable,
            inner: Box::new(cursor.clone()),
        };
        let has_next = self.operator_extension(&collection, "hasNext", span).ok();
        let next_name = if mutable {
            mutable_accessor_name("next")
        } else {
            "next".to_string()
        };
        let next = self.operator_extension(&collection, &next_name, span).ok();
        let has_next = has_next
            .and_then(|(extension, reached)| self.protocol_call(&extension, "hasNext", &reached));
        let next =
            next.and_then(|(extension, reached)| self.protocol_call(&extension, "next", &reached));
        let next_text = |element: &Option<Type>| {
            format!(
                "operator {}fun {}.next(cursor: &mut {}){}",
                if mutable { "mut " } else { "" },
                collection,
                cursor,
                element
                    .as_ref()
                    .map_or(String::new(), |element| format!(": {}", element))
            )
        };
        let has_next_agrees = has_next
            .as_ref()
            .is_some_and(|(call, _)| call.parameter_type(1) == Some(cursor_ref(false)));
        let next_agrees = next
            .as_ref()
            .is_some_and(|(call, _)| call.parameter_type(1) == Some(cursor_ref(true)));
        if mutable && next.is_none() {
            self.errors.push(TypeError::ImmutabilityViolation {
                message: format!(
                    "cannot iterate '{}' mutably: '{}' has no mutable 'next' operator",
                    iterable, collection
                ),
                span,
                help: Some(format!(
                    "declare '{}' to iterate it with 'for (x in &mut ...)'",
                    next_text(&Some(Type::Reference {
                        mutable: true,
                        inner: Box::new(Type::Opaque("E".to_string())),
                    }))
                )),
            });
            return Some((
                self.wrap_error(peeled),
                prism_typed_tree::ForIteration::Range,
                Type::Error,
            ));
        }
        if !has_next_agrees || !next_agrees {
            let mut needs = Vec::new();
            if !has_next_agrees {
                needs.push(format!(
                    "'operator fun {}.hasNext(cursor: &{}): Boolean'",
                    collection, cursor
                ));
            }
            if !next_agrees {
                needs.push(format!("'{}'", next_text(&None)));
            }
            self.errors.push(TypeError::MissingOperatorFunction {
                message: format!(
                    "iterating a '{}' needs {}, for the cursor '{}' its 'iterator' returns",
                    collection,
                    needs.join(" and "),
                    cursor
                ),
                receiver: collection.clone(),
                function: if has_next_agrees { "next" } else { "hasNext" }.to_string(),
                help: Some(
                    "a 'for' loop calls 'iterator()' once, then 'hasNext(&cursor)' before each iteration and 'next(&mut cursor)' for each element".to_string(),
                ),
                span,
                import_suggestions: Vec::new(),
            });
            return Some((
                self.wrap_error(peeled),
                prism_typed_tree::ForIteration::Range,
                Type::Error,
            ));
        }
        let (has_next_call, _) = has_next?;
        let (next_call, element) = next?;
        let borrow = self.borrow(mutable, BorrowOrigin::Iteration, peeled);
        let protocol = prism_typed_tree::CursorProtocol {
            iterator: iterator_call,
            has_next: has_next_call,
            next: next_call,
            cursor,
            element: element.clone(),
            mutable,
        };
        Some((
            borrow,
            prism_typed_tree::ForIteration::Cursor(Box::new(protocol)),
            element,
        ))
    }
}
