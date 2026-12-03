//! `@Weak` annotations: placement checks, target type validation, and smart-cast help
//! (`weak-references` D1–D5).
//!
//! `@Weak` is allowed in every file (not library-only, D5) on stored class properties and
//! non-delegated local `val`/`var` bindings whose type is a nullable class or interface with
//! identity (D2). Every invalid placement or target type is reported with `E4029`.
//!
//! Placement checking short-circuits immediately when `source_file.annotation_uses` contains no
//! `@Weak`, so files without `@Weak` pay zero AST traversal cost (D7).

use super::TypeChecker;
use crate::error::TypeError;
use crate::types::Type;
use prism_ast::class::{ClassDecl, ClassKind, ClassMember, PropertyDecl};
use prism_ast::decl::{
    Annotation, Declaration, FunctionBody, FunctionDecl, Param, WEAK_ANNOTATION,
};
use prism_ast::expr::{Expr, ExprKind, Pattern, PatternKind, TemplatePart, WhenPattern};
use prism_ast::module::SourceFile;
use prism_ast::statement::{Block, Statement, StatementKind};
use prism_ast::types::{Type as AstType, TypeKind};
use prism_ast::Span;
use prism_typed_tree::{ExpressionId, ExpressionKind};

const WEAK_PLACE_HELP: &str =
    "'@Weak' applies to a stored class property ('@Weak val parent: Node?') or a local variable ('@Weak val nav = navController')";

impl TypeChecker {
    /// Validates every `@Weak` placement and duplicate across `source_file` before
    /// `overridable_properties::with_accessors` synthesizes default accessors (`E4029`).
    ///
    /// Runs in O(1) when the file mentions no `@Weak` annotation.
    pub(super) fn check_weak_annotations(&mut self, source_file: &SourceFile) {
        if !source_file
            .annotation_uses
            .iter()
            .any(|annotation| annotation.name == WEAK_ANNOTATION)
        {
            return;
        }
        for declaration in &source_file.declarations {
            self.check_weak_declaration(declaration);
        }
    }

    /// Validates `@Weak` placement on a class or object expression's members.
    fn check_weak_class(&mut self, class: &ClassDecl) {
        self.reject_weak_in(
            &class.annotations,
            "a class or interface declaration cannot be '@Weak'",
        );
        for parameter in &class.type_parameters {
            if let Some(bound) = &parameter.upper_bound {
                self.check_weak_type_ast(bound);
            }
        }
        for supertype in &class.supertypes {
            self.check_weak_type_ast(&supertype.ty);
            if let Some(args) = &supertype.arguments {
                for arg in args {
                    self.check_weak_expr(&arg.value);
                }
            }
        }
        if let Some(constructor) = &class.constructor {
            for parameter in &constructor.params {
                if parameter.property.is_some() {
                    if class.kind.is_interface() {
                        self.reject_weak_in(
                            &parameter.param.annotations,
                            "'@Weak' cannot be used on an interface property: an interface holds no backing field",
                        );
                    } else {
                        self.reject_duplicate_weak(&parameter.param.annotations);
                    }
                } else {
                    self.reject_weak_in(
                        &parameter.param.annotations,
                        "'@Weak' applies only to a class property or a local variable, not a plain constructor parameter",
                    );
                }
                self.check_weak_type_ast(&parameter.param.ty);
                if let Some(default) = &parameter.param.default_value {
                    self.check_weak_expr(default);
                }
            }
        }
        if let Some(entries) = &class.entries {
            for entry in entries {
                if let Some(args) = &entry.arguments {
                    for arg in args {
                        self.check_weak_expr(&arg.value);
                    }
                }
            }
        }
        self.check_weak_members(&class.members, class.kind);
    }

    fn check_weak_members(&mut self, members: &[ClassMember], kind: ClassKind) {
        for member in members {
            match member {
                ClassMember::Property(property) => self.check_weak_property(property, kind),
                ClassMember::Init(init) => self.check_weak_block(&init.block),
                ClassMember::Function(function) => {
                    self.reject_weak_in(
                        &function.function.annotations,
                        "'@Weak' does not apply to a function",
                    );
                    self.check_weak_function_parts(&function.function);
                }
                ClassMember::Constructor(constructor) => {
                    self.reject_weak_in(
                        &constructor.annotations,
                        "'@Weak' does not apply to a constructor",
                    );
                    for param in &constructor.params {
                        self.check_weak_param(param);
                    }
                    if let Some((args, _)) = &constructor.delegation {
                        for arg in args {
                            self.check_weak_expr(&arg.value);
                        }
                    }
                    if let Some(body) = &constructor.body {
                        self.check_weak_block(body);
                    }
                }
                ClassMember::Class(nested) => self.check_weak_class(nested),
            }
        }
    }

    fn check_weak_property(&mut self, property: &PropertyDecl, kind: ClassKind) {
        if kind.is_interface() {
            self.reject_weak_in(
                &property.annotations,
                "'@Weak' cannot be used on an interface property: an interface holds no backing field",
            );
        } else if property.modifiers.is_abstract {
            self.reject_weak_in(
                &property.annotations,
                "'@Weak' cannot be used on an 'abstract' property: it has no backing field",
            );
        } else if property.is_const {
            self.reject_weak_in(
                &property.annotations,
                "'@Weak' cannot be used on a 'const val' property",
            );
        } else if property.delegate.is_some() {
            self.reject_weak_in(
                &property.annotations,
                "'@Weak' cannot be used on a delegated property ('by')",
            );
        } else if property.getter.is_some() || property.written_setter().is_some() {
            self.reject_weak_in(
                &property.annotations,
                "'@Weak' cannot be used on a property with a custom getter or setter",
            );
        } else {
            self.reject_duplicate_weak(&property.annotations);
        }

        if let Some(ty) = &property.ty {
            self.check_weak_type_ast(ty);
        }
        if let Some(initializer) = &property.initializer {
            self.check_weak_expr(initializer);
        }
        if let Some(delegate) = &property.delegate {
            self.check_weak_expr(&delegate.expr);
        }
        if let Some(getter) = &property.getter {
            self.reject_weak_in(&getter.annotations, "'@Weak' does not apply to a getter");
            self.check_weak_function_body(&getter.body);
        }
        if let Some(setter) = property.written_setter() {
            self.reject_weak_in(&setter.annotations, "'@Weak' does not apply to a setter");
            if let Some(ty) = &setter.parameter_type {
                self.check_weak_type_ast(ty);
            }
            self.check_weak_function_body(&setter.body);
        }
    }

    fn check_weak_declaration(&mut self, declaration: &Declaration) {
        match declaration {
            Declaration::Function(function) => {
                self.reject_weak_in(
                    &function.annotations,
                    "'@Weak' does not apply to a function",
                );
                self.check_weak_function_parts(function);
            }
            Declaration::Struct(structure) => {
                self.reject_weak_in(&structure.annotations, "'@Weak' does not apply to a struct");
                for parameter in &structure.type_parameters {
                    if let Some(bound) = &parameter.upper_bound {
                        self.check_weak_type_ast(bound);
                    }
                }
                for field in &structure.fields {
                    self.reject_weak_in(
                        &field.annotations,
                        "'@Weak' applies to a class property or a local variable, not a struct field",
                    );
                    self.check_weak_type_ast(&field.ty);
                    if let Some(default) = &field.default {
                        self.check_weak_expr(default);
                    }
                }
            }
            Declaration::Enum(enumeration) => {
                self.reject_weak_in(
                    &enumeration.annotations,
                    "'@Weak' does not apply to an enum",
                );
                for parameter in &enumeration.type_parameters {
                    if let Some(bound) = &parameter.upper_bound {
                        self.check_weak_type_ast(bound);
                    }
                }
                for variant in &enumeration.variants {
                    for payload in &variant.fields {
                        self.check_weak_type_ast(payload);
                    }
                }
                if let Some(class) = &enumeration.class_form {
                    self.check_weak_class(class);
                }
            }
            Declaration::Var(var) => {
                self.reject_weak_in(
                    &var.annotations,
                    "'@Weak' applies only to a class property or a local variable, not a top-level 'val'",
                );
                if let Some(ty) = &var.ty {
                    self.check_weak_type_ast(ty);
                }
                self.check_weak_expr(&var.initializer);
            }
            Declaration::ExtensionProperty(property) => {
                self.reject_weak_in(
                    &property.annotations,
                    "'@Weak' applies only to a stored class property or a local variable, not an extension property",
                );
                for parameter in &property.type_parameters {
                    if let Some(bound) = &parameter.upper_bound {
                        self.check_weak_type_ast(bound);
                    }
                }
                self.check_weak_type_ast(&property.receiver);
                self.check_weak_type_ast(&property.ty);
                if let Some(getter) = &property.getter {
                    self.reject_weak_in(&getter.annotations, "'@Weak' does not apply to a getter");
                    self.check_weak_function_body(&getter.body);
                }
                if let Some(setter) = &property.setter {
                    self.reject_weak_in(&setter.annotations, "'@Weak' does not apply to a setter");
                    if let Some(ty) = &setter.parameter_type {
                        self.check_weak_type_ast(ty);
                    }
                    self.check_weak_function_body(&setter.body);
                }
            }
            Declaration::Class(class) => self.check_weak_class(class),
        }
    }

    fn check_weak_function_parts(&mut self, function: &FunctionDecl) {
        for parameter in &function.type_parameters {
            if let Some(bound) = &parameter.upper_bound {
                self.check_weak_type_ast(bound);
            }
        }
        if let Some(context) = &function.context {
            self.check_weak_type_ast(&context.ty);
        }
        if let Some(receiver) = &function.receiver {
            self.check_weak_type_ast(&receiver.ty);
        }
        for param in &function.params {
            self.check_weak_param(param);
        }
        if let Some(return_type) = &function.return_type {
            self.check_weak_type_ast(return_type);
        }
        if let Some(body) = &function.body {
            self.check_weak_function_body(body);
        }
    }

    fn check_weak_param(&mut self, param: &Param) {
        self.reject_weak_in(
            &param.annotations,
            "'@Weak' applies only to a class property or a local variable, not a parameter",
        );
        self.check_weak_type_ast(&param.ty);
        if let Some(default) = &param.default_value {
            self.check_weak_expr(default);
        }
    }

    fn check_weak_function_body(&mut self, body: &FunctionBody) {
        match body {
            FunctionBody::Block(block) => self.check_weak_block(block),
            FunctionBody::Expr(expr) => self.check_weak_expr(expr),
        }
    }

    fn check_weak_block(&mut self, block: &Block) {
        for statement in &block.statements {
            self.check_weak_statement(statement);
        }
        if let Some(tail) = &block.tail {
            self.check_weak_expr(tail);
        }
    }

    fn check_weak_statement(&mut self, statement: &Statement) {
        match &statement.kind {
            StatementKind::Local {
                ty,
                initializer,
                delegate,
                ..
            } => {
                if delegate.is_some() {
                    self.reject_weak_in(
                        &statement.annotations,
                        "'@Weak' cannot be used on a delegated local variable ('by')",
                    );
                } else {
                    self.reject_duplicate_weak(&statement.annotations);
                }
                if let Some(ty) = ty {
                    self.check_weak_type_ast(ty);
                }
                self.check_weak_expr(initializer);
            }
            StatementKind::Destructure {
                entries,
                initializer,
                ..
            } => {
                self.reject_weak_in(
                    &statement.annotations,
                    "'@Weak' cannot be used on a destructuring declaration",
                );
                for entry in entries {
                    if let Some(ty) = &entry.ty {
                        self.check_weak_type_ast(ty);
                    }
                }
                self.check_weak_expr(initializer);
            }
            StatementKind::Assign { target, value }
            | StatementKind::CompoundAssign { target, value, .. } => {
                self.reject_weak_in(
                    &statement.annotations,
                    "'@Weak' does not apply to an assignment statement",
                );
                self.check_weak_expr(target);
                self.check_weak_expr(value);
            }
            StatementKind::Expression(expr) => {
                self.reject_weak_in(
                    &statement.annotations,
                    "'@Weak' applies only to a class property or a local variable",
                );
                self.check_weak_expr(expr);
            }
            StatementKind::While { condition, body } => {
                self.reject_weak_in(&statement.annotations, "'@Weak' does not apply to a loop");
                self.check_weak_expr(condition);
                self.check_weak_block(body);
            }
            StatementKind::DoWhile { body, condition } => {
                self.reject_weak_in(&statement.annotations, "'@Weak' does not apply to a loop");
                self.check_weak_block(body);
                self.check_weak_expr(condition);
            }
            StatementKind::For {
                iterable,
                body,
                destructured,
                ..
            } => {
                self.reject_weak_in(&statement.annotations, "'@Weak' does not apply to a loop");
                self.check_weak_expr(iterable);
                if let Some(entries) = destructured {
                    for entry in entries {
                        if let Some(ty) = &entry.ty {
                            self.check_weak_type_ast(ty);
                        }
                    }
                }
                self.check_weak_block(body);
            }
        }
    }

    fn check_weak_expr(&mut self, expr: &Expr) {
        self.reject_weak_in(
            expr.annotations(),
            "'@Weak' applies only to a class property or a local variable",
        );
        match &expr.kind {
            ExprKind::Literal(_)
            | ExprKind::Ident(_)
            | ExprKind::This
            | ExprKind::Super { .. }
            | ExprKind::Break
            | ExprKind::Continue => {}
            ExprKind::Object(object) => {
                for supertype in &object.supertypes {
                    self.check_weak_type_ast(&supertype.ty);
                    if let Some(args) = &supertype.arguments {
                        for arg in args {
                            self.check_weak_expr(&arg.value);
                        }
                    }
                }
                self.check_weak_members(&object.members, ClassKind::Class);
            }
            ExprKind::Binary { left, right, .. } => {
                self.check_weak_expr(left);
                self.check_weak_expr(right);
            }
            ExprKind::Unary { expr: inner, .. } => self.check_weak_expr(inner),
            ExprKind::Call {
                callee,
                type_arguments,
                args,
            } => {
                self.check_weak_expr(callee);
                for ty in type_arguments {
                    self.check_weak_type_ast(ty);
                }
                for arg in args {
                    self.check_weak_expr(&arg.value);
                }
            }
            ExprKind::MemberAccess { target, .. } => self.check_weak_expr(target),
            ExprKind::Block(block) => self.check_weak_block(block),
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.check_weak_expr(cond);
                self.check_weak_expr(then_branch);
                if let Some(else_branch) = else_branch {
                    self.check_weak_expr(else_branch);
                }
            }
            ExprKind::When {
                subject,
                target,
                branches,
            } => {
                if let Some(subject) = subject {
                    if let Some(ty) = &subject.ty {
                        self.check_weak_type_ast(ty);
                    }
                }
                if let Some(target) = target {
                    self.check_weak_expr(target);
                }
                for branch in branches {
                    for pattern in &branch.patterns {
                        if let WhenPattern::Pattern(pattern) = pattern {
                            self.check_weak_pattern(pattern);
                        }
                    }
                    if let Some(guard) = &branch.guard {
                        self.check_weak_expr(guard);
                    }
                    self.check_weak_expr(&branch.body);
                }
            }
            ExprKind::Return(_, value) => {
                if let Some(value) = value {
                    self.check_weak_expr(value);
                }
            }
            ExprKind::Throw(value) => self.check_weak_expr(value),
            ExprKind::Try {
                body,
                catches,
                finally,
            } => {
                self.check_weak_block(body);
                for clause in catches {
                    self.check_weak_type_ast(&clause.ty);
                    self.check_weak_block(&clause.body);
                }
                if let Some(finally) = finally {
                    self.check_weak_block(finally);
                }
            }
            ExprKind::Closure { params, body, .. } => {
                for param in params {
                    if let Some(ty) = &param.ty {
                        self.check_weak_type_ast(ty);
                    }
                    if let Some(entries) = &param.destructured {
                        for entry in entries {
                            if let Some(ty) = &entry.ty {
                                self.check_weak_type_ast(ty);
                            }
                        }
                    }
                }
                self.check_weak_block(body);
            }
            ExprKind::Index { target, indices } => {
                self.check_weak_expr(target);
                for index in indices {
                    self.check_weak_expr(index);
                }
            }
            ExprKind::Template(parts) => {
                for part in parts {
                    if let TemplatePart::Expression(expr) = part {
                        self.check_weak_expr(expr);
                    }
                }
            }
            ExprKind::Increment { target, .. } => self.check_weak_expr(target),
            ExprKind::TypeTest {
                expr: inner, ty, ..
            }
            | ExprKind::Cast {
                expr: inner, ty, ..
            } => {
                self.check_weak_expr(inner);
                self.check_weak_type_ast(ty);
            }
        }
    }

    fn check_weak_pattern(&mut self, pattern: &Pattern) {
        match &pattern.kind {
            PatternKind::Wildcard | PatternKind::Binding { .. } => {}
            PatternKind::Constructor { callee, arguments } => {
                self.check_weak_expr(callee);
                for arg in arguments {
                    self.check_weak_pattern(&arg.pattern);
                }
            }
            PatternKind::Value(expr) => self.check_weak_expr(expr),
            PatternKind::InRange { start, end, .. } => {
                self.check_weak_expr(start);
                self.check_weak_expr(end);
            }
            PatternKind::IsType { ty, .. } => self.check_weak_type_ast(ty),
            PatternKind::In { collection, .. } => self.check_weak_expr(collection),
        }
    }

    fn check_weak_type_ast(&mut self, ty: &AstType) {
        self.reject_weak_in(
            &ty.annotations,
            "'@Weak' applies to a property or local declaration, not a type",
        );
        match &ty.kind {
            TypeKind::Named { type_args, .. } => {
                for arg in type_args {
                    self.check_weak_type_ast(arg);
                }
            }
            TypeKind::Nullable(inner) | TypeKind::Reference { inner, .. } => {
                self.check_weak_type_ast(inner);
            }
            TypeKind::Function {
                receiver,
                params,
                return_type,
                ..
            } => {
                if let Some(receiver) = receiver {
                    self.check_weak_type_ast(&receiver.ty);
                }
                for param in params {
                    self.check_weak_type_ast(param);
                }
                self.check_weak_type_ast(return_type);
            }
            TypeKind::Unit | TypeKind::Star => {}
        }
    }

    fn reject_weak_in(&mut self, annotations: &[Annotation], message: &str) {
        for annotation in annotations {
            if annotation.name == WEAK_ANNOTATION {
                self.errors.push(TypeError::InvalidLibraryDeclaration {
                    message: message.to_string(),
                    help: Some(WEAK_PLACE_HELP.to_string()),
                    span: annotation.span,
                });
            }
        }
    }

    fn reject_duplicate_weak(&mut self, annotations: &[Annotation]) {
        let mut seen = false;
        for annotation in annotations {
            if annotation.name == WEAK_ANNOTATION {
                if seen {
                    self.errors.push(TypeError::InvalidLibraryDeclaration {
                        message: "'@Weak' is written twice".to_string(),
                        help: Some("write '@Weak' once".to_string()),
                        span: annotation.span,
                    });
                }
                seen = true;
            }
        }
    }

    /// Returns `None` if `inner` is a valid non-nullable target type for `@Weak` (a class with
    /// identity or an interface), or `Some((message, help))` explaining why `full_ty` cannot be
    /// weak (`weak-references` D2).
    fn weak_inner_problem(&self, inner: &Type, full_ty: &Type) -> Option<(String, String)> {
        match inner {
            Type::Error => None,
            Type::Interface { .. } => None,
            Type::Class { id, .. } => {
                let only_vals = self
                    .types
                    .class(id)
                    .and_then(|class| class.data.as_ref())
                    .is_some_and(|data| data.only_val_properties);
                if only_vals {
                    Some((
                        format!(
                            "'@Weak' cannot hold '{}': a data class of only 'val' properties has no identity",
                            full_ty
                        ),
                        "a weak reference names an object with an identity (a nullable class with identity or interface)".to_string(),
                    ))
                } else {
                    None
                }
            }
            Type::Nothing => Some((
                "'@Weak' cannot infer a target type from 'null'".to_string(),
                "declare a nullable class or interface type, as in '@Weak var target: MyClass? = null' — a weak reference names an object with an identity".to_string(),
            )),
            Type::Any => Some((
                "'@Weak' cannot hold 'Any?': 'Any' may hold a number or string without an identity"
                    .to_string(),
                "a weak reference names an object with an identity (a nullable class or interface); for a generic weak holder use 'WeakReference<T>' from '/prism/core/weak_reference'".to_string(),
            )),
            Type::Parameter(_) => Some((
                format!(
                    "'@Weak' cannot hold '{}': a type parameter may be instantiated with a type without an identity",
                    full_ty
                ),
                "a weak reference names an object with an identity (a nullable class or interface); for a generic weak holder use 'WeakReference<T>' from '/prism/core/weak_reference'".to_string(),
            )),
            _ => Some((
                format!(
                    "'@Weak' cannot hold '{}': a weak reference names an object with an identity",
                    full_ty
                ),
                "use a nullable class or interface type with identity; numbers, strings, functions, structs, enums and 'val'-only data classes cannot be weak".to_string(),
            )),
        }
    }

    /// Validates an explicitly declared `@Weak` property or local type (`weak-references` D2),
    /// reporting `E4029` when invalid. Returns `true` if valid (or `Type::Error`).
    pub(super) fn check_weak_type(&mut self, ty: &Type, span: Span) -> bool {
        match ty {
            Type::Error => true,
            Type::Nullable(inner) => match self.weak_inner_problem(inner, ty) {
                None => true,
                Some((message, help)) => {
                    self.errors.push(TypeError::InvalidLibraryDeclaration {
                        message,
                        help: Some(help),
                        span,
                    });
                    false
                }
            },
            other => {
                let help = if self
                    .weak_inner_problem(other, &other.clone().nullable())
                    .is_none()
                {
                    format!(
                        "make the type nullable ('{}?') — a weak reference names an object with an identity (a nullable class or interface)",
                        other
                    )
                } else {
                    "a weak reference names an object with an identity (a nullable class or interface)".to_string()
                };
                self.errors.push(TypeError::InvalidLibraryDeclaration {
                    message: format!(
                        "'@Weak' requires a nullable type, since the target may be gone when read (found '{}')",
                        other
                    ),
                    help: Some(help),
                    span,
                });
                false
            }
        }
    }

    /// Infers the type of an unannotated `@Weak` local or private property from its initializer
    /// type (`weak-references` D3): widens a valid non-nullable class or interface target `T` to
    /// `T?`, validates a nullable `T?`, and reports `E4029` (when `report`) for any other type.
    pub(super) fn infer_weak_type(&mut self, ty: Type, span: Span, report: bool) -> Type {
        match ty {
            Type::Error => Type::Error,
            Type::Nullable(_) => {
                if report {
                    self.check_weak_type(&ty, span);
                }
                ty
            }
            other => {
                let nullable = other.clone().nullable();
                if self.weak_inner_problem(&other, &nullable).is_none() {
                    nullable
                } else {
                    if report {
                        self.check_weak_type(&nullable, span);
                    }
                    other
                }
            }
        }
    }

    /// Whether the assignment target place `id` writes to a `@Weak` local or `@Weak` class
    /// property storage slot.
    pub(super) fn is_weak_target(&self, id: ExpressionId) -> bool {
        match self.builder.kind(id) {
            ExpressionKind::Local(local) => self.builder.body().locals[*local].is_weak,
            ExpressionKind::Field { base, index, .. } => match self.builder.type_of(*base) {
                Type::Struct { id, .. } => self.types.is_weak_property(id, *index),
                _ => false,
            },
            _ => false,
        }
    }

    /// Formats the smart-cast help for a `@Weak` property or local read (`weak-references` D2):
    /// always names both `val p = <name> ?: return` and `<name>?.<member>` (or `<name>?.`).
    pub(super) fn weak_smart_cast_help(name: &str, member: Option<&str>) -> String {
        match member {
            Some(member) => format!(
                "'{}' is a '@Weak' reference and is not smart cast, since its target may be gone by the next read; hold it in a 'val' ('val p = {} ?: return') or use '{}?.{}'",
                name, name, name, member
            ),
            None => format!(
                "'{}' is a '@Weak' reference and is not smart cast, since its target may be gone by the next read; hold it in a 'val' ('val p = {} ?: return') or use '{}?.'",
                name, name, name
            ),
        }
    }
}
