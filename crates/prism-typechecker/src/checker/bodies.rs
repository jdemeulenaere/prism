//! Pass 2: checking the bodies of a file's declarations.
//!
//! [`TypeChecker::check_module`] checks each function body, top-level value, constant and
//! field default against the declarations of Pass 1, and returns the file's typed tree. An
//! unannotated private declaration is inferred on demand, the first time it is used, in a
//! body context of its own (D5 of `typechecker-soundness`).

use super::declarations::declared_default_inputs;
use super::extensions::{ContextSource, ReceiverKey};
use super::{operator_declarations, Origin, TypeChecker, THIS};
use crate::builder::BodyBuilder;
use crate::captures::decide_captures;
use crate::error::{MissingImplicitParameter, TypeError};
use crate::scope::{DetachedLocals, Mutability, SymbolKind};
use crate::types::{NominalId, Type, TypeRelations};
use prism_ast::decl::{Declaration, FunctionBody, FunctionDecl, ReceiverMode, TopLevelVarDecl};
use prism_ast::expr::{BinaryOp, Expr, ExprKind, Literal};
use prism_ast::module::SourceFile;
use prism_ast::{Span, Visibility};
use prism_typed_tree::{
    DeclarationPath, EnumItem, FunctionItem, Item, LocalKind, StructItem, TypedFile, ValueItem,
};
use std::collections::HashMap;

/// Identifies an unannotated private declaration whose type is inferred on demand.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum InferenceKey {
    /// A top-level function or `val`, by name and by where it is declared (the start of its
    /// span), which tells the overloads of a name apart (D15 of `overloads`).
    Declaration(String, usize),
    /// An extension function, by receiver type constructor, name and context type, and by
    /// where it is declared. A member function of a class is one whose receiver is the
    /// class.
    Extension {
        receiver: ReceiverKey,
        name: String,
        context: Option<Type>,
        at: usize,
    },
    /// A property of a class of the file whose type is its initializer's (D14 of `classes`).
    Property(NominalId, String),
}

/// Inference state of an unannotated private top-level declaration, whose type comes from its
/// body or initializer. Such a declaration is inferred on demand, the first time it is used, so
/// its type does not depend on declaration order (D5 of `typechecker-soundness`).
#[derive(Debug, Clone)]
pub(super) enum Inference {
    /// Not inferred yet.
    Pending(Box<PendingDecl>),
    /// Being inferred: reaching it again means its type depends on itself.
    InProgress,
    /// Inferred; its symbol holds the type.
    Done,
}

/// A declaration waiting for on-demand inference.
#[derive(Debug, Clone)]
pub(super) enum PendingDecl {
    Function(FunctionDecl),
    Var(TopLevelVarDecl),
    Property(super::classes::PendingProperty),
}

/// The state of the body being checked, swapped out while another declaration is inferred on
/// demand.
struct BodyContext {
    locals: DetachedLocals,
    in_compose_stack: Vec<bool>,
    in_try_stack: Vec<crate::error::TryComposeContext>,
    current_expected_return: Option<Type>,
    missing_implicit_parameter: Option<MissingImplicitParameter>,
    in_function: bool,
    origin: Origin,
    consuming: bool,
    /// The tree of the body being checked, with its open closures and loops.
    builder: BodyBuilder,
}

impl TypeChecker {
    /// Pass 2: Typechecks the bodies of all top-level declarations in the module, returning the
    /// file's typed tree. The tree is produced even when the file has type errors, which are
    /// left in [`Self::errors`].
    pub fn check_module(&mut self, source_file: &SourceFile) -> TypedFile {
        // Validate `@Weak` placement before overridable stored properties get synthesized
        // accessors (`weak-references` D2, D5).
        self.check_weak_annotations(source_file);
        // An overridable stored property is read and written through accessors (D10 of
        // `interfaces-and-inheritance`), which the file is given before it is checked.
        let source_file = super::overridable_properties::with_accessors(source_file);
        let source_file: &SourceFile = &source_file;
        self.register_module_declarations(source_file);
        // What D9's rule 4 must leave dispatched for the object expressions to come (D18 of
        // `interfaces-and-inheritance`).
        self.record_object_superclasses(source_file);
        self.check_marker_declarations(source_file);
        self.check_finite_sizes(source_file);

        // Unannotated private declarations get their type from their body, inferred on demand.
        let mut inferred = HashMap::new();
        for decl in &source_file.declarations {
            let (key, pending) = match decl {
                Declaration::Function(f)
                    if f.visibility == Visibility::Private
                        && f.return_type.is_none()
                        && matches!(f.body, Some(FunctionBody::Expr(_))) =>
                {
                    let key = match &f.receiver {
                        Some(receiver) => InferenceKey::Extension {
                            receiver: ReceiverKey::of(
                                &self.with_type_parameters(self.function_type_parameters(f), |c| {
                                    c.lower_type(&receiver.ty)
                                }),
                            ),
                            name: operator_declarations::extension_name(
                                &f.name,
                                receiver.mode,
                                f.is_operator,
                            ),
                            context: f.context.as_ref().map(|c| self.lower_type(&c.ty)),
                            at: f.span.start,
                        },
                        None => InferenceKey::Declaration(f.name.clone(), f.span.start),
                    };
                    (key, Box::new(PendingDecl::Function(f.clone())))
                }
                Declaration::Var(v) if v.visibility == Visibility::Private && v.ty.is_none() => (
                    InferenceKey::Declaration(v.name.clone(), v.span.start),
                    Box::new(PendingDecl::Var(v.clone())),
                ),
                _ => continue,
            };
            // A duplicate declaration (`E4010`) keeps the first one's inference.
            if !self.inference.contains_key(&key) {
                self.inference
                    .insert(key.clone(), Inference::Pending(pending));
                inferred.insert(decl.span(), key);
            }
        }

        for decl in &source_file.declarations {
            if let Some(key) = inferred.get(&decl.span()) {
                // Inferred on first use, or here if never used before.
                self.infer_declaration(key);
                continue;
            }
            match decl {
                Declaration::Function(f) => {
                    self.check_function_body(f);
                }
                Declaration::Struct(s) if s.fields.iter().any(|f| f.default.is_some()) => {
                    self.check_struct_defaults(s)
                }
                Declaration::Var(v) => self.check_top_level_var(v),
                // A class's constructor, member functions and written accessors (`classes`).
                Declaration::Class(c) => self.check_class(c),
                // A getter is checked as the extension function it is (D6 of
                // `core-library-in-prism`).
                Declaration::ExtensionProperty(p) => {
                    if let Some(getter) = p.getter_function() {
                        self.check_function_body(&getter);
                    }
                    // A setter is checked as the extension function it is (D3 of
                    // `writable-extension-properties`).
                    if let Some(setter) = p.setter_function() {
                        self.check_setter_parameter(p);
                        self.check_function_body(&setter);
                    }
                }
                _ => {}
            }
        }
        // The bodies of the classes object expressions declared, in the module's scope (D18
        // of `interfaces-and-inheritance`).
        self.check_object_classes();
        // Nothing of an overloaded call or an operator use outlives it in the tables keyed
        // by the addresses of expressions, on any path, an erroneous call's included: a
        // stale entry would hand an old node to the next expression at that address.
        #[cfg(debug_assertions)]
        assert!(
            self.finished_arguments.is_empty()
                && self.preinferred_arguments.is_empty()
                && self.watched_arguments.is_empty(),
            "arguments left in the side tables of overloaded calls: {} finished, {} inferred alone, {} watched",
            self.finished_arguments.len(),
            self.preinferred_arguments.len(),
            self.watched_arguments.len()
        );
        self.explain_lent_overridable_properties();
        let file = self.finish_file(source_file);
        let recursion =
            crate::recursion::check_polymorphic_recursion(source_file, &file, &self.errors);
        self.errors.extend(recursion);
        file
    }

    /// Replaces the `E4017` of the getter written for an open or overriding stored property
    /// whose type is lent rather than copied out of an object (a list, a string, a struct that
    /// is not `Copy`): the accessor that a table position needs would take the value out, and
    /// the error named the property's hidden backing field (`items#field`). It is `E4044`,
    /// saying what to write instead.
    fn explain_lent_overridable_properties(&mut self) {
        for error in &mut self.errors {
            let TypeError::CannotMoveOut {
                source, ty, span, ..
            } = error
            else {
                continue;
            };
            let Some(property) = source
                .strip_prefix("field '")
                .and_then(|rest| rest.split_once("#field'"))
                .map(|(name, _)| name.to_string())
            else {
                continue;
            };
            *error = TypeError::InvalidClassDeclaration {
                message: format!(
                    "the open or overriding property '{}' of type '{}' is not supported yet: it is read through an accessor a subclass can replace, which would take a value of a type that is not 'Copy' out of the object",
                    property, ty
                ),
                help: Some(format!(
                    "make '{}' final (no 'open' or 'override'), or declare an open function that returns what callers need",
                    property
                )),
                span: *span,
            };
        }
    }

    /// The typed tree of the file: its items in source order, structs and enums from the type
    /// table, and the functions and values whose bodies were checked.
    fn finish_file(&mut self, source_file: &SourceFile) -> TypedFile {
        let mut file = std::mem::take(&mut self.file);
        let mut items = Vec::new();
        for decl in &source_file.declarations {
            match decl {
                Declaration::Struct(s) => {
                    let id = NominalId::new(self.module_path.clone(), s.name.clone());
                    let fields = self.struct_fields(&id).unwrap_or_default();
                    items.push(Item::Struct(StructItem {
                        type_parameters: self.types.parameters(&id).to_vec(),
                        marker_parameters: self.types.marker_parameters(&id).to_vec(),
                        id,
                        visibility: s.visibility,
                        marker: s.marker,
                        fields,
                        defaults: self.struct_defaults.remove(&s.name),
                        span: s.span,
                    }));
                }
                Declaration::Enum(e) => {
                    let id = NominalId::new(self.module_path.clone(), e.name.clone());
                    let variants = self.enum_variants(&id).unwrap_or_default();
                    items.push(Item::Enum(EnumItem {
                        type_parameters: self.types.parameters(&id).to_vec(),
                        marker_parameters: self.types.marker_parameters(&id).to_vec(),
                        id,
                        visibility: e.visibility,
                        marker: e.marker,
                        variants,
                        span: e.span,
                    }));
                }
                Declaration::Function(_) | Declaration::Var(_) => {
                    if let Some(item) = file.items.remove(&decl.span()) {
                        items.push(item);
                    }
                }
                Declaration::Class(c) => self.class_items(c, &mut file.items, &mut items),
                // A getter is a function item; an intrinsic property has no code: its reads
                // are lowered where they are.
                Declaration::ExtensionProperty(p) => {
                    if let Some(item) = file.items.remove(&decl.span()) {
                        items.push(item);
                    }
                    if let Some(setter) = &p.setter {
                        if let Some(item) = file.items.remove(&setter.span) {
                            items.push(item);
                        }
                    }
                }
            }
        }
        for class in self.object_declarations() {
            self.class_items(&class, &mut file.items, &mut items);
        }
        // The thunks the checker wrote, at positions past the source (D9 of
        // `generic-classes`), in their order.
        let mut thunks: Vec<Span> = file
            .items
            .keys()
            .filter(|span| span.start >= super::generic_members::THUNK_POSITIONS)
            .copied()
            .collect();
        thunks.sort_by_key(|span| span.start);
        for span in thunks {
            if let Some(item) = file.items.remove(&span) {
                items.push(item);
            }
        }
        let externals = self.externals.clone();
        let tracked = self.track_caller.iter().cloned().collect();
        TypedFile {
            module: self.module_path.clone(),
            package: self.current_package.clone(),
            items,
            bodies: file.bodies,
            types: self.types.clone(),
            externals,
            tracked,
        }
    }

    /// Starts building the body of the declaration `owner`, returning the builder of the body
    /// being built when it started, which [`Self::finish_body`] restores.
    pub(super) fn start_body(&mut self, owner: DeclarationPath) -> BodyBuilder {
        std::mem::replace(&mut self.builder, BodyBuilder::new(owner))
    }

    /// Finishes the body being built, restoring `previous`, and records it with `item`, which
    /// gets the body's id.
    /// Before that, it decides argument durability for composable calls and capture modes for
    /// closures (`shared-function-values` D5).
    pub(super) fn finish_body(
        &mut self,
        previous: BodyBuilder,
        composable: bool,
        span: Span,
        item: impl FnOnce(prism_typed_tree::BodyId) -> Item,
    ) {
        let built = self.finish_body_item(previous, composable, item);
        self.file.items.entry(span).or_insert(built);
    }

    pub(super) fn finish_body_item(
        &mut self,
        previous: BodyBuilder,
        composable: bool,
        item: impl FnOnce(prism_typed_tree::BodyId) -> Item,
    ) -> Item {
        self.report_impossible_smart_casts();
        let built = std::mem::replace(&mut self.builder, previous);
        let has_closures = built.has_closures();
        let has_composable_calls = built.has_composable_calls();
        let mut built = built.finish();
        if has_composable_calls {
            let errors = crate::durability::decide_durability(
                &mut built,
                &self.types,
                composable,
                &self.drives_composition,
                &self.observable_read,
            );
            self.errors.extend(errors);
        }
        if has_closures {
            let errors = decide_captures(&mut built, &self.types);
            self.errors.extend(errors);
        }
        let body = self.file.bodies.alloc(built);
        item(body)
    }

    // Also structs: a field default is a parameter default of the constructor.
    /// Checks the default values of the fields of struct `s` as the parameter defaults of its
    /// constructor, whose parameters are the fields (D2 of `struct-field-defaults`): each
    /// against its field's type, with the struct's type parameters and the earlier fields in
    /// scope, the fields borrowed, never moved, outside any composable context.
    fn check_struct_defaults(&mut self, s: &prism_ast::StructDecl) {
        let id = NominalId::new(self.module_path.clone(), s.name.clone());
        // A duplicate struct (`E4010`) keeps the first one's defaults.
        if self.struct_defaults.contains_key(&s.name) {
            return;
        }
        let Some(fields) = self.struct_fields(&id) else {
            return;
        };
        if fields.len() != s.fields.len() {
            return;
        }
        let parameters = self.struct_type_parameters(s);
        let defaults = self.with_type_parameters(parameters, |c| {
            c.check_struct_defaults_in_scope(s, &id, &fields)
        });
        self.struct_defaults.insert(s.name.clone(), defaults);
    }

    // Also ownership: what a field default borrows of the earlier fields.
    fn check_struct_defaults_in_scope(
        &mut self,
        s: &prism_ast::StructDecl,
        id: &NominalId,
        fields: &[(String, bool, Type)],
    ) -> prism_typed_tree::FieldDefaults {
        let path = DeclarationPath::constructor(id);
        let previous = self.start_body(path.clone());
        let prev_in_func = std::mem::replace(&mut self.in_function, true);
        self.in_field_defaults = true;
        let outer_candidates = std::mem::take(&mut self.context_candidates);
        self.env.enter_scope();
        // A default's generator runs at the construction, outside any group, so it is never a
        // composable context (D17 of `compose-transform`).
        self.push_compose_context(false);
        for (field, (name, _, ty)) in s.fields.iter().zip(fields) {
            // A default borrows the earlier fields as a parameter default borrows the earlier
            // parameters (D11 of `borrowck-moves`).
            let inputs = (
                self.builder.body_mut().parameters.clone(),
                self.builder.closure_depth(),
            );
            let saved_inputs = self.default_inputs.replace(inputs);
            let saved_in_default = std::mem::replace(&mut self.in_default, true);
            let default = field.default.as_ref().map(|default| {
                self.with_consuming(true, |c| c.check_argument(default, ty, Origin::Value))
            });
            self.in_default = saved_in_default;
            self.default_inputs = saved_inputs;
            self.builder.body_mut().defaults.push(default);
            let sym = self.bind_local(
                name,
                ty.clone(),
                Mutability::Val,
                LocalKind::Parameter,
                field.span,
            );
            let local = Self::local_of(&sym).expect("a bound local");
            self.builder.body_mut().parameters.push(local);
            self.define_local(sym);
        }
        self.pop_compose_context();
        self.env.exit_scope();
        self.context_candidates = outer_candidates;
        self.in_function = prev_in_func;
        self.in_field_defaults = false;
        let built = std::mem::replace(&mut self.builder, previous);
        let has_closures = built.has_closures();
        let mut built = built.finish();
        if has_closures {
            let errors = decide_captures(&mut built, &self.types);
            self.errors.extend(errors);
        }
        let body = self.file.bodies.alloc(built);
        prism_typed_tree::FieldDefaults {
            path,
            body,
            inputs: prism_ast::field_default_inputs(&s.fields)
                .into_iter()
                .map(|inputs| inputs.unwrap_or(prism_ast::DefaultInputs::ALL))
                .collect(),
        }
    }

    /// Checks a top-level variable's initializer: against its annotation, which is the
    /// initializer's expected type (so a closure's parameters take their types from it), as for
    /// a local `val`. An unannotated private variable takes the initializer's type.
    fn check_top_level_var(&mut self, v: &TopLevelVarDecl) {
        let previous = self.start_body(DeclarationPath::new(self.module_path.clone(), &v.name));
        let (ty, value) = if let Some(annot) = &v.ty {
            let expected = self.lower_type(annot);
            let value = self.with_consuming(true, |c| c.check_expr(&v.initializer, &expected));
            (expected, value)
        } else {
            let initializer = self.with_consuming(true, |c| c.infer_expr(&v.initializer));
            let inferred = self.ty(initializer);
            if v.visibility == Visibility::Private {
                self.env.update_type(&v.name, inferred.clone());
            }
            (inferred, initializer)
        };
        if v.is_const {
            self.check_constant(v, &ty);
        }
        self.builder.body_mut().value = Some(value);
        let path = DeclarationPath::new(self.module_path.clone(), &v.name);
        self.finish_body(previous, false, v.span, |body| {
            Item::Value(ValueItem {
                path,
                visibility: v.visibility,
                ty,
                body,
                span: v.span,
            })
        });
    }

    /// Checks the `const val` `v`, of type `ty` (D9 of `kotlin-spellings`): its type is one a
    /// constant may have, and its initializer is a constant expression. One walk of the
    /// initializer; nothing is evaluated, and in every other respect the constant is the
    /// top-level `val` it is.
    fn check_constant(&mut self, v: &TopLevelVarDecl, ty: &Type) {
        if !(ty.is_scalar() || matches!(ty, Type::String | Type::Error)) {
            self.errors.push(TypeError::NotAConstant {
                message: format!(
                    "the 'const val' '{}' cannot have the type '{}': a constant is an 'Int', a 'Double', a 'Boolean', a 'Char' or a 'String'",
                    v.name, ty
                ),
                span: v.ty.as_ref().map_or(v.span, |written| written.span),
            });
            return;
        }
        if let Err((message, span)) = self.constant_expression(&v.initializer) {
            self.errors.push(TypeError::NotAConstant {
                message: format!(
                    "the initializer of the 'const val' '{}' is not a constant expression: {}",
                    v.name, message
                ),
                span,
            });
        }
    }

    /// Whether `expr` is a constant expression: a literal other than `null`, a template of
    /// constant parts, the name of a `const val` of the file or of an import, or `-`, `!`, an
    /// arithmetic, comparison, equality or logical operator on constant expressions. Otherwise
    /// the first part that is not, with what it is.
    fn constant_expression(&self, expr: &Expr) -> Result<(), (String, Span)> {
        let not = |what: &str| Err((what.to_string(), expr.span));
        match &expr.kind {
            ExprKind::Literal(Literal::Null) => not("'null' is no constant"),
            ExprKind::Literal(_) => Ok(()),
            ExprKind::Template(parts) => parts.iter().try_for_each(|part| match part {
                prism_ast::TemplatePart::Text(_) => Ok(()),
                prism_ast::TemplatePart::Expression(part) => self.constant_expression(part),
            }),
            ExprKind::Ident(name) => {
                let constant = match self.env.lookup(name).map(|symbol| &symbol.kind) {
                    Some(SymbolKind::Variable {
                        module: Some(module),
                        local: None,
                        ..
                    }) => self
                        .constants
                        .contains(&DeclarationPath::new(module.clone(), name)),
                    _ => false,
                };
                if constant {
                    Ok(())
                } else {
                    Err((format!("'{}' is not a 'const val'", name), expr.span))
                }
            }
            ExprKind::Unary {
                op: prism_ast::UnaryOp::Neg | prism_ast::UnaryOp::Not,
                expr: operand,
            } => self.constant_expression(operand),
            ExprKind::Binary {
                op:
                    BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Mod
                    | BinaryOp::Eq
                    | BinaryOp::NotEq
                    | BinaryOp::Lt
                    | BinaryOp::LtEq
                    | BinaryOp::Gt
                    | BinaryOp::GtEq
                    | BinaryOp::And
                    | BinaryOp::Or,
                left,
                right,
            } => {
                self.constant_expression(left)?;
                self.constant_expression(right)
            }
            ExprKind::Call { .. } => not("a call is evaluated when the program runs"),
            ExprKind::MemberAccess { .. } => not("a member is read when the program runs"),
            _ => not("it is evaluated when the program runs"),
        }
    }

    /// Infers the unannotated private declaration `name` if it is still pending. Its body is
    /// checked in a fresh body context (module scope only, and a body of its own in the typed
    /// tree), so the body being checked when the declaration is first used does not leak into
    /// it.
    fn infer_declaration(&mut self, key: &InferenceKey) {
        let pending = match self.inference.get(key) {
            Some(Inference::Pending(pending)) => pending.clone(),
            _ => return,
        };
        self.inference.insert(key.clone(), Inference::InProgress);

        let saved = BodyContext {
            locals: self.env.take_locals(),
            in_compose_stack: std::mem::replace(&mut self.in_compose_stack, vec![false]),
            in_try_stack: std::mem::replace(
                &mut self.in_try_stack,
                vec![crate::error::TryComposeContext::None],
            ),
            current_expected_return: self.current_expected_return.take(),
            missing_implicit_parameter: self
                .missing_implicit_parameter
                .replace(MissingImplicitParameter::OutsideClosures),
            in_function: std::mem::replace(&mut self.in_function, false),
            origin: std::mem::replace(&mut self.origin, Origin::Value),
            consuming: std::mem::replace(&mut self.parent_consuming, false),
            builder: std::mem::replace(
                &mut self.builder,
                BodyBuilder::new(DeclarationPath::new("", "<none>")),
            ),
        };
        match pending.as_ref() {
            PendingDecl::Function(f) => self.check_function_body(f),
            PendingDecl::Var(v) => self.check_top_level_var(v),
            PendingDecl::Property(property) => self.infer_property_type(property),
        }
        self.env.restore_locals(saved.locals);
        self.in_compose_stack = saved.in_compose_stack;
        self.in_try_stack = saved.in_try_stack;
        self.current_expected_return = saved.current_expected_return;
        self.missing_implicit_parameter = saved.missing_implicit_parameter;
        self.in_function = saved.in_function;
        self.origin = saved.origin;
        self.parent_consuming = saved.consuming;
        self.builder = saved.builder;

        self.inference.insert(key.clone(), Inference::Done);
    }

    /// Before `name` is read at `span`, infers it if it is a pending unannotated declaration.
    /// Reaching a declaration whose inference is in progress means its type depends on itself,
    /// which reports `E4013` once per declaration. The use then sees the declaration's provisional
    /// type, whose inferred part (a function's return type, a variable's type) is the error type.
    pub(super) fn ensure_inferred(&mut self, name: &str, span: Span) {
        if self.inference.is_empty() || !self.env.resolves_at_module_level(name) {
            return;
        }
        // The declaration the name means where it is not overloaded: an overloaded call
        // infers the function it chose (D15 of `overloads`).
        let Some(at) = self.env.lookup(name).map(|symbol| symbol.span.start) else {
            return;
        };
        self.ensure_key_inferred(&InferenceKey::Declaration(name.to_string(), at), span);
    }

    /// Like [`Self::ensure_inferred`], for the declaration or own extension `key`.
    pub(super) fn ensure_key_inferred(&mut self, key: &InferenceKey, span: Span) {
        match self.inference.get(key) {
            Some(Inference::Pending(_)) => self.infer_declaration(key),
            Some(Inference::InProgress) if self.recursive_inference.insert(key.clone()) => {
                let name = match key {
                    InferenceKey::Declaration(name, _) => name.clone(),
                    InferenceKey::Extension { receiver, name, .. } => match receiver {
                        ReceiverKey::Nominal(id) => format!("{}.{}", id.name, name),
                        ReceiverKey::Other(ty) => format!("{}.{}", ty, name),
                    },
                    InferenceKey::Property(id, name) => format!("{}.{}", id.name, name),
                };
                self.errors.push(TypeError::CannotInferType {
                    help: None,
                    message: format!(
                        "cannot infer the type of '{}' because it depends on itself; add an explicit type",
                        name
                    ),
                    span,
                });
            }
            _ => {}
        }
    }

    /// The parameter types the path of the file's own extension `f` carries, when its name
    /// is overloaded (D13 of `overloads`): those its symbol was given when the declarations
    /// were registered.
    fn own_extension_signature(
        &self,
        f: &FunctionDecl,
        receiver_ty: &Type,
        context: &Option<Type>,
    ) -> Option<prism_typed_tree::Signature> {
        let receiver = f.receiver.as_ref()?;
        // A member function's path carries its key's parameter types (D2 of
        // `class-constructors-and-overloads`).
        if let Type::Class { id, .. } | Type::Interface { id, .. } = receiver_ty {
            if let Some(function) = self.member_function_at(id, &f.name, f.span) {
                return function.extension.symbol.signature();
            }
        }
        let key = (
            ReceiverKey::of(receiver_ty),
            operator_declarations::extension_name(&f.name, receiver.mode, f.is_operator),
        );
        if !self.overloaded_extensions.contains(&key) {
            return None;
        }
        self.own_extensions
            .get(&key)?
            .of_context(context)
            .iter()
            .find(|(_, extension)| extension.symbol.span == f.span)
            .and_then(|(_, extension)| extension.symbol.signature())
    }

    /// Typechecks an individual function declaration body, with its type parameters in scope:
    /// a generic body is checked once, against its type parameters and their bounds alone (D5
    /// of `generics`).
    pub fn check_function_body(&mut self, f: &FunctionDecl) {
        self.with_type_parameters(self.function_type_parameters(f), |c| {
            c.check_function_body_in_scope(f)
        });
    }

    // Also ownership: the type of `this` by receiver mode, and what a default value borrows.
    fn check_function_body_in_scope(&mut self, f: &FunctionDecl) {
        // An extension on a class receives the object (D5 of `classes`).
        let on_class = self.class_receiver_declaration(f);
        let f = on_class.as_ref().unwrap_or(f);
        // A member's receiver names its class with the class's own type parameters (`Box<T>`),
        // which are in scope in its body (D6 of `generic-classes`).
        let member_class = match (&on_class, &f.receiver) {
            (None, Some(receiver)) => match &receiver.ty.kind {
                prism_ast::types::TypeKind::Named { name, .. } => self
                    .class_type_named(name)
                    .filter(|id| self.classes.get(id).is_some_and(|info| info.own)),
                _ => None,
            },
            _ => None,
        };
        let receiver_ty = match &member_class {
            Some(id) => {
                let chain = self.class_chain(id);
                let saved = std::mem::replace(&mut self.class_scope, chain);
                let ty = f.receiver.as_ref().map(|r| self.lower_type(&r.ty));
                self.class_scope = saved;
                ty
            }
            None => f.receiver.as_ref().map(|r| self.lower_type(&r.ty)),
        };
        let context_ty = f
            .context
            .as_ref()
            .map(|c| self.lower_type(&c.ty))
            .filter(|ty| ty != &Type::Error);
        let path = match (&receiver_ty, &f.receiver) {
            (Some(receiver_ty), Some(receiver)) => DeclarationPath::extension(
                self.module_path.clone(),
                receiver_ty.clone(),
                operator_declarations::extension_name(&f.name, receiver.mode, f.is_operator),
            )
            .with_context(context_ty.clone())
            .with_signature(self.own_extension_signature(f, receiver_ty, &context_ty)),
            _ => self.own_function_path(f),
        };
        // A member, accessor, or interface thunk that tracks its caller receives the call's
        // location (`state-objects` D10).
        if let Some(Type::Class { id, .. } | Type::Interface { id, .. }) = &path.receiver {
            let tracks = if path.name.contains("#as(") {
                self.types.class_hierarchy(id).is_some_and(|hierarchy| {
                    hierarchy.thunks.iter().any(|(key, introducer)| {
                        let expected = format!(
                            "{}#as({})",
                            prism_typed_tree::hierarchy::thunk_member_name(key),
                            introducer.name
                        );
                        expected == path.name && self.member_tracks_caller(introducer, key)
                    })
                })
            } else {
                let key = if self.accessor_of.is_some()
                    || path.name.ends_with(prism_ast::decl::SETTER_SUFFIX)
                {
                    path.name.clone()
                } else {
                    prism_typed_tree::hierarchy::function_key_of(
                        &path.name,
                        path.signature.as_deref(),
                    )
                };
                self.member_tracks_caller(id, &key)
            };
            if tracks {
                self.track_caller.insert(path.clone());
            }
        }
        let previous = self.start_body(path.clone());
        let prev_in_func = self.in_function;
        self.in_function = true;
        // A member's body is in the scope of its class and of the classes around it, and
        // constructs nothing, wherever its check was asked from (D14 and D15 of `classes`).
        // An extension on the class is written outside its body and sees no private member:
        // it is the declaration `class_receiver_declaration` rewrote, where a member arrives
        // as the function its class built.
        // An interface's default bodies are in its scope too, so that they may name its
        // private helpers and write `super<T>.name` (D1 and D5 of `interfaces-and-inheritance`).
        let class_scope = match &receiver_ty {
            Some(Type::Class { id, .. } | Type::Interface { id, .. })
                if on_class.is_none() && self.classes.get(id).is_some_and(|info| info.own) =>
            {
                self.class_chain(id)
            }
            _ => Vec::new(),
        };
        let outer_class_scope = std::mem::replace(&mut self.class_scope, class_scope);
        let outer_constructing = self.constructing.take();
        let accessor = self.accessor_of.take();
        let outer_accessor = std::mem::replace(&mut self.accessor, accessor);
        self.env.enter_scope();
        self.push_compose_context(f.is_compose);
        // The function's own context: its receiver, then its context parameter (D7 of
        // `receiver-lambdas`), bound below.
        let outer_candidates = std::mem::take(&mut self.context_candidates);

        // A context parameter is the first parameter, a shared borrow of its type, before the
        // receiver (D6 of `receiver-lambdas`). It is no implicit receiver.
        let mut context_candidate = None;
        if let (Some(context), Some(context_ty)) = (&f.context, &context_ty) {
            let sym = self.bind_local(
                &context.name,
                Type::Reference {
                    mutable: false,
                    inner: Box::new(context_ty.clone()),
                },
                Mutability::Val,
                LocalKind::Parameter,
                context.span,
            );
            let local = Self::local_of(&sym).expect("a bound local");
            self.builder.body_mut().parameters.push(local);
            context_candidate = Self::context_candidate(
                &sym,
                ContextSource::ContextParameter(context.name.clone()),
            );
            self.define_local(sym);
        }

        // An extension binds its receiver as the `val` named `this`, before the parameters, so
        // defaults may read it (D4 of `extension-methods`). No user name can collide with it,
        // because `this` is a keyword.
        if let (Some(receiver), Some(receiver_ty)) = (&f.receiver, &receiver_ty) {
            let this_ty = match receiver.mode {
                ReceiverMode::Shared => Type::Reference {
                    mutable: false,
                    inner: Box::new(receiver_ty.clone()),
                },
                ReceiverMode::Mutable => Type::Reference {
                    mutable: true,
                    inner: Box::new(receiver_ty.clone()),
                },
                ReceiverMode::Consuming => receiver_ty.clone(),
            };
            let sym = self.bind_local(
                THIS,
                this_ty,
                Mutability::Val,
                LocalKind::Receiver,
                receiver.span,
            );
            let local = Self::local_of(&sym).expect("a bound local");
            self.builder.body_mut().parameters.push(local);
            self.context_candidates.extend(Self::context_candidate(
                &sym,
                ContextSource::ExtensionReceiver,
            ));
            self.define_local(sym);
        }
        self.context_candidates.extend(context_candidate);

        // An override in the form of the member it overrides takes words or erased function types
        // where that member does, and binds its written parameters to them on entry (D9 of
        // `generic-classes`, D13 of `shared-function-values`).
        let convention = match self.written_views.get(&path) {
            Some(_) => match f.receiver.as_ref().and(receiver_ty.as_ref()) {
                Some(Type::Class { id, .. } | Type::Interface { id, .. }) => self
                    .member_function_at(id, &f.name, f.span)
                    .map(|function| function.extension.symbol.ty())
                    .or_else(|| {
                        let prop_name = self.accessor.as_deref()?;
                        let super::classes::Member::Property(prop) =
                            self.classes.get(id)?.members.get(prop_name)?
                        else {
                            return None;
                        };
                        if f.name.ends_with(prism_ast::decl::SETTER_SUFFIX) {
                            prop.setter.as_ref().map(|e| e.symbol.ty())
                        } else {
                            prop.getter.as_ref().map(|e| e.symbol.ty())
                        }
                    }),
                _ => None,
            },
            None => None,
        };
        let (conventional_params, conventional_ret) = match &convention {
            Some(Type::Fn { params, ret, .. }) => (Some(params.clone()), Some((**ret).clone())),
            _ => (None, None),
        };
        let mut prologue: Vec<(String, prism_typed_tree::LocalId, Type, Type, Span)> = Vec::new();
        // Bind parameters in local scope. A default value is checked against its parameter type
        // before the parameter is bound, so it may refer to earlier parameters only.
        let mut parameters = Vec::new();
        for (index, p) in f.params.iter().enumerate() {
            let p_ty = self.parameter_type(p);
            // A vararg's elements are a `List`'s, so they have a word form (D12 of
            // `kotlin-collections`): `E4048` at the element type otherwise.
            if let Some(element) = p.is_vararg.then(|| p_ty.list_element()).flatten() {
                let element = element.clone();
                self.check_inferred_object_arguments(
                    &prism_typed_tree::NominalId::list_interface(),
                    &[element],
                    &[p.ty.span],
                );
            }
            let form_parameter = conventional_params
                .as_ref()
                .and_then(|params| params.get(index))
                .filter(|conventional| super::generic_members::crosses_form(conventional, &p_ty))
                .cloned();
            if let Some(form) = form_parameter {
                let sym = self.bind_local(
                    &format!("{}#word", p.name),
                    form.clone(),
                    Mutability::Val,
                    LocalKind::Parameter,
                    p.span,
                );
                let local = Self::local_of(&sym).expect("a bound local");
                self.builder.body_mut().parameters.push(local);
                self.builder.body_mut().defaults.push(None);
                prologue.push((p.name.clone(), local, form.clone(), p_ty.clone(), p.span));
                parameters.push((p.name.clone(), form));
                continue;
            }
            // A default value is evaluated as the call's argument, so it is borrowed like one.
            // Its generator only borrows `this` and the earlier parameters (D11 of
            // `borrowck-moves`).
            let inputs = (
                self.builder.body_mut().parameters.clone(),
                self.builder.closure_depth(),
            );
            let saved_inputs = self.default_inputs.replace(inputs);
            // A default's generator runs in the caller before the call, outside the callee's
            // groups, so it is never a composable context (D17 of `compose-transform`).
            self.push_compose_context(false);
            let saved_in_default = std::mem::replace(&mut self.in_default, true);
            let default_ty = p_ty.clone();
            let default = p.default_value.as_ref().map(|default| {
                self.with_consuming(true, |c| {
                    c.check_argument(default, &default_ty, Origin::Value)
                })
            });
            self.in_default = saved_in_default;
            self.pop_compose_context();
            self.default_inputs = saved_inputs;
            self.builder.body_mut().defaults.push(default);
            let sym = self.bind_local(
                &p.name,
                p_ty.clone(),
                Mutability::Val,
                LocalKind::Parameter,
                p.span,
            );
            let local = Self::local_of(&sym).expect("a bound local");
            let is_inline_param = f.is_inline
                && !p.is_vararg
                && p.inline_modifier == prism_ast::InlineModifier::None
                && p_ty.is_function_value();
            self.builder.body_mut().locals[local].is_inline_parameter = is_inline_param;
            self.builder.body_mut().parameters.push(local);
            self.define_local(sym);
            parameters.push((p.name.clone(), p_ty));
        }

        // The written parameters an override binds to its ABI-form parameters on entry.
        let mut prologue_statements = Vec::new();
        for (name, word, form_ty, written, span) in prologue {
            self.builder.use_local(word, span);
            let read = self.add(
                prism_typed_tree::ExpressionKind::Local(word),
                form_ty.clone(),
                span,
            );
            // A word of the class's own parameter is the word itself: moved out of the hidden
            // parameter, which nothing reads again, rather than shared and dropped with it.
            let value = if super::generic_members::is_class_word(&written)
                && form_ty == super::generic_members::nullable_any()
            {
                let moved = self.add(
                    prism_typed_tree::ExpressionKind::Move { place: read },
                    form_ty,
                    span,
                );
                let kind = prism_typed_tree::ExpressionKind::Coerce {
                    value: moved,
                    kind: prism_typed_tree::CoercionKind::Upcast,
                };
                self.add(kind, written.clone(), span)
            } else {
                self.read_from_form(read, &written, true, span)
            };
            let sym = self.bind_local(&name, written, Mutability::Val, LocalKind::Let, span);
            let local = Self::local_of(&sym).expect("a bound local");
            self.define_local(sym);
            prologue_statements.push(self.builder.add_statement(
                prism_typed_tree::StatementKind::Let {
                    local,
                    initializer: value,
                },
                span,
            ));
        }
        let declared_ret = f.return_type.as_ref().map(|t| self.lower_type(t)).or({
            if matches!(f.body, Some(FunctionBody::Block(_)) | None) {
                Some(Type::Unit)
            } else {
                None
            }
        });
        let prev_ret = self.current_expected_return.take();
        self.current_expected_return = declared_ret.clone();
        let erased_return = match (&conventional_ret, &declared_ret) {
            (Some(conventional), Some(written))
                if super::generic_members::crosses_form(conventional, written) =>
            {
                Some(conventional.clone())
            }
            _ => None,
        };
        let prev_erased_return = std::mem::replace(&mut self.erased_return, erased_return.clone());
        let prev_unit_without_return_type = std::mem::replace(
            &mut self.unit_without_return_type,
            f.return_type.is_none() && matches!(f.body, Some(FunctionBody::Block(_))),
        );

        let mut return_type = declared_ret.clone().unwrap_or(Type::Error);
        if let Some(body) = &f.body {
            let value = match body {
                FunctionBody::Block(block) => {
                    // The final expression of a non-`Unit` body is the returned value.
                    let origin = match &declared_ret {
                        Some(Type::Unit) | None => Origin::Value,
                        Some(_) => Origin::Return,
                    };
                    let block_id = self.with_origin(origin, |c| {
                        c.with_consuming(true, |c| c.check_block(block, declared_ret.as_ref()))
                    });
                    let block_ty = self.ty(block_id);
                    if let Some(expected) = &declared_ret {
                        // A `Unit` block body discards its final value (see `check_block`).
                        if expected != &Type::Unit
                            && !block_ty.is_assignable_in(expected, &self.types)
                        {
                            self.errors.push(TypeError::ReturnTypeMismatch {
                                expected: expected.clone(),
                                found: block_ty,
                                span: block.span,
                                help: None,
                            });
                        }
                    }
                    block_id
                }
                FunctionBody::Expr(expr) => {
                    let value = match (&declared_ret, &erased_return) {
                        (Some(expected), Some(erased)) => {
                            self.check_expr_in_form(expr, expected, erased, Origin::Return)
                        }
                        (Some(expected), None) => {
                            self.check_expr_at(expr, expected, Origin::Return)
                        }
                        (None, _) => self.with_consuming(true, |c| c.infer_expr(expr)),
                    };

                    if declared_ret.is_none() {
                        let expr_ty = self.ty(value);
                        return_type = expr_ty.clone();
                        let inferred = Type::Fn {
                            is_compose: f.is_compose,
                            receiver: false,
                            params: f.params.iter().map(|p| self.parameter_type(p)).collect(),
                            ret: Box::new(expr_ty),
                        };
                        if f.is_operator {
                            self.check_operator_result(f, &return_type);
                        }
                        match &receiver_ty {
                            Some(receiver_ty) => {
                                let mode =
                                    f.receiver.as_ref().map_or(ReceiverMode::Shared, |r| r.mode);
                                let name = operator_declarations::extension_name(
                                    &f.name,
                                    mode,
                                    f.is_operator,
                                );
                                // A member function's symbol is in its class's table.
                                if let Type::Class { id, .. } = receiver_ty {
                                    // Among the overloads of its name, the one declared here.
                                    let key = self.classes.get(id).and_then(|info| {
                                        let single = super::classes::function_key(&f.name);
                                        std::iter::once(&single)
                                            .chain(
                                                info.overloads.get(&f.name).into_iter().flatten(),
                                            )
                                            .find(|key| {
                                                matches!(info.members.get(*key),
                                                    Some(super::classes::Member::Function(member))
                                                        if member.span == f.span)
                                            })
                                            .cloned()
                                    });
                                    if let Some(super::classes::Member::Function(member)) = key
                                        .and_then(|key| {
                                            self.classes
                                                .get_mut(id)
                                                .and_then(|info| info.members.get_mut(&key))
                                        })
                                    {
                                        if let SymbolKind::Function { fn_type, .. } =
                                            &mut member.extension.symbol.kind
                                        {
                                            *fn_type = inferred.clone();
                                        }
                                    }
                                }
                                let key = (ReceiverKey::of(receiver_ty), name);
                                let context = f.context.as_ref().map(|c| self.lower_type(&c.ty));
                                if let Some(extension) = self
                                    .own_extensions
                                    .get_mut(&key)
                                    .and_then(|all| all.of_context_mut(&context, f.span))
                                {
                                    if let SymbolKind::Function { fn_type, .. } =
                                        &mut extension.symbol.kind
                                    {
                                        *fn_type = inferred;
                                    }
                                }
                            }
                            None => {
                                if let Some(SymbolKind::Function { fn_type, .. }) = self
                                    .env
                                    .own_function_mut(&f.name, f.span)
                                    .map(|symbol| &mut symbol.kind)
                                {
                                    *fn_type = inferred;
                                }
                            }
                        }
                    }
                    value
                }
            };
            // The prologue that unboxes/adapts the written parameters, and the result in ABI form.
            let mut value = value;
            if let Some(erased) = &erased_return {
                let value_span = self.builder.span_of(value);
                value = self.convert_to_form(value, erased, value_span);
                return_type = erased.clone();
            }
            if !prologue_statements.is_empty() {
                let ty = self.ty(value);
                value = self.add(
                    prism_typed_tree::ExpressionKind::Block {
                        statements: prologue_statements,
                        tail: Some(value),
                        close_brace: f.span,
                    },
                    ty,
                    f.span,
                );
            }
            self.builder.body_mut().value = Some(value);
        } else if let Some(erased) = erased_return {
            return_type = erased;
        }

        self.erased_return = prev_erased_return;
        self.current_expected_return = prev_ret;
        self.unit_without_return_type = prev_unit_without_return_type;
        self.pop_compose_context();
        self.env.exit_scope();
        self.class_scope = outer_class_scope;
        self.constructing = outer_constructing;
        self.accessor = outer_accessor;
        self.in_function = prev_in_func;
        self.context_candidates = outer_candidates;
        let explicit_groups = f.is_compose && f.has_explicit_groups();
        if explicit_groups {
            self.check_explicit_groups_body();
        }
        let receiver = f
            .receiver
            .as_ref()
            .zip(receiver_ty)
            .map(|(receiver, ty)| (receiver.mode, ty));
        let type_parameters = self.type_parameter_scope.clone();
        self.finish_body(previous, f.is_compose, f.span, |body| {
            Item::Function(FunctionItem {
                path,
                visibility: f.visibility,
                is_compose: f.is_compose,
                explicit_groups,
                type_parameters,
                receiver,
                context: f
                    .context
                    .as_ref()
                    .zip(context_ty)
                    .map(|(c, ty)| Box::new((c.name.clone(), ty))),
                parameters,
                default_inputs: declared_default_inputs(f)
                    .into_iter()
                    .map(|inputs| inputs.unwrap_or(prism_ast::DefaultInputs::ALL))
                    .collect(),
                return_type,
                body,
                span: f.span,
            })
        });
    }
}
