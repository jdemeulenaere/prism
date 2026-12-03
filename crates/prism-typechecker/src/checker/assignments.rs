//! Assignments: the target of an assignment as a place that may be written (`E4003`),
//! compound assignments (`compound-assignment`), and increments and decrements.

use super::expressions::{arithmetic_result, binary_operator, type_parameter_operator_help};
use super::extensions::ExtensionLookup;
use super::names::binding_name;
use super::ownership::{peel_indirection, Coercion, Site};
use super::{operators, Origin, TypeChecker, THIS};
use crate::error::TypeError;
use crate::scope::{Mutability, SymbolKind};
use crate::types::Type;
use prism_ast::expr::{BinaryOp, Expr, ExprKind, Literal, UnaryOp};
use prism_ast::Span;
use prism_typed_tree::{
    Argument, BuiltinFunction, Call, Callee, ExpressionId, ExpressionKind, StatementId,
    StatementKind as TreeStatementKind,
};

impl TypeChecker {
    // Also ownership: `*reference` targets, written through references and boxes.
    /// Types the target of an assignment or a compound assignment, reporting a target that cannot
    /// be written (`E4003`) except a `val` binding, which the caller reports. Returns the target's
    /// place (an error node when it is not one), its type, and whether it is writable: a `var`
    /// binding, a writable field or a write through `&mut`. Implicit `this` fields are resolved
    /// by the caller.
    fn assignment_target(
        &mut self,
        target: &Expr,
        compound: bool,
        span: Span,
    ) -> (ExpressionId, Type, bool) {
        if self.reject_guard_mutation(target, span) {
            return (self.error_node(Vec::new(), target.span), Type::Error, false);
        }
        let (target_id, target_ty, is_mutable) = match (&target.kind, binding_name(target)) {
            (ExprKind::This, _) if self.env.lookup(THIS).is_none() => {
                self.errors
                    .push(TypeError::ThisOutsideExtension { span: target.span });
                (self.error_node(Vec::new(), target.span), Type::Error, false)
            }
            (_, Some(name)) => match self.env.resolve(name, target.span) {
                Ok(sym) => {
                    let sym = sym.clone();
                    match &sym.kind {
                        SymbolKind::Variable {
                            ty,
                            mutability,
                            local: Some(local),
                            is_weak: true,
                            ..
                        } if !compound => {
                            self.builder.use_local(*local, target.span);
                            let node =
                                self.add(ExpressionKind::Local(*local), ty.clone(), target.span);
                            (node, ty.clone(), *mutability == Mutability::Var)
                        }
                        SymbolKind::Variable { ty, mutability, .. } => {
                            let node = self.symbol_node(&sym, name, target.span);
                            (node, ty.clone(), *mutability == Mutability::Var)
                        }
                        _ => {
                            self.errors.push(TypeError::ImmutabilityViolation {
                                message: format!("cannot assign to non-variable '{}'", name),
                                span,
                                help: None,
                            });
                            (self.error_node(Vec::new(), target.span), Type::Error, false)
                        }
                    }
                }
                Err(err) => {
                    // A bare name written in an extension body may be a hidden field of the
                    // receiver (D3 of `field-visibility`).
                    let error = self.hidden_receiver_field(name, target.span).unwrap_or(err);
                    self.errors.push(error);
                    (self.error_node(Vec::new(), target.span), Type::Error, false)
                }
            },
            (
                ExprKind::MemberAccess {
                    target: base,
                    member,
                    is_safe_nav: false,
                },
                _,
            ) => {
                let (field_id, base_ty, is_var) =
                    match self.type_name_member(base, member, target.span) {
                        Some((node, is_var)) => (node, self.ty(node), is_var),
                        None => {
                            // A base inferred while looking for a setter is taken (D4 of
                            // `writable-extension-properties`).
                            let base_id = match self
                                .preinferred_places
                                .remove(&(base.as_ref() as *const Expr as usize))
                            {
                                Some((base_id, _, _)) => base_id,
                                None => self.infer_place(base).0,
                            };
                            // A property of another type known of a narrowed path (D10 of
                            // `class-constructors-and-overloads`).
                            let base_ty = match self.read_as_type_with_member(base_id, member) {
                                Some(retyped) => retyped,
                                None => self.ty(base_id),
                            };
                            // A property the class inherits is written through the supertype
                            // that declares it, with the arguments the receiver gives it (D6
                            // of `generic-classes`).
                            // A property of a class whose file is not imported is `E4014`
                            // (owner's decision 6 of `kotlin-collections`).
                            let base_id =
                                match self.receiver_through_imports(base_id, member, target.span) {
                                    Ok(Some(upcast)) => upcast,
                                    Ok(None) => base_id,
                                    Err(()) => self.error_node(vec![base_id], target.span),
                                };
                            let base_id = self
                                .receiver_for_inherited(base_id, member)
                                .unwrap_or(base_id);
                            // A property of an object is written where it is stored (D11 and
                            // D13 of `classes`).
                            if let Some(written) = self.class_assignment_target(
                                base,
                                base_id,
                                member,
                                compound,
                                span,
                                target.span,
                            ) {
                                return written;
                            }
                            let (field_id, is_var) =
                                self.build_member_access(base_id, member, false, target.span);
                            (field_id, base_ty, is_var)
                        }
                    };
                let field_ty = self.ty(field_id);
                match is_var {
                    // A property is read by a call of its getter, and has no setter (D6 of
                    // `core-library-in-prism`); so is a built-in one, such as `length`.
                    Some(false)
                        if matches!(self.builder.kind(field_id), ExpressionKind::Call(_)) =>
                    {
                        self.errors.push(TypeError::ImmutabilityViolation {
                            message: format!(
                                "cannot assign to the property '{}': it has no setter",
                                member
                            ),
                            span,
                            help: Some(
                                "its getter computes its value; to assign it, declare it 'var' with a setter after the getter, 'set(value) { ... }'"
                                    .to_string(),
                            ),
                        });
                        // The value is checked as a setter would take it: a `T` for a property
                        // of type `&T` (D2 of `writable-extension-properties`).
                        let value_ty = match field_ty {
                            Type::Reference {
                                mutable: false,
                                inner,
                            } => *inner,
                            other => other,
                        };
                        (field_id, value_ty, false)
                    }
                    Some(false) if field_ty != Type::Error => {
                        self.errors.push(TypeError::ImmutabilityViolation {
                            message: format!(
                                "cannot assign to immutable 'val' struct field '{}'",
                                member
                            ),
                            span,
                            help: None,
                        });
                        (field_id, field_ty, false)
                    }
                    Some(false) => (field_id, Type::Error, false),
                    // A `var` field is writable through any path (D1 of
                    // `mutable-fields-through-references`).
                    Some(true) => (field_id, field_ty, true),
                    None => {
                        if field_ty != Type::Error {
                            self.errors.push(TypeError::UnknownField {
                                target_type: base_ty.clone(),
                                field_name: member.clone(),
                                span,
                                help: None,
                                import_suggestions: Vec::new(),
                            });
                        }
                        (
                            self.error_node(vec![field_id], target.span),
                            Type::Error,
                            false,
                        )
                    }
                }
            }
            (
                ExprKind::Unary {
                    op: UnaryOp::Deref,
                    expr: reference,
                },
                _,
            ) => {
                let (node, referent, _) = self.write_through(reference, span);
                (node, referent, true)
            }
            (ExprKind::Index { .. }, _) => {
                let (node, writable) = self.with_origin(Origin::Value, |c| c.infer_place(target));
                // An element through a `get` returning a borrow (D9 of `operator-conventions`).
                if matches!(self.builder.kind(node), ExpressionKind::Deref { .. }) {
                    let element_ty = self.ty(node);
                    if !writable {
                        self.errors.push(TypeError::ImmutabilityViolation {
                            message: format!(
                                "cannot assign to '{}': the element is not a mutable place",
                                target
                            ),
                            span,
                            help: None,
                        });
                        self.explain_accessor_write(node);
                    }
                    return (node, element_ty, writable);
                }
                if self.ty(node) != Type::Error {
                    // An element read through a generic interface is the call's word unboxed
                    // (`List.get` of a `List<Int>`): the call names the indexed type.
                    let read = match self.builder.kind(node) {
                        ExpressionKind::Coerce { value, .. } => *value,
                        _ => node,
                    };
                    let help = if matches!(self.builder.kind(read), ExpressionKind::Call(_))
                        && !matches!(
                            self.builder.kind(read),
                            ExpressionKind::Call(Call {
                                callee: Callee::Builtin(BuiltinFunction::StringCharacter),
                                ..
                            })
                        ) {
                        // The receiver, the call's first argument, names the indexed type.
                        let indexed = match self.builder.kind(read) {
                            ExpressionKind::Call(call) => match call.arguments.first() {
                                Some(Argument::Written(receiver)) => {
                                    Some(peel_indirection(&self.ty(*receiver)).clone())
                                }
                                _ => None,
                            },
                            _ => None,
                        };
                        match indexed {
                            // A read-only collection (D11 of `kotlin-collections`).
                            Some(collection) if self.is_collection(&collection) => format!(
                                "a '{}' is read-only: declare it a 'MutableList', built with 'mutableListOf()', to write its elements",
                                collection
                            ),
                            indexed => format!(
                                "the element is a value its 'get' operator computes: declare 'operator mut fun {}.set(..., value: {})' to assign it, or a 'get' returning a borrow",
                                indexed.map_or_else(|| "...".to_string(), |ty| ty.to_string()),
                                self.ty(node)
                            ),
                        }
                    } else {
                        "the characters of a string cannot be assigned: strings are immutable"
                            .to_string()
                    };
                    self.errors.push(TypeError::ImmutabilityViolation {
                        message: format!("cannot assign to '{}'", target),
                        span,
                        help: Some(help),
                    });
                }
                (self.wrap_error(node), Type::Error, false)
            }
            _ => {
                self.errors.push(TypeError::ImmutabilityViolation {
                    message: "invalid assignment target".to_string(),
                    span,
                    help: None,
                });
                (self.error_node(Vec::new(), target.span), Type::Error, false)
            }
        };
        // The target is a place; anything else was reported above.
        let target_id = if self.builder.kind(target_id).is_place() {
            target_id
        } else {
            self.wrap_error(target_id)
        };
        // A written element reached through a `get` is reached through the `mut` one (D9 of
        // `operator-conventions`).
        if is_mutable {
            self.make_accessors_mutable(target_id);
        }
        (target_id, target_ty, is_mutable)
    }

    // Also ownership: re-pointing a reference binding, and the help for a box's contents.
    /// Checks the assignment `target = value`, building its statement over the target place
    /// (D10 of `typed-tree`).
    pub(super) fn check_assignment(
        &mut self,
        target: &Expr,
        value: &Expr,
        span: Span,
    ) -> StatementId {
        let statement = self.check_assignment_statement(target, value, span);
        // The assignment ends what was known of its target, then says what it knows: a value
        // that is not `null` (D2 and D5 of `smart-casts`).
        if let TreeStatementKind::Assign { target, value, .. } =
            self.builder.body().statements[statement].kind
        {
            // The target is evaluated after the value (D25).
            self.recheck_place(target);
            let non_null = self.assigned_non_null(value);
            self.place_written(target, span);
            if non_null && !self.is_weak_target(target) {
                self.learn_from_assignment(target);
            }
        }
        statement
    }

    fn check_assignment_statement(
        &mut self,
        target: &Expr,
        value: &Expr,
        span: Span,
    ) -> StatementId {
        if let Some(field) = self.implicit_this_field(target) {
            return self.check_assignment_statement(&field, value, span);
        }
        // `x = v` calls `setValue` when `x` is a delegated local (D2 of `property-delegation`).
        if let Some(statement) = self.check_delegated_local_write(target, None, value, span) {
            return statement;
        }
        // `a[i] = v` calls `set` when the indexed type declares it (D10 of
        // `operator-conventions`).
        if let ExprKind::Index {
            target: indexed,
            indices,
        } = &target.kind
        {
            if let Some(statement) = self.check_indexed_set(indexed, indices, None, value, span) {
                return statement;
            }
        }
        // `r.name = v` calls the setter of a writable property (D4 of
        // `writable-extension-properties`).
        if let ExprKind::MemberAccess {
            target: base,
            member,
            is_safe_nav: false,
        } = &target.kind
        {
            if let Some(statement) = self.check_property_write(base, member, None, value, span) {
                return statement;
            }
        }
        let (target_id, target_ty, is_mutable) = self.assignment_target(target, false, span);

        if let (Some(name), Type::Reference { mutable, inner }) = (binding_name(target), &target_ty)
        {
            let value_id =
                self.check_repoint(name, is_mutable, *mutable, inner, &target_ty, value, span);
            let kind = TreeStatementKind::Assign {
                target: target_id,
                value: value_id,
                initializing: false,
            };
            return self.builder.add_statement(kind, span);
        }

        if !is_mutable && target_ty != Type::Error {
            if let Some(name) = binding_name(target) {
                self.errors.push(TypeError::ImmutabilityViolation {
                    message: format!("cannot reassign to immutable 'val' binding '{}'", name),
                    span,
                    help: None,
                });
            }
        }

        // A checked property is stored as the nullable of its type (D13 of `classes`); a property
        // of a type parameter or generic function type stores its erased ABI form (D3 of
        // `generic-classes`, D13 of `shared-function-values`).
        let storage = self.ty(target_id);
        let value_erased =
            if storage != target_ty && target_ty != Type::Error && storage != Type::Error {
                match (&storage, &target_ty) {
                    (Type::Nullable(inner), target)
                        if !matches!(target, Type::Nullable(_))
                            && (*target == **inner
                                || (target.is_function_value() && inner.is_function_value())) =>
                    {
                        inner.as_ref().clone()
                    }
                    _ => storage.clone(),
                }
            } else {
                target_ty.clone()
            };
        let reported = self.errors.len();
        let value_id = self.with_consuming(true, |c| {
            c.check_expr_in_form(value, &target_ty, &value_erased, Origin::Value)
        });
        // `m = 5` for a box `m`: the value fits the contents, which `*m = 5` writes (D5 of
        // `heap-boxes`).
        if let (Some(name), Type::Heap(contents), [TypeError::TypeMismatch { found, help, .. }]) =
            (binding_name(target), &target_ty, &self.errors[reported..])
        {
            let fits_contents =
                matches!(self.coerce(found, contents, Site::Value), Coercion::Fits(_));
            if help.is_none() && fits_contents {
                let fix = format!(
                    "to write the contents of the box, use '*{} = {}'",
                    name, value
                );
                if let Some(TypeError::TypeMismatch { help, .. }) = self.errors.last_mut() {
                    *help = Some(fix);
                }
            }
        }
        let value_id = if self.ty(value_id) != storage {
            if storage.is_word() && !self.ty(value_id).is_word() {
                self.word_of(value_id)
            } else {
                self.coerce_to(value_id, &storage)
            }
        } else {
            value_id
        };
        let value_id = if self.is_weak_target(target_id)
            && storage != Type::Error
            && self.ty(value_id) != Type::Error
        {
            self.add(ExpressionKind::WeakMake { value: value_id }, storage, span)
        } else {
            value_id
        };
        let kind = TreeStatementKind::Assign {
            target: target_id,
            value: value_id,
            initializing: false,
        };
        self.builder.add_statement(kind, span)
    }

    // Also ownership: the target and operand are read through references and boxes.
    /// Checks the compound assignment `target op= value` (`compound-assignment`), building its
    /// statement over the target place (D4). It is `target = target op value` with the target
    /// written once: the target must be writable as for `=` (D7), the value is an operator
    /// operand, read through references and never consumed, and the operator must apply to the
    /// target's and the value's types, its result then having the target's type (D3). A binding
    /// of reference type is rejected as `r = 5` is (D6 of `reference-access`).
    pub(super) fn check_compound_assignment(
        &mut self,
        operator: BinaryOp,
        target: &Expr,
        value: &Expr,
        span: Span,
    ) -> StatementId {
        let statement = self.check_compound_assignment_statement(operator, target, value, span);
        // The target is written: a binding narrowed before stays so, since the write is of
        // its payload (D5 and D17 of `smart-casts`).
        if let TreeStatementKind::CompoundAssign { target, .. } =
            self.builder.body().statements[statement].kind
        {
            // The target is written after the value is evaluated (D25).
            self.recheck_place(target);
            self.place_written(target, span);
        }
        statement
    }

    fn check_compound_assignment_statement(
        &mut self,
        operator: BinaryOp,
        target: &Expr,
        value: &Expr,
        span: Span,
    ) -> StatementId {
        if let Some(field) = self.implicit_this_field(target) {
            return self.check_compound_assignment_statement(operator, &field, value, span);
        }
        if let Some(statement) =
            self.check_delegated_local_write(target, Some(operator), value, span)
        {
            return statement;
        }
        if let ExprKind::Index {
            target: indexed,
            indices,
        } = &target.kind
        {
            if let Some(statement) =
                self.check_indexed_set(indexed, indices, Some(operator), value, span)
            {
                return statement;
            }
        }
        if let ExprKind::MemberAccess {
            target: base,
            member,
            is_safe_nav: false,
        } = &target.kind
        {
            if let Some(statement) =
                self.check_property_write(base, member, Some(operator), value, span)
            {
                return statement;
            }
            if let Some(statement) =
                self.check_compound_word_property(base, member, operator, value, span)
            {
                return statement;
            }
        }
        let (target_id, target_ty, is_mutable) = self.assignment_target(target, true, span);
        // A compound assignment reads its target before it writes it: a narrowed target is
        // read, and written, at its narrowed type (D3 of `smart-casts`).
        let narrowed = self.narrowed(target_id);
        let (target_id, target_ty) = if narrowed == target_id {
            (target_id, target_ty)
        } else {
            (narrowed, self.ty(narrowed))
        };
        // `x++` and `x--`: the unit is typed by the target, and only numbers have one (D10 of
        // `kotlin-spellings`).
        if is_increment_unit(value) {
            let value_id = match self.increment_unit(&target_ty, value.span) {
                Some(unit) => {
                    if !is_mutable {
                        if let Some(name) = binding_name(target) {
                            self.errors.push(TypeError::ImmutabilityViolation {
                                message: format!(
                                    "cannot reassign to immutable 'val' binding '{}'",
                                    name
                                ),
                                span,
                                help: None,
                            });
                        }
                    }
                    unit
                }
                None => {
                    let help = match (binding_name(target), &target_ty) {
                        (Some(name), Type::Reference { mutable: true, .. }) => Some(format!(
                            "to write through the reference, use '*{} {}= 1'",
                            name,
                            operator.as_str()
                        )),
                        _ => None,
                    };
                    self.report_increment_mismatch(&target_ty, help, span);
                    self.error_node(Vec::new(), value.span)
                }
            };
            let kind = TreeStatementKind::CompoundAssign {
                operator: binary_operator(operator),
                target: target_id,
                value: value_id,
                function: None,
            };
            return self.builder.add_statement(kind, span);
        }
        let compound = format!("{}=", operator.as_str());
        // A target of a type without built-in operators calls an operator function (D13 of
        // `operator-conventions`).
        if !operators::has_builtin_operators(&target_ty)
            && !matches!(target_ty, Type::Reference { .. })
        {
            return self.check_compound_through_function(
                operator,
                target,
                (target_id, target_ty, is_mutable),
                value,
                None,
                span,
            );
        }
        let (value_raw, value_in_place) =
            self.with_consuming(false, |c| c.infer_operator_operand(value));
        let value_peeled = peel_indirection(&self.ty(value_raw)).clone();
        if target_ty != Type::Error
            && value_peeled != Type::Error
            && !matches!(target_ty, Type::Reference { .. })
            && arithmetic_result(operator, &target_ty, &value_peeled).is_none()
            && self.has_operator_function(&target_ty, operators::arithmetic_name(operator))
        {
            // An operator function of a built-in type (`String.times(Int)`).
            return self.check_compound_through_function(
                operator,
                target,
                (target_id, target_ty, is_mutable),
                value,
                Some((value_raw, value_in_place)),
                span,
            );
        }
        // `s += x` appends the text form of any `x`, as `s + x` does (D15 of
        // `strings-as-objects`): the value is its text form, a template part.
        if target_ty == Type::String
            && operator == BinaryOp::Add
            && value_peeled != Type::String
            && value_peeled != Type::Error
        {
            if !is_mutable {
                if let Some(name) = binding_name(target) {
                    self.errors.push(TypeError::ImmutabilityViolation {
                        message: format!("cannot reassign to immutable 'val' binding '{}'", name),
                        span,
                        help: None,
                    });
                }
            }
            let value_id = self.check_text_form(
                value,
                value_raw,
                value_in_place,
                super::templates::TextFormUse::Template { following: "" },
            );
            let kind = TreeStatementKind::CompoundAssign {
                operator: binary_operator(operator),
                target: target_id,
                value: value_id,
                function: None,
            };
            return self.builder.add_statement(kind, span);
        }
        let value_id = self.peel_indirection_nodes(value_raw);
        let value_ty = self.ty(value_id);
        let checked = target_ty != Type::Error && value_ty != Type::Error;

        let fits = match (binding_name(target), &target_ty) {
            (Some(name), Type::Reference { mutable, .. }) => {
                if checked {
                    self.reject_compound_repoint(
                        name, is_mutable, *mutable, &compound, &target_ty, &value_ty, value, span,
                    );
                }
                !checked
            }
            _ => {
                if !is_mutable && target_ty != Type::Error {
                    if let Some(name) = binding_name(target) {
                        self.errors.push(TypeError::ImmutabilityViolation {
                            message: format!(
                                "cannot reassign to immutable 'val' binding '{}'",
                                name
                            ),
                            span,
                            help: None,
                        });
                    }
                }
                // The operator's result must have the target's type (D5 of `numeric-tower`):
                // `l += 1` adds an `Int` to a `Long`, while `b += 1` of a `Byte` is an `Int`. A
                // `Char`'s compound assignment is not built in.
                let result = arithmetic_result(operator, &target_ty, &value_ty);
                if checked && (result.as_ref() != Some(&target_ty) || target_ty == Type::Char) {
                    let help = type_parameter_operator_help(operator, &target_ty, &value_ty)
                        .or_else(|| Some(compound_operand_help(operator, &compound)));
                    self.errors.push(TypeError::OperatorMismatch {
                        operator: compound,
                        left: target_ty.clone(),
                        right: value_ty,
                        span,
                        help,
                    });
                    false
                } else {
                    true
                }
            }
        };
        let value_id = if fits {
            self.convert_number(value_id, &target_ty)
        } else {
            self.wrap_error(value_id)
        };
        let kind = TreeStatementKind::CompoundAssign {
            operator: binary_operator(operator),
            target: target_id,
            value: value_id,
            function: None,
        };
        self.builder.add_statement(kind, span)
    }

    /// The unit of an increment of a value of type `ty`, as a literal node at `span`: `1` of
    /// the integer type, `1.0` of a `Float` or a `Double` (D5 of `numeric-tower`: `++` keeps
    /// the operand's type, as Kotlin's `inc` does). `None` for any other type, which has no
    /// increment.
    pub(crate) fn increment_unit(&mut self, ty: &Type, span: Span) -> Option<ExpressionId> {
        let literal = match ty {
            ty if ty.is_integer() => Literal::Int(1),
            Type::Float => Literal::Float(1.0),
            Type::Double => Literal::Double(1.0),
            _ => return None,
        };
        Some(self.add(ExpressionKind::Literal(literal), ty.clone(), span))
    }

    /// Reports `E4002` for `++` or `--` on a target of type `ty`, which is neither an `Int`
    /// nor a `Double`; nothing for the error type, already reported.
    pub(crate) fn report_increment_mismatch(
        &mut self,
        ty: &Type,
        help: Option<String>,
        span: Span,
    ) {
        if *ty == Type::Error {
            return;
        }
        let operator = self.increment_operator.unwrap_or("++");
        self.errors.push(TypeError::IncrementMismatch {
            operator,
            ty: ty.clone(),
            help: help.unwrap_or_else(|| {
                format!(
                    "'++' and '--' apply to 'Int' and 'Double'; write the new value out, as in 'x = ...', for a '{}'",
                    ty
                )
            }),
            span,
        });
    }

    /// `target++`, `++target`, `target--` or `--target` whose value is discarded (D10 of
    /// `kotlin-spellings`): the compound assignment `target += unit` or `target -= unit`,
    /// under every rule of compound assignment.
    pub(super) fn check_increment(
        &mut self,
        target: &Expr,
        decrement: bool,
        span: Span,
    ) -> StatementId {
        let operator = if decrement {
            BinaryOp::Sub
        } else {
            BinaryOp::Add
        };
        let unit = Expr::new(ExprKind::Ident(INCREMENT_UNIT.to_string()), span);
        let spelled = prism_ast::ExprKind::increment_operator(decrement);
        let outer = self.increment_operator.replace(spelled);
        let statement = self.check_compound_assignment(operator, target, &unit, span);
        self.increment_operator = outer;
        self.preinferred_places.clear();
        statement
    }

    /// An increment or a decrement whose value is used (D10 of `kotlin-spellings`): a block.
    /// For a postfix operator it binds the target's value, changes the target and gives the
    /// binding; for a prefix operator it changes the target and reads it. The target is
    /// evaluated twice, so it must read the same place both times: a variable, a field path or
    /// an element of one, whose indices are bound first, once each. A computed target is
    /// `E4003`.
    pub(super) fn infer_increment_value(
        &mut self,
        target: &Expr,
        decrement: bool,
        prefix: bool,
        span: Span,
    ) -> ExpressionId {
        let operator = prism_ast::ExprKind::increment_operator(decrement);
        self.env.enter_scope();
        let mut statements = Vec::new();
        let Some(stable) = self.stable_increment_target(target, &mut statements) else {
            self.env.exit_scope();
            self.errors.push(TypeError::ImmutabilityViolation {
                message: format!(
                    "cannot use the value of '{}' on '{}': the target is computed, and '{}' reads and writes it in two steps",
                    operator, target, operator
                ),
                span,
                help: Some(format!(
                    "hold the target in a local first, or write '{}' as a statement of its own",
                    if prefix {
                        format!("{}{}", operator, target)
                    } else {
                        format!("{}{}", target, operator)
                    }
                )),
            });
            let operand = self.infer_operand(target);
            return self.error_node(vec![operand], span);
        };
        let tail = if prefix {
            let reported = self.errors.len();
            statements.push(self.check_increment(&stable, decrement, span));
            if self.errors.len() > reported {
                self.error_node(Vec::new(), span)
            } else {
                self.infer_expr(&stable)
            }
        } else {
            // The value before the change. When reading it fails (a value that cannot be
            // copied out, a name that does not resolve), the change reports why the target has
            // no increment, and the read's own errors are kept only if it reports nothing.
            self.synthesized_names += 1;
            let name = format!("old#{}", self.synthesized_names);
            let read = prism_ast::statement::Statement::new(
                prism_ast::statement::StatementKind::Local {
                    is_var: false,
                    name: name.clone(),
                    ty: None,
                    initializer: stable.clone(),
                    delegate: None,
                },
                span,
            );
            let reported = self.errors.len();
            statements.push(self.check_statement(&read));
            let read_errors = self.errors.split_off(reported);
            statements.push(self.check_increment_from(&stable, &name, decrement, span));
            if self.errors.len() == reported {
                self.errors.extend(read_errors);
            }
            if self.errors.len() > reported {
                self.error_node(Vec::new(), span)
            } else {
                self.infer_expr(&Expr::new(ExprKind::Ident(name), span))
            }
        };
        self.env.exit_scope();
        let ty = self.ty(tail);
        let kind = ExpressionKind::Block {
            statements,
            tail: Some(tail),
            close_brace: span,
        };
        self.add(kind, ty, span)
    }

    /// The change of a postfix increment or decrement of `target` whose value before it is
    /// held by the local `old`. A target written through a setter or a `set` operator is
    /// written `old + unit`, so that its getter or its `get`, which gave `old`, runs once, as
    /// in Kotlin; any other target is a place, changed by its compound assignment.
    fn check_increment_from(
        &mut self,
        target: &Expr,
        old: &str,
        decrement: bool,
        span: Span,
    ) -> StatementId {
        if let Some(field) = self.implicit_this_field(target) {
            return self.check_increment_from(&field, old, decrement, span);
        }
        let operand = |name: &str| Box::new(Expr::new(ExprKind::Ident(name.to_string()), span));
        let changed = Expr::new(
            ExprKind::Binary {
                op: if decrement {
                    BinaryOp::Sub
                } else {
                    BinaryOp::Add
                },
                left: operand(old),
                right: operand(INCREMENT_UNIT),
            },
            span,
        );
        let spelled = prism_ast::ExprKind::increment_operator(decrement);
        let outer = self.increment_operator.replace(spelled);
        let written = match &target.kind {
            ExprKind::Ident(_) => self.check_delegated_local_write(target, None, &changed, span),
            ExprKind::Index {
                target: indexed,
                indices,
            } => self.check_indexed_set(indexed, indices, None, &changed, span),
            ExprKind::MemberAccess {
                target: base,
                member,
                is_safe_nav: false,
            } => self.check_property_write(base, member, None, &changed, span),
            _ => None,
        };
        self.increment_operator = outer;
        match written {
            Some(statement) => {
                self.preinferred_places.clear();
                statement
            }
            None => self.check_increment(target, decrement, span),
        }
    }

    /// The target of an increment whose value is used, in a form that reads the same place
    /// each time it is evaluated: a variable, `this`, a field of such a target, or an element
    /// of one, each index that is not a name or a literal bound to a local first (its
    /// declaration pushed onto `statements`). `None` for a computed target.
    fn stable_increment_target(
        &mut self,
        target: &Expr,
        statements: &mut Vec<StatementId>,
    ) -> Option<Expr> {
        match &target.kind {
            ExprKind::Ident(_) | ExprKind::This | ExprKind::Super { .. } => Some(target.clone()),
            ExprKind::MemberAccess {
                target: base,
                member,
                is_safe_nav: false,
            } => {
                let base = self.stable_increment_target(base, statements)?;
                Some(Expr::new(
                    ExprKind::MemberAccess {
                        target: Box::new(base),
                        member: member.clone(),
                        is_safe_nav: false,
                    },
                    target.span,
                ))
            }
            ExprKind::Index {
                target: base,
                indices,
            } => {
                // Bind the receiver first (before index expressions) so receiver and indices are
                // evaluated once in left-to-right order (matching Kotlin, `collections`, and
                // `operators`).
                let base = self.stable_index_receiver(base, indices, statements)?;
                let mut bound = Vec::new();
                for index in indices {
                    if matches!(index.kind, ExprKind::Ident(_) | ExprKind::Literal(_)) {
                        bound.push(index.clone());
                        continue;
                    }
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
                    bound.push(Expr::new(ExprKind::Ident(name), index.span));
                }
                Some(Expr::new(
                    ExprKind::Index {
                        target: Box::new(base),
                        indices: bound,
                    },
                    target.span,
                ))
            }
            _ => None,
        }
    }

    /// Evaluates the receiver of an indexed increment/decrement once into a `receiver#N` local
    /// before its index expressions, unless it is already a stable immutable local. Returns `None`
    /// for a computed non-shared receiver.
    fn stable_index_receiver(
        &mut self,
        base: &Expr,
        indices: &[Expr],
        statements: &mut Vec<StatementId>,
    ) -> Option<Expr> {
        if self.is_stable_local_expr(base, indices) {
            return Some(base.clone());
        }
        let (receiver, is_place, writable) = self.infer_index_target(base);
        let receiver_ty = self.ty(receiver);
        let peeled_ty = peel_indirection(&receiver_ty);
        if peeled_ty.is_shared_value() || receiver_ty == Type::Error {
            return Some(self.bind_shared_receiver(receiver, base.span, statements));
        }
        if is_place && operators::is_variable_path(base) {
            return Some(self.bind_borrowed_receiver(receiver, writable, base.span, statements));
        }
        self.preinferred_places
            .insert(base as *const Expr as usize, (receiver, is_place, writable));
        None
    }

    /// Whether the type `ty` has an operator function `name`, as an operator use finds it.
    fn has_operator_function(&self, ty: &Type, name: &str) -> bool {
        let mut layers = Vec::new();
        match self.find_extension_through_indirection(ty.clone(), name, &mut layers) {
            (ExtensionLookup::Found { extension, .. }, _) => extension.is_operator,
            // Operator functions overloaded on their operand (D9 of `overloads`).
            (ExtensionLookup::Overloaded, reached) => self
                .any_overload(&reached, name)
                .is_some_and(|extension| extension.is_operator),
            _ => false,
        }
    }

    /// `target op= value` through an operator function (D13 of `operator-conventions`): the
    /// target, typed as `typed` (its node, type and writability), must be writable (`E4003`), and
    /// the function of the operator's convention on its type is called with the target as its
    /// receiver and the result assigned back; no function is `E4002`.
    fn check_compound_through_function(
        &mut self,
        operator: BinaryOp,
        target: &Expr,
        typed: (ExpressionId, Type, bool),
        value: &Expr,
        preinferred: Option<(ExpressionId, bool)>,
        span: Span,
    ) -> StatementId {
        let (target_id, target_ty, is_mutable) = typed;
        if !is_mutable && target_ty != Type::Error {
            if let Some(name) = binding_name(target) {
                self.errors.push(TypeError::ImmutabilityViolation {
                    message: format!("cannot reassign to immutable 'val' binding '{}'", name),
                    span,
                    help: None,
                });
            }
        }
        let resolved = if target_ty == Type::Error {
            Err(None)
        } else {
            self.compound_function(operator, target, &target_ty, value, preinferred, span)
        };
        let (value_id, function) = match resolved {
            Ok((value_id, function)) => (value_id, Some(Box::new(function))),
            Err(miss) => {
                let value_id = match preinferred {
                    Some((node, _)) => self.peel_indirection_nodes(node),
                    None => self.with_consuming(false, |c| c.infer_operand(value)),
                };
                let value_ty = self.ty(value_id);
                if let (Some(miss), false) = (miss, value_ty == Type::Error) {
                    let name = operators::arithmetic_name(operator);
                    self.report_missing_operator(
                        miss,
                        format!(
                            "operator '{}=' cannot be applied to '{}' and '{}'",
                            operator.as_str(),
                            target_ty,
                            value_ty
                        ),
                        &target_ty,
                        name,
                        format!(
                            "operator fun {}.{}(other: {}): {}",
                            target_ty, name, value_ty, target_ty
                        ),
                        format!("{}?.{}({})", target, name, value),
                        span,
                    );
                }
                (self.wrap_error(value_id), None)
            }
        };
        let kind = TreeStatementKind::CompoundAssign {
            operator: binary_operator(operator),
            target: target_id,
            value: value_id,
            function,
        };
        self.builder.add_statement(kind, span)
    }
}

/// The help of an `OperatorMismatch` for the compound operator `compound` (`+=`) of `op`: the
/// operand types it accepts (D7 of `compound-assignment`).
fn compound_operand_help(op: BinaryOp, compound: &str) -> String {
    if op == BinaryOp::Add {
        format!(
            "'{}' needs a target and a value that are both 'Int', both 'Double' or both 'String'",
            compound
        )
    } else {
        format!(
            "'{}' needs a target and a value that are both 'Int' or both 'Double'",
            compound
        )
    }
}

/// The name of the *unit* of an increment or a decrement (D10 of `kotlin-spellings`): the
/// value `x++` adds to `x`, written as a name no source can spell. `x++` is checked as
/// `x += unit`, and the unit becomes the literal `1` or `1.0` where the type of what it is
/// added to is known ([`TypeChecker::increment_unit`]).
pub(crate) const INCREMENT_UNIT: &str = "1#";

/// Whether `expr` is the unit of an increment or a decrement.
pub(crate) fn is_increment_unit(expr: &Expr) -> bool {
    matches!(&expr.kind, ExprKind::Ident(name) if name == INCREMENT_UNIT)
}
