//! Object expressions and SAM conversion (D18 of `interfaces-and-inheritance`).
//!
//! An object expression declares a final class of its file and constructs one object of it.
//! The class is a [`ClassDecl`] the checker writes where the expression is checked, named
//! `<enclosing declaration>#object<index>` and nested in the class whose body encloses the
//! expression, whose private members its bodies then see, as in Kotlin. It has the
//! expression's supertypes and members, and a primary constructor whose parameters are the
//! expression's captures. Its members are registered at once, so that the expression's type
//! has them, and its bodies are checked after the file's, in the module's scope, as any
//! class's.
//!
//! What the members capture is found by one walk of them over the names they bind:
//!
//! - a name the enclosing scope binds to a local is that local, since Kotlin resolves a local
//!   before any member of an implicit receiver: it is captured into a private `val` named
//!   `<name>@capture`, and its uses in the members are renamed to that property, which no other
//!   receiver can have;
//! - a name that is no local and no member of the object, and that an enclosing receiver has,
//!   captures that receiver into `this@outer<position>`. In the object's bodies such a name is
//!   resolved on the captured receivers after every receiver in scope
//!   ([`TypeChecker::outer_receiver_member`]).
//!
//! Each capture is an argument of the constructor, taken as a closure that owns its captures
//! takes it: a class or interface value shared, a `Copy` value copied, anything else moved;
//! a captured `var` is `E4028`. The constructor stores the captures before it runs the
//! superclass's initializer, so that an override the superclass calls sees them.
//!
//! SAM conversion writes an object expression: `Name { lambda }`, `Name(lambda)` and a lambda
//! where a `fun interface` is expected implement its one abstract function with the lambda's
//! body; `Name(function value)` captures the value and calls it.
//!
//! The walk is linear in the expression's members; an object expression nested in another is
//! walked once per enclosing one.

use super::{TypeChecker, THIS};
use crate::error::{CaptureRefusal, TypeError};
use crate::scope::{Mutability, SymbolKind};
use crate::types::{NominalId, Type};
use prism_ast::{
    Block, CallArg, ClassDecl, ClassKind, ClassMember, ClosureParameter, ConstructorParam,
    Declaration, Expr, ExprKind, FunctionBody, FunctionDecl, MemberFunction, Modifiers, ObjectExpr,
    Param, PatternKind, PrimaryConstructor, PropertyModifier, SourceFile, Span, Statement,
    StatementKind, Supertype, TemplatePart, Visibility, WhenPattern,
};
use prism_typed_tree::{CaptureMode, ExpressionId, OwnershipReason, OwnershipReasonKind};

/// The suffix of the property that holds a captured local.
const CAPTURE_SUFFIX: &str = "@capture";

/// The suffix of the hidden `val` property holding a captured delegated local's delegate.
const DELEGATE_CAPTURE_SUFFIX: &str = "#delegate@capture";

/// The prefix of the property that holds a captured enclosing receiver.
const OUTER_PREFIX: &str = "this@outer";

/// The property that holds the function value of `Name(f)`.
const FUNCTION_CAPTURE: &str = "function@capture";

/// How one constructor argument of an object class is supplied at construction time.
#[derive(Debug, Clone)]
enum CaptureSource {
    /// Read an ordinary local, receiver, or enclosing capture field by name.
    Name(String),
    /// Read the hidden delegate local (`$delegate_<name>`) of an enclosing delegated local,
    /// without invoking `getValue` at object construction time (`property-delegation` D3).
    DelegatedLocal(String),
    /// The converted function value of `Name(f)`.
    Function,
}

/// A class an object expression or a SAM conversion declared.
#[derive(Debug, Clone)]
pub(super) struct ObjectClass {
    pub(super) id: NominalId,
    /// The declaration, accessors given, checked after the file's bodies.
    pub(super) declaration: ClassDecl,
    /// What each constructor parameter is given, in order.
    sources: Vec<CaptureSource>,
    /// The type arguments it is constructed with: the enclosing generic function's type
    /// parameters that became its own (D12 of `generic-classes`), by name.
    type_arguments: Vec<prism_ast::Type>,
}

/// Metadata for a captured delegated local whose hidden delegate is stored in a `val` property
/// on the object class (`<name>#delegate@capture`) and accessed through a synthetic private
/// delegated property (`<name>@capture`).
#[derive(Debug, Clone)]
struct CapturedDelegated {
    alias_property: String,
    info: super::delegation::DelegatedPropertyInfo,
}

/// A capture, as the walk finds it.
struct Capture {
    /// The local's name, or the receiver's binding (`this`, `this#1`), or the enclosing delegate
    /// capture field for a nested object expression.
    source: String,
    /// Whether `source` names a delegated local in the enclosing function/lambda (whose hidden
    /// delegate local must be passed directly at construction).
    source_is_delegated_local: bool,
    /// Whether this capture stands for an eager read of a delegated local in supertype
    /// constructor arguments (distinct from a delegate capture in member bodies).
    supertype_delegated: bool,
    property: String,
    ty: Type,
    is_var: bool,
    is_weak: bool,
    /// The receiver's position among those in scope, for a captured receiver.
    receiver: Option<usize>,
    /// Whether a member or an initializer reads it, which makes it a property; otherwise only
    /// the supertype's arguments do.
    stored: bool,
    /// Set when capturing the hidden delegate of a delegated local (or an enclosing object's
    /// captured delegated local) for member bodies.
    delegated: Option<CapturedDelegated>,
    span: Span,
}

/// What a dump says of a property that holds a capture.
#[derive(Debug, Clone)]
pub(super) struct CaptureRecord {
    pub(super) property: String,
    pub(super) source: String,
    pub(super) mode: CaptureMode,
}

/// Rewrites, in the code of `members` (not in the object expressions and classes they hold),
/// each use of one of `names` that nothing there binds as `this.<name>`: what makes a
/// constructor parameter that is also an open property read as the property in the class's
/// initializers, as Kotlin resolves it (D14 of `interfaces-and-inheritance`).
pub(super) fn read_as_properties(members: &mut [ClassMember], names: &[String]) {
    let mut visit = |name: &mut String, span: Span, _: bool| {
        names
            .contains(name)
            .then(|| member_access(Expr::new(ExprKind::This, span), name, span))
    };
    let mut walk = FreeNames {
        scopes: vec![Vec::new()],
        in_supertype_arguments: false,
        visit: &mut visit,
        superclasses: Vec::new(),
        own_code_only: true,
        object_depth: 0,
    };
    walk.members(members);
}

/// The walk over an object expression's members: every name they use and do not bind, given to
/// `visit` with whether it is read in the supertype's arguments, which may rename it or give
/// the expression that replaces it.
struct FreeNames<'v> {
    scopes: Vec<Vec<String>>,
    in_supertype_arguments: bool,
    visit: &'v mut dyn FnMut(&mut String, Span, bool) -> Option<Expr>,
    /// The superclass of each object expression walked, as written.
    superclasses: Vec<prism_ast::Type>,
    /// Whether names are visited only in the walked members' own code, not in the object
    /// expressions and nested classes they hold, whose `this` is another object.
    own_code_only: bool,
    /// How many object expressions the walk is in.
    object_depth: usize,
}

impl FreeNames<'_> {
    fn is_bound(&self, name: &str) -> bool {
        self.scopes
            .iter()
            .any(|scope| scope.iter().any(|bound| bound == name))
    }

    fn bind(&mut self, name: &str) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.push(name.to_string());
        }
    }

    fn scoped(&mut self, walk: impl FnOnce(&mut Self)) {
        self.scopes.push(Vec::new());
        walk(self);
        self.scopes.pop();
    }

    fn object(&mut self, object: &mut ObjectExpr) {
        self.superclasses.extend(
            object
                .supertypes
                .iter()
                .filter(|supertype| supertype.arguments.is_some())
                .map(|supertype| supertype.ty.clone()),
        );
        // A nested object expression is code of the enclosing one: its supertype's arguments
        // and members both run where it is made, in a member of the enclosing object (or in
        // its supertype's arguments), so they keep the flag of where they are written.
        self.object_depth += 1;
        for supertype in &mut object.supertypes {
            for argument in supertype.arguments.iter_mut().flatten() {
                self.expression(&mut argument.value);
            }
        }
        self.members(&mut object.members);
        self.object_depth -= 1;
    }

    /// Every declaration of a file.
    fn declarations(&mut self, declarations: &mut [Declaration]) {
        for declaration in declarations {
            match declaration {
                Declaration::Function(function) => self.function(function),
                Declaration::Var(value) => self.expression(&mut value.initializer),
                Declaration::Class(class) => {
                    for supertype in &mut class.supertypes {
                        for argument in supertype.arguments.iter_mut().flatten() {
                            self.expression(&mut argument.value);
                        }
                    }
                    for parameter in class
                        .constructor
                        .iter_mut()
                        .flat_map(|constructor| constructor.params.iter_mut())
                    {
                        if let Some(default) = &mut parameter.param.default_value {
                            self.expression(default);
                        }
                    }
                    self.members(&mut class.members);
                }
                Declaration::ExtensionProperty(property) => {
                    if let Some(getter) = &mut property.getter {
                        self.function_body(&mut getter.body);
                    }
                    if let Some(setter) = &mut property.setter {
                        self.function_body(&mut setter.body);
                    }
                }
                Declaration::Struct(declaration) => {
                    for field in &mut declaration.fields {
                        if let Some(default) = &mut field.default {
                            self.expression(default);
                        }
                    }
                }
                Declaration::Enum(_) => {}
            }
        }
    }

    fn members(&mut self, members: &mut [ClassMember]) {
        for member in members {
            match member {
                ClassMember::Property(property) => {
                    if let Some(initializer) = &mut property.initializer {
                        self.expression(initializer);
                    }
                    if let Some(delegate) = &mut property.delegate {
                        self.expression(&mut delegate.expr);
                    }
                    if let Some(getter) = &mut property.getter {
                        self.scoped(|walk| {
                            walk.bind("field");
                            walk.function_body(&mut getter.body);
                        });
                    }
                    if let Some(setter) = property
                        .setter
                        .as_mut()
                        .and_then(|setter| setter.setter.as_mut())
                    {
                        self.scoped(|walk| {
                            walk.bind("field");
                            walk.bind(&setter.parameter);
                            walk.function_body(&mut setter.body);
                        });
                    }
                }
                ClassMember::Init(init) => self.scoped(|walk| walk.block(&mut init.block)),
                ClassMember::Function(function) => self.function(&mut function.function),
                ClassMember::Constructor(constructor) => self.scoped(|walk| {
                    for param in &mut constructor.params {
                        if let Some(default) = &mut param.default_value {
                            walk.expression(default);
                        }
                        walk.bind(&param.name);
                    }
                    if let Some(body) = &mut constructor.body {
                        walk.block(body);
                    }
                }),
                // Rejected in an object's body; walked for the object expressions of a file.
                ClassMember::Class(class) if !self.own_code_only => {
                    self.members(&mut class.members)
                }
                ClassMember::Class(_) => {}
            }
        }
    }

    fn function(&mut self, function: &mut FunctionDecl) {
        self.scoped(|walk| {
            for param in &mut function.params {
                if let Some(default) = &mut param.default_value {
                    walk.expression(default);
                }
                walk.bind(&param.name);
            }
            if let Some(body) = &mut function.body {
                walk.function_body(body);
            }
        });
    }

    fn function_body(&mut self, body: &mut FunctionBody) {
        match body {
            FunctionBody::Block(block) => self.block(block),
            FunctionBody::Expr(expression) => self.expression(expression),
        }
    }

    /// A block's statements and tail, in a scope of their own.
    fn block(&mut self, block: &mut Block) {
        self.scoped(|walk| {
            for statement in &mut block.statements {
                walk.statement(statement);
            }
            if let Some(tail) = &mut block.tail {
                walk.expression(tail);
            }
        });
    }

    fn statement(&mut self, statement: &mut Statement) {
        match &mut statement.kind {
            StatementKind::Local {
                name, initializer, ..
            } => {
                self.expression(initializer);
                let name = name.clone();
                self.bind(&name);
            }
            StatementKind::Destructure {
                entries,
                initializer,
                ..
            } => {
                self.expression(initializer);
                let names: Vec<String> = entries.iter().map(|entry| entry.name.clone()).collect();
                for name in names {
                    self.bind(&name);
                }
            }
            StatementKind::Assign { target, value }
            | StatementKind::CompoundAssign { target, value, .. } => {
                self.expression(target);
                self.expression(value);
            }
            StatementKind::Expression(expression) => self.expression(expression),
            StatementKind::While { condition, body } => {
                self.expression(condition);
                self.block(body);
            }
            StatementKind::DoWhile { body, condition } => {
                // The condition sees the body's top-level locals.
                self.scoped(|walk| {
                    for statement in &mut body.statements {
                        walk.statement(statement);
                    }
                    if let Some(tail) = &mut body.tail {
                        walk.expression(tail);
                    }
                    walk.expression(condition);
                });
            }
            StatementKind::For {
                variable,
                iterable,
                body,
                ..
            } => {
                self.expression(iterable);
                let variable = variable.clone();
                self.scoped(|walk| {
                    walk.bind(&variable);
                    walk.block(body);
                });
            }
        }
    }

    fn pattern(&mut self, pattern: &mut prism_ast::Pattern) {
        match &mut pattern.kind {
            PatternKind::Wildcard => {}
            PatternKind::Binding { name, .. } => {
                let name = name.clone();
                self.bind(&name);
            }
            // The callee names a variant or a struct, never a local.
            PatternKind::Constructor { arguments, .. } => {
                for argument in arguments {
                    self.pattern(&mut argument.pattern);
                }
            }
            PatternKind::Value(value) => self.expression(value),
            PatternKind::In { collection, .. } => self.expression(collection),
            PatternKind::IsType { .. } => {}
            PatternKind::InRange { start, end, .. } => {
                self.expression(start);
                self.expression(end);
            }
        }
    }

    fn expression(&mut self, expression: &mut Expr) {
        let span = expression.span;
        match &mut expression.kind {
            ExprKind::Literal(_)
            | ExprKind::This
            | ExprKind::Super { .. }
            | ExprKind::Break
            | ExprKind::Continue => {}
            ExprKind::Ident(name) => {
                if !self.is_bound(name) && !(self.own_code_only && self.object_depth > 0) {
                    let in_supertype_arguments = self.in_supertype_arguments;
                    if let Some(replacement) = (self.visit)(name, span, in_supertype_arguments) {
                        *expression = replacement;
                    }
                }
            }
            ExprKind::Object(object) => self.object(object),
            ExprKind::Binary { left, right, .. } => {
                self.expression(left);
                self.expression(right);
            }
            ExprKind::Unary { expr, .. }
            | ExprKind::TypeTest { expr, .. }
            | ExprKind::Cast { expr, .. } => self.expression(expr),
            ExprKind::Call { callee, args, .. } => {
                self.expression(callee);
                for argument in args {
                    self.expression(&mut argument.value);
                }
            }
            ExprKind::MemberAccess { target, .. } => self.expression(target),
            ExprKind::Block(block) => self.block(block),
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.expression(cond);
                self.expression(then_branch);
                if let Some(branch) = else_branch {
                    self.expression(branch);
                }
            }
            ExprKind::When {
                subject,
                target,
                branches,
            } => {
                if let Some(target) = target {
                    self.expression(target);
                }
                let subject = subject.as_ref().map(|subject| subject.name.clone());
                self.scoped(|walk| {
                    if let Some(subject) = &subject {
                        walk.bind(subject);
                    }
                    for branch in branches {
                        walk.scoped(|walk| {
                            for pattern in &mut branch.patterns {
                                if let WhenPattern::Pattern(pattern) = pattern {
                                    walk.pattern(pattern);
                                }
                            }
                            if let Some(guard) = &mut branch.guard {
                                walk.expression(guard);
                            }
                            walk.expression(&mut branch.body);
                        });
                    }
                });
            }
            ExprKind::Return(_, value) => {
                if let Some(value) = value {
                    self.expression(value);
                }
            }
            ExprKind::Throw(value) => self.expression(value),
            ExprKind::Try {
                body,
                catches,
                finally,
            } => {
                self.block(body);
                for clause in catches {
                    let name = clause.name.clone();
                    self.scoped(|walk| {
                        walk.bind(&name);
                        walk.block(&mut clause.body);
                    });
                }
                if let Some(finally) = finally {
                    self.block(finally);
                }
            }
            ExprKind::Closure {
                params,
                arrow,
                body,
            } => {
                let names: Vec<String> = params.iter().map(|param| param.name.clone()).collect();
                // A lambda without a header may have the implicit `it`.
                let implicit = arrow.is_none() && params.is_empty();
                self.scoped(|walk| {
                    for name in &names {
                        walk.bind(name);
                    }
                    if implicit {
                        walk.bind("it");
                    }
                    walk.block(body);
                });
            }
            ExprKind::Index { target, indices } => {
                self.expression(target);
                for index in indices {
                    self.expression(index);
                }
            }
            ExprKind::Template(parts) => {
                for part in parts {
                    if let TemplatePart::Expression(part) = part {
                        self.expression(part);
                    }
                }
            }
            ExprKind::Increment { target, .. } => self.expression(target),
        }
    }
}

/// The one abstract function of a `fun interface`, which a lambda converted to it implements.
struct SamFunction {
    name: String,
    parameter_names: Vec<String>,
    parameter_types: Vec<Type>,
    result: Type,
    is_compose: bool,
}

/// What a lambda converted to a `fun interface` is: its header and body, or a function value.
pub(super) enum SamSource<'e> {
    Lambda {
        params: &'e [ClosureParameter],
        has_header: bool,
        body: &'e Block,
    },
    Function(&'e Expr),
}

impl TypeChecker {
    /// The name a written type stands for that is `ty` itself: what a class the checker writes
    /// declares its parameters with, whatever the file can name.
    fn type_syntax(&mut self, ty: Type, span: Span) -> prism_ast::Type {
        let name = format!("@type{}", self.synthesized_types.len());
        self.synthesized_types.insert(name.clone(), ty);
        prism_ast::Type::named(name, span)
    }

    /// The type a name [`Self::type_syntax`] made stands for.
    pub(super) fn synthesized_type(&self, name: &str) -> Option<Type> {
        if !name.starts_with('@') {
            return None;
        }
        self.synthesized_types.get(name).cloned()
    }

    /// Whether the class `id` is one an object expression declared.
    pub(super) fn is_object_class(&self, id: &NominalId) -> bool {
        self.object_ids.contains(id)
    }

    /// The qualified name of the next object expression of the body being checked:
    /// `<declaration>#object<index>`, nested in the class whose member, accessor or
    /// constructor the body is.
    fn object_class_name(&mut self) -> String {
        let owner = &self.builder.body().owner;
        let own_class = |checker: &Self, name: &str| {
            let id = NominalId::new(checker.module_path.clone(), name.to_string());
            checker.classes.get(&id).is_some_and(|info| info.own)
        };
        let base = match &owner.receiver {
            Some(Type::Class { id, .. }) | Some(Type::Interface { id, .. })
                if own_class(self, &id.name) =>
            {
                format!("{}.{}", id.name, owner.name)
            }
            Some(_) => owner.name.clone(),
            None => {
                let constructed = owner.name.strip_suffix("#init").unwrap_or(&owner.name);
                if own_class(self, constructed) {
                    format!("{}.init", constructed)
                } else {
                    owner.name.replace('.', "_")
                }
            }
        };
        let count = self.object_names.entry(base.clone()).or_insert(0);
        let name = format!("{}#object{}", base, count);
        *count += 1;
        name
    }

    /// Records the classes that an object expression of `file` extends, and their
    /// superclasses: their members may be overridden below them by a class declared only once
    /// the expression is checked, so D9's rule 4 calls none of them directly. One walk of the
    /// file, only when it declares a private class that is open or abstract.
    pub(super) fn record_object_superclasses(&mut self, file: &SourceFile) {
        let any_private_extensible = self
            .classes
            .values()
            .any(|info| info.own && info.visibility == Visibility::Private && info.is_extensible());
        if !any_private_extensible {
            return;
        }
        let mut declarations = file.declarations.clone();
        let mut ignore = |_: &mut String, _: Span, _: bool| None;
        let mut walk = FreeNames {
            scopes: vec![Vec::new()],
            in_supertype_arguments: false,
            visit: &mut ignore,
            superclasses: Vec::new(),
            own_code_only: false,
            object_depth: 0,
        };
        walk.declarations(&mut declarations);
        for written in walk.superclasses {
            match self.lower_type(&written) {
                Type::Class { id, .. } => {
                    for class in self.types.superclass_chain(&id) {
                        self.extended_by_objects.insert(class);
                    }
                }
                // A superclass named by a name of a class's scope: no class is called
                // directly by rule 4.
                _ => self.objects_extend_unknown = true,
            }
        }
    }

    /// Infers the object expression `object`, written at `span`: declares its class on first
    /// sight and constructs one object. `function` is the value of `Name(f)`, which the
    /// object captures first, with its type.
    pub(super) fn infer_object_expression(
        &mut self,
        object: &ObjectExpr,
        function: Option<(&Expr, Type)>,
        span: Span,
    ) -> ExpressionId {
        // A second check of the same expression (an initializer inferred before its
        // constructor is checked, an argument checked again) constructs the class it declared.
        if let Some(index) = self.object_spans.get(&span).copied() {
            let class = self.object_classes[index].clone();
            return self.construct_object(&class, function.map(|(value, _)| value), span);
        }
        let mut members = object.members.clone();
        let mut supertypes = object.supertypes.clone();
        // What the object's own type has: what it declares and what its supertypes give.
        let declared: std::collections::HashSet<String> = members
            .iter()
            .filter_map(|member| match member {
                ClassMember::Property(property) => Some(property.name.clone()),
                ClassMember::Function(function) => Some(function.function.name.clone()),
                _ => None,
            })
            .collect();
        let supertype_ids: Vec<NominalId> = supertypes
            .iter()
            .filter_map(|supertype| match self.lower_type(&supertype.ty) {
                Type::Class { id, .. } | Type::Interface { id, .. } => Some(id),
                _ => None,
            })
            .collect();
        let mut captures: Vec<Capture> = Vec::new();
        {
            let checker: &TypeChecker = self;
            let mut visit = |name: &mut String, span: Span, in_supertype_arguments: bool| {
                if let Some(capture) = captures.iter_mut().find(|capture| {
                    if capture.receiver.is_some() {
                        return false;
                    }
                    if let Some(d) = &capture.delegated {
                        !in_supertype_arguments
                            && (capture.source == *name || d.alias_property == *name)
                    } else if capture.supertype_delegated {
                        in_supertype_arguments && capture.source == *name
                    } else {
                        capture.source == *name
                    }
                }) {
                    capture.stored |= !in_supertype_arguments;
                    if let Some(d) = &capture.delegated {
                        *name = d.alias_property.clone();
                    } else {
                        *name = capture.property.clone();
                    }
                    return None;
                }
                // A local, which Kotlin resolves before any member of a receiver.
                if checker.env.resolves_to_local(name) && name != THIS {
                    let Some(SymbolKind::Variable {
                        ty,
                        mutability,
                        delegated,
                        is_weak,
                        ..
                    }) = checker.env.lookup(name).map(|symbol| &symbol.kind)
                    else {
                        return None;
                    };
                    let is_weak = *is_weak;
                    if let Some(delegated_index) = *delegated {
                        if let Some(dl) = checker
                            .builder
                            .delegated_locals
                            .get(delegated_index as usize)
                            .cloned()
                        {
                            if in_supertype_arguments {
                                // Supertype arguments run once at object creation time, so read
                                // the delegated property's value as a non-stored `val` parameter.
                                let property = format!("{}@super", name);
                                let ty = match ty {
                                    Type::Reference { inner, .. } if inner.is_object_type() => {
                                        (**inner).clone()
                                    }
                                    other => other.clone(),
                                };
                                captures.push(Capture {
                                    source: name.clone(),
                                    source_is_delegated_local: false,
                                    supertype_delegated: true,
                                    property: property.clone(),
                                    ty,
                                    is_var: false,
                                    is_weak: false,
                                    receiver: None,
                                    stored: false,
                                    delegated: None,
                                    span,
                                });
                                *name = property;
                                return None;
                            }
                            // Capture the hidden delegate by value/share (not the property's
                            // current value and never `E4028`), matching plain lambdas (D3).
                            let delegate_prop = format!("{}{}", name, DELEGATE_CAPTURE_SUFFIX);
                            let alias_prop = format!("{}{}", name, CAPTURE_SUFFIX);
                            let delegate_ty = match &dl.delegate_ty {
                                Type::Reference { inner, .. } if inner.is_object_type() => {
                                    (**inner).clone()
                                }
                                other => other.clone(),
                            };
                            let info = super::delegation::DelegatedPropertyInfo {
                                property_id: dl.property_id,
                                kproperty_name: dl.name.clone(),
                                field_name: delegate_prop.clone(),
                                local_this_ref: true,
                                delegate_ty: delegate_ty.clone(),
                                property_ty: dl.property_ty.clone(),
                                is_var: dl.is_var,
                                getter: dl.getter.clone(),
                                setter: dl.setter.clone(),
                            };
                            captures.push(Capture {
                                source: name.clone(),
                                source_is_delegated_local: true,
                                supertype_delegated: false,
                                property: delegate_prop,
                                ty: delegate_ty,
                                is_var: false,
                                is_weak: false,
                                receiver: None,
                                stored: true,
                                delegated: Some(CapturedDelegated {
                                    alias_property: alias_prop.clone(),
                                    info,
                                }),
                                span,
                            });
                            *name = alias_prop;
                            return None;
                        }
                    }
                    let property = format!("{}{}", name, CAPTURE_SUFFIX);
                    // A local that borrows an object (a parameter `&Counter`, what
                    // `remember` gives in a composable) is the object, which the object
                    // expression shares, as a lambda's receiver is.
                    let ty = match ty {
                        Type::Reference { inner, .. } if inner.is_object_type() => {
                            (**inner).clone()
                        }
                        other => other.clone(),
                    };
                    captures.push(Capture {
                        source: name.clone(),
                        source_is_delegated_local: false,
                        supertype_delegated: false,
                        property: property.clone(),
                        ty,
                        is_var: *mutability == Mutability::Var,
                        is_weak,
                        receiver: None,
                        stored: !in_supertype_arguments,
                        delegated: None,
                        span,
                    });
                    *name = property;
                    return None;
                }
                // A member of the object itself, except in the supertype's arguments, which
                // run before the object exists and see the enclosing scope's names.
                if !in_supertype_arguments
                    && (declared.contains(name.as_str())
                        || supertype_ids
                            .iter()
                            .any(|id| checker.has_object_member(id, name))
                        || checker.member(&Type::Any, name).is_some())
                {
                    return None;
                }
                // A capture of the enclosing object expression, which this one is nested
                // in: its value is captured again, read from that object's property when
                // this one is made, rather than the object itself. Capturing the object
                // would make a cycle of an object stored in the object it is nested in
                // (`val inner = object : Shape { ... }` in an object's body).
                if name.ends_with(CAPTURE_SUFFIX) {
                    if let Some(enclosing_info) = checker.enclosing_delegated_capture(name) {
                        if in_supertype_arguments {
                            let property = format!("{}@super", name);
                            captures.push(Capture {
                                source: name.clone(),
                                source_is_delegated_local: false,
                                supertype_delegated: true,
                                property: property.clone(),
                                ty: enclosing_info.property_ty.clone(),
                                is_var: false,
                                is_weak: false,
                                receiver: None,
                                stored: false,
                                delegated: None,
                                span,
                            });
                            *name = property;
                            return None;
                        }
                        let delegate_prop = enclosing_info.field_name.clone();
                        captures.push(Capture {
                            source: delegate_prop.clone(),
                            source_is_delegated_local: false,
                            supertype_delegated: false,
                            property: delegate_prop,
                            ty: enclosing_info.delegate_ty.clone(),
                            is_var: false,
                            is_weak: false,
                            receiver: None,
                            stored: true,
                            delegated: Some(CapturedDelegated {
                                alias_property: name.clone(),
                                info: enclosing_info,
                            }),
                            span,
                        });
                        return None;
                    }
                    if let Some((ty, is_weak)) = checker.enclosing_capture_type(name) {
                        let property = name.clone();
                        captures.push(Capture {
                            source: name.clone(),
                            source_is_delegated_local: false,
                            supertype_delegated: false,
                            property,
                            ty,
                            is_var: false,
                            is_weak,
                            receiver: None,
                            stored: !in_supertype_arguments,
                            delegated: None,
                            span,
                        });
                        return None;
                    }
                }
                // A member of an enclosing receiver: the receiver is captured.
                let position = checker.enclosing_receiver_with(name)?;
                // In the supertype's arguments, which are checked in the constructor without
                // `this`, the name is read through the captured receiver, a parameter there.
                let replacement = in_supertype_arguments
                    .then(|| checker.captured_receiver_access(position, name, span));
                if let Some(capture) = captures
                    .iter_mut()
                    .find(|capture| capture.receiver == Some(position))
                {
                    capture.stored |= !in_supertype_arguments;
                    return replacement;
                }
                let ty =
                    checker.env.receivers().nth(position).and_then(|symbol| {
                        match &symbol.kind {
                            SymbolKind::Variable { ty, .. } => Some(ty.clone()),
                            _ => None,
                        }
                    })?;
                // A lambda's receiver borrows its object, which the object expression
                // shares.
                let ty = match ty {
                    Type::Reference { inner, .. } if inner.is_object_type() => *inner,
                    other => other,
                };
                captures.push(Capture {
                    source: if position == 0 {
                        THIS.to_string()
                    } else {
                        crate::scope::receiver_name(position)
                    },
                    source_is_delegated_local: false,
                    supertype_delegated: false,
                    property: format!("{}{}", OUTER_PREFIX, position),
                    ty,
                    is_var: false,
                    is_weak: false,
                    receiver: Some(position),
                    stored: !in_supertype_arguments,
                    delegated: None,
                    span,
                });
                replacement
            };
            let mut walk = FreeNames {
                scopes: vec![Vec::new()],
                in_supertype_arguments: true,
                visit: &mut visit,
                superclasses: Vec::new(),
                own_code_only: false,
                object_depth: 0,
            };
            for supertype in &mut supertypes {
                for argument in supertype.arguments.iter_mut().flatten() {
                    walk.expression(&mut argument.value);
                }
            }
            walk.in_supertype_arguments = false;
            walk.members(&mut members);
        }
        // The receivers are resolved innermost first, after every receiver in scope.
        captures.sort_by_key(|capture| capture.receiver.map_or(0, |position| position + 1));

        // In a generic function, the object's class takes the function's type parameters as
        // its own (D12 of `generic-classes`).
        let mut function = function;
        let (type_parameters, type_arguments) = match self.object_type_parameters(
            &mut captures,
            &supertypes,
            &members,
            function.as_mut().map(|(_, ty)| ty),
            span,
        ) {
            Some(found) => found,
            None => return self.error_node(Vec::new(), span),
        };

        for capture in &captures {
            self.check_capture(capture, span);
        }
        for member in &members {
            if let ClassMember::Class(class) = member {
                self.invalid_object_member(
                    "an object expression cannot declare a class",
                    class.name_span,
                );
            }
            if let ClassMember::Constructor(constructor) = member {
                self.invalid_object_member(
                    "an object expression has no constructor",
                    constructor.span,
                );
            }
        }

        let qualified_name = self.object_class_name();
        let name = qualified_name
            .rsplit_once('.')
            .map_or(qualified_name.clone(), |(_, name)| name.to_string());
        let mut params = Vec::new();
        let mut sources = Vec::new();
        if let Some((value, ty)) = &function {
            let ty = self.type_syntax(ty.clone(), value.span);
            params.push(capture_parameter(
                FUNCTION_CAPTURE,
                ty,
                true,
                false,
                false,
                value.span,
            ));
            sources.push(CaptureSource::Function);
        }
        let mut records = Vec::new();
        for capture in &captures {
            let ty = self.type_syntax(capture.ty.clone(), capture.span);
            // A captured `var` is `E4028`; its property is a `var` so that its writes report
            // nothing more.
            params.push(capture_parameter(
                &capture.property,
                ty,
                capture.stored,
                capture.is_var,
                capture.is_weak,
                capture.span,
            ));
            sources.push(if capture.source_is_delegated_local {
                CaptureSource::DelegatedLocal(capture.source.clone())
            } else {
                CaptureSource::Name(capture.source.clone())
            });
            if capture.stored {
                records.push(CaptureRecord {
                    property: capture.property.clone(),
                    source: capture.source.clone(),
                    mode: if capture.ty.is_object_type() {
                        CaptureMode::Share
                    } else if self.types.is_copy(&capture.ty) {
                        CaptureMode::Copied
                    } else {
                        CaptureMode::Moved
                    },
                });
            }
        }
        let declaration = ClassDecl {
            annotations: Vec::new(),
            kind: ClassKind::Class,
            modifiers: Modifiers::default(),
            visibility: Visibility::Private,
            visibility_written: true,
            name,
            qualified_name,
            name_span: object.object_span,
            type_parameters,
            constructor: Some(PrimaryConstructor {
                visibility: None,
                has_keyword: false,
                params,
                span: object.object_span,
            }),
            supertypes,
            has_body: true,
            members,
            entries: None,
            object: None,
            span,
        };
        let file = SourceFile {
            annotations: Vec::new(),
            annotation_uses: Vec::new(),
            package: None,
            imports: Vec::new(),
            declarations: vec![Declaration::Class(declaration)],
            span,
        };
        // An overridable stored property is read through accessors (D10).
        let file = super::overridable_properties::with_accessors(&file).into_owned();
        let Some(Declaration::Class(declaration)) = file.declarations.first().cloned() else {
            unreachable!("the file holds the one class")
        };
        let id = NominalId::new(self.module_path.clone(), declaration.qualified_name.clone());
        self.object_ids.insert(id.clone());
        let outer: Vec<(String, Type)> = captures
            .iter()
            .filter(|capture| capture.receiver.is_some())
            .map(|capture| (capture.property.clone(), capture.ty.clone()))
            .collect();
        if !outer.is_empty() {
            self.object_outer.insert(id.clone(), outer);
        }
        self.object_captures.insert(id.clone(), records);

        // Registered as the classes of a file are, outside the body's type parameters and
        // classes.
        let type_parameters = std::mem::take(&mut self.type_parameter_scope);
        let class_scope = std::mem::take(&mut self.class_scope);
        self.register_class_names(&file);
        self.register_class_bounds(&file);
        self.register_supertypes(&file);
        self.register_class_members(&file);
        // Install synthetic private delegated properties (`<name>@capture`) on the object class
        // for any captured delegated local, backed by its constructor's `<name>#delegate@capture`
        // field so reads and writes inside the object call `getValue`/`setValue` on the shared
        // delegate with `thisRef = null` (`property-delegation` D3).
        let this_ty = self.class_this_type(&id);
        for capture in &captures {
            let Some(cap_del) = capture.delegated.as_ref().filter(|_| capture.stored) else {
                continue;
            };
            let field_idx = self
                .classes
                .get(&id)
                .and_then(|info| info.members.get(&capture.property))
                .and_then(|member| match member {
                    super::classes::Member::Property(prop) => prop.field,
                    _ => None,
                });
            let Some(field_idx) = field_idx else {
                continue;
            };
            let getter_sym = crate::scope::Symbol::function_with_defaults(
                cap_del.alias_property.clone(),
                Type::function(false, Vec::new(), cap_del.info.property_ty.clone()),
                Vec::new(),
                Vec::new(),
                Visibility::Private,
                self.current_package.clone(),
                capture.span,
            )
            .with_module(self.module_path.clone());
            let getter = super::extensions::Extension {
                mode: prism_ast::decl::ReceiverMode::Consuming,
                receiver: this_ty.clone(),
                module: self.module_path.clone(),
                symbol: getter_sym,
                builtin: None,
                property: true,
                context: None,
                is_operator: false,
            };
            let setter = cap_del.info.is_var.then(|| {
                let sym = crate::scope::Symbol::function_with_defaults(
                    format!(
                        "{}{}",
                        cap_del.alias_property,
                        prism_ast::decl::SETTER_SUFFIX
                    ),
                    Type::function(false, vec![cap_del.info.property_ty.clone()], Type::Unit),
                    vec!["value".to_string()],
                    vec![None],
                    Visibility::Private,
                    self.current_package.clone(),
                    capture.span,
                )
                .with_module(self.module_path.clone());
                super::extensions::Extension {
                    mode: prism_ast::decl::ReceiverMode::Consuming,
                    receiver: this_ty.clone(),
                    module: self.module_path.clone(),
                    symbol: sym,
                    builtin: None,
                    property: false,
                    context: None,
                    is_operator: false,
                }
            });
            self.note_receiver_name(&cap_del.alias_property);
            if cap_del.info.is_var {
                self.setter_names.insert(cap_del.alias_property.clone());
            }
            if let Some(info) = self.classes.get_mut(&id) {
                info.members.insert(
                    cap_del.alias_property.clone(),
                    super::classes::Member::Property(Box::new(super::classes::Property {
                        visibility: Visibility::Private,
                        modifiers: prism_abi::AbiModifiers::default(),
                        setter_visibility: Visibility::Private,
                        is_var: cap_del.info.is_var,
                        ty: Some(cap_del.info.property_ty.clone()),
                        field: Some(field_idx),
                        default_getter: false,
                        default_setter: false,
                        is_delegated: true,
                        is_weak: false,
                        getter: Some(getter),
                        setter,
                        span: capture.span,
                    })),
                );
            }
            self.delegated_properties.insert(
                (id.clone(), cap_del.alias_property.clone()),
                cap_del.info.clone(),
            );
            self.object_delegated_captures
                .entry(id.clone())
                .or_default()
                .push((cap_del.alias_property.clone(), capture.span));
        }
        self.class_scope = class_scope;
        self.type_parameter_scope = type_parameters;

        let class = ObjectClass {
            id,
            declaration,
            sources,
            type_arguments,
        };
        self.object_spans.insert(span, self.object_classes.len());
        self.object_classes.push(class.clone());
        self.construct_object(&class, function.map(|(value, _)| value), span)
    }

    /// The construction of the object class `class`, given each capture by the name the
    /// enclosing scope reads it by, and `function` for `Name(f)`.
    fn construct_object(
        &mut self,
        class: &ObjectClass,
        function: Option<&Expr>,
        span: Span,
    ) -> ExpressionId {
        let at = Span::new(span.start, span.start, span.line, span.column);
        let arguments: Vec<CallArg> = class
            .sources
            .iter()
            .map(|source| {
                let value = match source {
                    CaptureSource::Name(source) if source == THIS => Expr::new(ExprKind::This, at),
                    CaptureSource::Name(source) => Expr::new(ExprKind::Ident(source.clone()), at),
                    CaptureSource::DelegatedLocal(source) => {
                        Expr::new(ExprKind::Ident(format!("$delegate_{}", source)), at)
                    }
                    CaptureSource::Function => function.cloned().unwrap_or_else(|| {
                        Expr::new(ExprKind::Literal(prism_ast::Literal::Null), at)
                    }),
                };
                CallArg {
                    name: None,
                    value,
                    span: at,
                    is_trailing_lambda: false,
                    is_spread: false,
                }
            })
            .collect();
        let mut preinferred_keys = Vec::new();
        for (source, arg) in class.sources.iter().zip(&arguments) {
            if let CaptureSource::DelegatedLocal(local_name) = source {
                let delegated_index = self.env.lookup(local_name).and_then(|sym| match &sym.kind {
                    SymbolKind::Variable {
                        delegated: Some(index),
                        ..
                    } => Some(*index),
                    _ => None,
                });
                if let Some(dl) = delegated_index
                    .and_then(|idx| self.builder.delegated_locals.get(idx as usize))
                    .cloned()
                {
                    self.builder.use_local(dl.delegate_local, at);
                    let node = self.add(
                        prism_typed_tree::ExpressionKind::Local(dl.delegate_local),
                        dl.delegate_ty,
                        at,
                    );
                    let key = &arg.value as *const Expr as usize;
                    self.preinferred_arguments.insert(key, (node, true));
                    preinferred_keys.push(key);
                }
            }
        }
        let callee = Expr::new(ExprKind::Ident(class.declaration.name.clone()), at);
        let type_arguments = class.type_arguments.clone();
        let constructed =
            self.infer_construction(&class.id, &callee, &type_arguments, &arguments, None, span);
        for key in preinferred_keys {
            self.preinferred_arguments.remove(&key);
        }
        constructed
    }

    /// The type parameters of the class of an object expression in a generic function, and
    /// the type arguments it is constructed with (D12 of `generic-classes`): the function's
    /// type parameters that are words, in order, each a parameter of the class of the same
    /// name and bound, so that the class is compiled once, its bodies over words. The types
    /// the checker wrote for the object (its captures', the function value's, a converted
    /// lambda's signature) are given the class's parameters in place of the function's. A
    /// function's parameter that is no word and that the object's signature or a capture
    /// mentions is `E4048`, which gives `None`. Outside a generic function, nothing.
    fn object_type_parameters(
        &mut self,
        captures: &mut [Capture],
        supertypes: &[Supertype],
        members: &[ClassMember],
        function: Option<&mut Type>,
        span: Span,
    ) -> Option<(Vec<prism_ast::TypeParameter>, Vec<prism_ast::Type>)> {
        use crate::types::TypeParameter;
        use prism_typed_tree::ParameterOwner;
        let in_scope: Vec<TypeParameter> = self
            .type_parameter_scope
            .iter()
            .filter(|parameter| parameter.owner == ParameterOwner::Function)
            .cloned()
            .collect();
        if in_scope.is_empty() {
            return Some((Vec::new(), Vec::new()));
        }
        let mut written = Vec::new();
        for supertype in supertypes {
            written.push(&supertype.ty);
        }
        for member in members {
            match member {
                ClassMember::Function(function) => {
                    written.extend(function.function.params.iter().map(|param| &param.ty));
                    written.extend(function.function.return_type.iter());
                }
                ClassMember::Property(property) => written.extend(property.ty.iter()),
                _ => {}
            }
        }
        let mut synthesized = Vec::new();
        for ty in &written {
            synthesized_names(ty, &mut synthesized);
        }
        // A parameter that is no word may not reach the class (D4).
        for parameter in in_scope.iter().filter(|parameter| !parameter.is_word) {
            let mentions = |ty: &Type| {
                let found = std::cell::Cell::new(false);
                ty.map_parameters(&|candidate| {
                    if candidate == parameter {
                        found.set(true);
                    }
                    None
                });
                found.get()
            };
            let mentioned = written.iter().any(|ty| names_type(ty, &parameter.name))
                || synthesized
                    .iter()
                    .filter_map(|name| self.synthesized_types.get(name))
                    .any(mentions)
                || captures.iter().any(|capture| {
                    mentions(&capture.ty)
                        || capture
                            .delegated
                            .as_ref()
                            .is_some_and(|d| mentions(&d.info.property_ty))
                });
            if mentioned {
                let argument = Type::Parameter(parameter.clone());
                self.errors.push(TypeError::TypeArgumentNotAnObject {
                    argument: argument.clone(),
                    owner: "an object expression".to_string(),
                    help: Some(super::type_arguments::not_an_object_help(&argument)),
                    span,
                });
                return None;
            }
        }
        let own: Vec<TypeParameter> = in_scope
            .into_iter()
            .filter(|parameter| parameter.is_word)
            .collect();
        if own.is_empty() {
            return Some((Vec::new(), Vec::new()));
        }
        // The class's parameter in place of the function's: without its bound inside a bound,
        // as a bound that mentions its parameter holds it (D6).
        let plain = |parameter: &TypeParameter| -> Option<Type> {
            let index = own.iter().position(|candidate| candidate == parameter)?;
            Some(Type::Parameter(TypeParameter {
                index: index as u32,
                name: parameter.name.clone(),
                bound: None,
                owner: ParameterOwner::Class,
                variance: prism_ast::Variance::Invariant,
                upper_bound: None,
                is_word: true,
            }))
        };
        let bounds: Vec<Option<Type>> = own
            .iter()
            .map(|parameter| {
                parameter
                    .upper_bound
                    .as_ref()
                    .map(|bound| bound.map_parameters(&plain))
            })
            .collect();
        let full = |parameter: &TypeParameter| -> Option<Type> {
            let index = own.iter().position(|candidate| candidate == parameter)?;
            Some(Type::Parameter(TypeParameter {
                index: index as u32,
                name: parameter.name.clone(),
                bound: None,
                owner: ParameterOwner::Class,
                variance: prism_ast::Variance::Invariant,
                upper_bound: bounds[index].clone().map(Box::new),
                is_word: true,
            }))
        };
        for name in &synthesized {
            if let Some(ty) = self.synthesized_types.get(name).cloned() {
                self.synthesized_types
                    .insert(name.clone(), ty.map_parameters(&full));
            }
        }
        for capture in captures.iter_mut() {
            capture.ty = capture.ty.map_parameters(&full);
            if let Some(d) = &mut capture.delegated {
                d.info.delegate_ty = d.info.delegate_ty.map_parameters(&full);
                d.info.property_ty = d.info.property_ty.map_parameters(&full);
                if let Some(getter) = &mut d.info.getter {
                    getter.map_parameters(&full);
                }
                if let Some(setter) = &mut d.info.setter {
                    setter.map_parameters(&full);
                }
            }
        }
        if let Some(function) = function {
            *function = function.map_parameters(&full);
        }
        let parameters = own
            .iter()
            .zip(&bounds)
            .map(|(parameter, bound)| prism_ast::TypeParameter {
                name: parameter.name.clone(),
                variance: prism_ast::Variance::Invariant,
                bound: None,
                upper_bound: bound.clone().map(|bound| self.type_syntax(bound, span)),
                span,
            })
            .collect();
        let arguments = own
            .iter()
            .map(|parameter| prism_ast::Type::named(parameter.name.clone(), span))
            .collect();
        Some((parameters, arguments))
    }

    /// Reports what an object expression may not capture (D18): a `var` (`E4028`), a
    /// reference, or a value whose type has a type parameter of the enclosing declaration.
    fn check_capture(&mut self, capture: &Capture, object_span: Span) {
        if capture.is_var {
            self.errors.push(TypeError::CannotCaptureByValue {
                name: capture.source.clone(),
                refusal: CaptureRefusal::Variable,
                reason: OwnershipReason {
                    span: object_span,
                    kind: OwnershipReasonKind::ObjectExpression,
                },
                help: format!(
                    "an object expression keeps a copy of what it captures, so it would not see a later write of '{}': hold the value in an object, as in 'class Counter {{ var {}: Int = 0 }}', and capture that object",
                    capture.source, capture.source
                ),
                span: capture.span,
            });
            return;
        }
        let refusal = if matches!(capture.ty, Type::Reference { .. }) {
            Some("a reference")
        } else if capture.ty.mentions_function_parameter() {
            Some("a value of a type parameter's type")
        } else {
            None
        };
        if let Some(what) = refusal {
            let name = if capture.receiver.is_some() {
                "the enclosing receiver 'this'".to_string()
            } else {
                format!("'{}'", capture.source)
            };
            let help = if what == "a reference" {
                "give the object what it needs as a value of an object or a number; where a 'fun interface' takes a lambda that uses state, take a function type such as '(Int) -> Unit' instead"
            } else {
                "give the object what it needs as a value of an object or a number"
            };
            self.errors.push(TypeError::InvalidClassDeclaration {
                message: format!(
                    "an object expression cannot capture {}, {} of type '{}', yet",
                    name, what, capture.ty
                ),
                help: Some(help.to_string()),
                span: capture.span,
            });
        }
    }

    fn invalid_object_member(&mut self, message: &str, span: Span) {
        self.errors.push(TypeError::InvalidClassDeclaration {
            message: message.to_string(),
            help: None,
            span,
        });
    }

    /// Checks the bodies of the classes object expressions declared, those their own bodies
    /// declare included.
    pub(super) fn check_object_classes(&mut self) {
        while self.objects_checked < self.object_classes.len() {
            let declaration = self.object_classes[self.objects_checked]
                .declaration
                .clone();
            self.objects_checked += 1;
            self.check_class(&declaration);
        }
    }

    /// The declarations of the classes object expressions declared, in order.
    pub(super) fn object_declarations(&self) -> Vec<ClassDecl> {
        self.object_classes
            .iter()
            .map(|class| class.declaration.clone())
            .collect()
    }

    /// What the dump says of the capture `property` of the object class `id`.
    pub(super) fn capture_record(
        &self,
        id: &NominalId,
        property: &str,
    ) -> Option<(usize, &CaptureRecord)> {
        self.object_captures
            .get(id)?
            .iter()
            .enumerate()
            .find(|(_, record)| record.property == property)
    }

    // --- Receivers.

    /// Whether `receiver` has a field, member, extension property or extension `name`: what
    /// makes a bare name a member of that implicit receiver.
    fn receiver_has(&self, receiver: &Type, name: &str) -> bool {
        self.has_field(receiver, name)
            || self.names_extension_property(receiver, name)
            || self.member(receiver, name).is_some()
            || (receiver.is_object_type() && self.member(&Type::Any, name).is_some())
            || !matches!(
                self.find_extension(receiver, name),
                super::extensions::ExtensionLookup::None
            )
    }

    /// The type of the capture property `name` of the innermost receiver in scope, when that
    /// receiver is an object expression's object that has it: what an object expression nested
    /// in that object's body captures again by value.
    fn enclosing_capture_type(&self, name: &str) -> Option<(Type, bool)> {
        let Some(Type::Class { id, .. }) = self.receiver_types().next() else {
            return None;
        };
        if !self.object_ids.contains(id) {
            return None;
        }
        let property = self.class_property(id, name)?;
        Some((property.ty.clone()?, property.is_weak))
    }

    /// The delegated-capture metadata of `name` (`<orig>@capture`) on the innermost enclosing
    /// object expression, so a nested object expression forwards its hidden delegate field
    /// rather than evaluating `getValue` eagerly.
    fn enclosing_delegated_capture(
        &self,
        name: &str,
    ) -> Option<super::delegation::DelegatedPropertyInfo> {
        let Some(Type::Class { id, .. }) = self.receiver_types().next() else {
            return None;
        };
        if !self.object_ids.contains(id) {
            return None;
        }
        self.delegated_properties
            .get(&(id.clone(), name.to_string()))
            .cloned()
    }

    /// `name` read through the receiver at `position`, captured into `this@outer<position>`:
    /// the expression that stands for a bare `name` in an object expression's supertype
    /// arguments, through the receivers that receiver captured when it is an object's itself.
    fn captured_receiver_access(&self, position: usize, name: &str, span: Span) -> Expr {
        let mut target = Expr::new(
            ExprKind::Ident(format!("{}{}", OUTER_PREFIX, position)),
            span,
        );
        if let Some(receiver) = self.receiver_types().nth(position) {
            if !self.receiver_has(receiver, name) {
                for property in self.outer_path(receiver, name).unwrap_or_default() {
                    target = member_access(target, &property, span);
                }
            }
        }
        member_access(target, name, span)
    }

    /// The captured receivers through which a value of type `receiver`, an object class's,
    /// reaches a receiver that has `name`: the properties to read, outermost last.
    fn outer_path(&self, receiver: &Type, name: &str) -> Option<Vec<String>> {
        let Type::Class { id, .. } = receiver else {
            return None;
        };
        for (property, ty) in self.object_outer.get(id)? {
            let ty = super::ownership::peel_indirection(ty);
            if self.receiver_has(ty, name) {
                return Some(vec![property.clone()]);
            }
            if let Some(mut rest) = self.outer_path(ty, name) {
                rest.insert(0, property.clone());
                return Some(rest);
            }
        }
        None
    }

    /// The position of the receiver in scope that has `name`, itself or through the receivers
    /// it captured: what an object expression written here captures for that name.
    fn enclosing_receiver_with(&self, name: &str) -> Option<usize> {
        if !self.is_receiver_name(name) {
            return None;
        }
        let receivers: Vec<&Type> = self.receiver_types().collect();
        receivers
            .iter()
            .position(|receiver| self.receiver_has(receiver, name))
            .or_else(|| {
                receivers
                    .iter()
                    .position(|receiver| self.outer_path(receiver, name).is_some())
            })
    }

    /// In the body of an object expression, `name` as a member of a receiver the object
    /// captured, which every receiver in scope lacks: `this@outer0.name`, through as many
    /// captured receivers as the object expressions it is nested in.
    pub(super) fn outer_receiver_member(&self, name: &str, span: Span) -> Option<Expr> {
        if self.object_outer.is_empty() {
            return None;
        }
        self.receiver_types()
            .enumerate()
            .find_map(|(position, receiver)| {
                let path = self.outer_path(receiver, name)?;
                let mut target = if position == 0 {
                    Expr::new(ExprKind::This, span)
                } else {
                    Expr::new(ExprKind::Ident(crate::scope::receiver_name(position)), span)
                };
                for property in path {
                    target = member_access(target, &property, span);
                }
                Some(member_access(target, name, span))
            })
    }

    // --- SAM conversion.

    /// The one abstract function of the `fun interface` `id`: its name, parameter names and
    /// types, result type and whether it is composable; `None` when it has none or several.
    fn sam_function(&self, id: &NominalId) -> Option<SamFunction> {
        let mut abstract_functions = self.types.interface_table(id).into_iter().filter(|key| {
            matches!(
                self.types.implementation(id, key),
                prism_typed_tree::hierarchy::Implementation::Abstract
            )
        });
        let key = abstract_functions.next()?;
        if abstract_functions.next().is_some() {
            return None;
        }
        let name = prism_typed_tree::hierarchy::function_name(&key)?.to_string();
        // The abstract function by its key: among overloads of its name, the one without a
        // body (D1 of `class-constructors-and-overloads`).
        let owner = self
            .member_functions(id, &name)
            .iter()
            .find(|(_, known)| *known == key)
            .map(|(owner, _)| owner.clone());
        let extension = match owner
            .as_ref()
            .and_then(|owner| self.member_function_with_key(owner, &key))
        {
            Some(function) => &function.extension,
            None => self.member(&Type::plain_interface(id.clone()), &name)?,
        };
        let SymbolKind::Function {
            fn_type:
                Type::Fn {
                    params,
                    ret,
                    is_compose,
                    ..
                },
            param_names,
            ..
        } = &extension.symbol.kind
        else {
            return None;
        };
        Some(SamFunction {
            name,
            parameter_names: param_names.clone(),
            parameter_types: params.clone(),
            result: (**ret).clone(),
            is_compose: *is_compose,
        })
    }

    /// Reports `E4044` for the `fun interface` `class` unless it has exactly one abstract
    /// member, a function (D18).
    pub(super) fn check_fun_interface(&mut self, class: &ClassDecl) {
        let id = NominalId::new(self.module_path.clone(), class.qualified_name.clone());
        let abstract_members: Vec<String> = self
            .types
            .interface_table(&id)
            .into_iter()
            .filter(|key| {
                matches!(
                    self.types.implementation(&id, key),
                    prism_typed_tree::hierarchy::Implementation::Abstract
                )
            })
            .collect();
        let functions = abstract_members
            .iter()
            // A function's key ends with its parameter list, empty or not (`apply()`, or
            // `apply(Int)` for an overloaded name).
            .filter(|key| key.ends_with(')'))
            .count();
        if functions == 1 && abstract_members.len() == 1 {
            return;
        }
        let found = if abstract_members.len() > functions {
            "an abstract property".to_string()
        } else {
            format!("{} abstract functions", functions)
        };
        self.errors.push(TypeError::InvalidClassDeclaration {
            message: format!(
                "the 'fun interface' '{}' must have exactly one abstract function, and has {}",
                class.name, found
            ),
            help: Some("give the other members bodies, or declare a plain 'interface'".to_string()),
            span: class.name_span,
        });
    }

    /// The function type of the one abstract function of the `fun interface` `id`, which a
    /// lambda converted to it has; `None` for any other interface.
    pub(super) fn sam_function_type(&self, id: &NominalId) -> Option<Type> {
        if !self.is_fun_interface(id) {
            return None;
        }
        let sam = self.sam_function(id)?;
        Some(Type::function(
            sam.is_compose,
            sam.parameter_types,
            sam.result,
        ))
    }

    /// Whether `id` is a `fun interface`.
    pub(super) fn is_fun_interface(&self, id: &NominalId) -> bool {
        self.types
            .interface(id)
            .is_some_and(|interface| interface.is_fun)
    }

    /// The type arguments of the `fun interface` `id` that a lambda converted to it implements
    /// (D7 of `generic-classes`): `given` (written, or the expected type's) when it has one
    /// per parameter and none is a star, else the lambda's written parameter types read
    /// directly against the abstract function's declared ones. Reports `E4013` and gives
    /// `None` when a parameter is left; an interface without parameters takes none.
    fn sam_arguments(
        &mut self,
        id: &NominalId,
        declared: &[Type],
        given: &[Type],
        source: &SamSource,
        span: Span,
    ) -> Option<Vec<Type>> {
        let parameters = self.types.nominal_parameters(id).to_vec();
        if parameters.is_empty() {
            return Some(Vec::new());
        }
        if given.len() == parameters.len() && !given.iter().any(Type::is_star) {
            return Some(given.to_vec());
        }
        let mut found: Vec<Option<Type>> = vec![None; parameters.len()];
        if let SamSource::Lambda { params, .. } = source {
            for (declared, written) in declared.iter().zip(params.iter()) {
                let (Type::Parameter(parameter), Some(written)) = (declared, &written.ty) else {
                    continue;
                };
                if let Some(slot) = found.get_mut(parameter.index as usize) {
                    if slot.is_none() {
                        *slot = Some(self.lower_type(written));
                    }
                }
            }
        }
        if let Some(missing) = found.iter().position(Option::is_none) {
            let example = parameters
                .iter()
                .map(|_| "Int")
                .collect::<Vec<_>>()
                .join(", ");
            self.errors.push(TypeError::CannotInferType {
                message: format!(
                    "cannot infer the type argument '{}' of '{}' for this lambda",
                    parameters[missing].name, id.name
                ),
                span,
                help: Some(format!(
                    "write the type arguments, as in '{}<{}> {{ ... }}', or the lambda's parameter types",
                    id.name, example
                )),
            });
            return None;
        }
        Some(found.into_iter().flatten().collect())
    }

    /// The object of the `fun interface` `interface` whose one abstract function runs
    /// `source` (D18): an object expression the checker writes, at `span`. A generic
    /// interface takes the arguments `interface` gives it, or those the lambda's written
    /// parameter types give (D7 of `generic-classes`).
    pub(super) fn infer_sam_conversion(
        &mut self,
        interface: &Type,
        source: SamSource,
        span: Span,
    ) -> ExpressionId {
        let (id, given) = match interface {
            Type::Interface { id, arguments } => (id.clone(), arguments.clone()),
            _ => return self.error_node(Vec::new(), span),
        };
        let id = &id;
        let Some(SamFunction {
            name,
            parameter_names: param_names,
            parameter_types: param_types,
            result: ret,
            is_compose,
        }) = self.sam_function(id)
        else {
            self.errors.push(TypeError::InvalidClassDeclaration {
                message: format!(
                    "'{}' has no single abstract function, so a lambda cannot implement it",
                    id.name
                ),
                help: None,
                span,
            });
            return self.error_node(Vec::new(), span);
        };
        let Some(arguments) = self.sam_arguments(id, &param_types, &given, &source, span) else {
            return self.error_node(Vec::new(), span);
        };
        let param_types: Vec<Type> = param_types
            .iter()
            .map(|ty| ty.substitute(&arguments))
            .collect();
        let ret = ret.substitute(&arguments);
        let brace = Span::new(span.start, span.start + 1, span.line, span.column);
        let (names, body, function) = match source {
            SamSource::Lambda {
                params,
                has_header,
                body,
            } => {
                let names: Vec<String> = if !has_header && param_types.len() == 1 {
                    vec![super::IMPLICIT_PARAMETER.to_string()]
                } else if params.len() == param_types.len() {
                    params.iter().map(|param| param.name.clone()).collect()
                } else {
                    self.errors.push(TypeError::ClosureParameterCount {
                        expected: param_types.clone(),
                        declared: params.len(),
                        has_header,
                        span,
                    });
                    return self.error_node(Vec::new(), span);
                };
                (names, body.clone(), None)
            }
            SamSource::Function(value) => {
                let function_type = Type::function(is_compose, param_types.clone(), ret.clone());
                let names: Vec<String> = (0..param_types.len())
                    .map(|index| {
                        param_names
                            .get(index)
                            .cloned()
                            .unwrap_or_else(|| format!("p{}", index))
                    })
                    .collect();
                let call = Expr::new(
                    ExprKind::Call {
                        callee: Box::new(Expr::new(
                            ExprKind::Ident(FUNCTION_CAPTURE.to_string()),
                            value.span,
                        )),
                        type_arguments: Vec::new(),
                        args: names
                            .iter()
                            .map(|name| CallArg {
                                name: None,
                                value: Expr::new(ExprKind::Ident(name.clone()), value.span),
                                span: value.span,
                                is_trailing_lambda: false,
                                is_spread: false,
                            })
                            .collect(),
                    },
                    value.span,
                );
                let body = Block {
                    statements: Vec::new(),
                    tail: Some(Box::new(call)),
                    span: value.span,
                    close_brace: value.span,
                };
                (names, body, Some((value, function_type)))
            }
        };
        let params: Vec<Param> = names
            .iter()
            .zip(&param_types)
            .map(|(name, ty)| Param {
                annotations: Vec::new(),
                name: name.clone(),
                ty: self.type_syntax(ty.clone(), brace),
                inline_modifier: prism_ast::InlineModifier::None,
                default_value: None,
                is_vararg: false,
                span: brace,
            })
            .collect();
        // A function returning `Unit` ignores the lambda's last value, as Kotlin's does.
        let function_body = if ret == Type::Unit {
            let mut body = body;
            if let Some(tail) = body.tail.take() {
                let tail_span = tail.span;
                body.statements
                    .push(Statement::new(StatementKind::Expression(*tail), tail_span));
            }
            FunctionBody::Block(body)
        } else {
            let block_span = body.span;
            FunctionBody::Expr(Expr::new(ExprKind::Block(body), block_span))
        };
        let return_type = self.type_syntax(ret, brace);
        let mut modifiers = Modifiers::default();
        modifiers.add("override");
        let member = MemberFunction {
            visibility_written: false,
            modifiers,
            function: FunctionDecl {
                annotations: Vec::new(),
                context: None,
                visibility: Visibility::Public,
                is_compose,
                is_inline: false,
                is_operator: false,
                receiver: None,
                name,
                type_parameters: Vec::new(),
                params,
                return_type: Some(return_type),
                body: Some(function_body),
                library: None,
                span,
            },
            generated: None,
        };
        let interface = self.type_syntax(
            Type::Interface {
                id: id.clone(),
                arguments,
            },
            brace,
        );
        let object = ObjectExpr {
            supertypes: vec![Supertype {
                ty: interface,
                arguments: None,
                span: brace,
            }],
            members: vec![ClassMember::Function(member)],
            object_span: brace,
        };
        self.infer_object_expression(&object, function, span)
    }
}

/// Pushes the name of every type the checker wrote (`@type0`) that `ty` names.
fn synthesized_names(ty: &prism_ast::Type, out: &mut Vec<String>) {
    use prism_ast::types::TypeKind;
    match &ty.kind {
        TypeKind::Named { name, type_args } => {
            if name.starts_with('@') && !out.contains(name) {
                out.push(name.clone());
            }
            for argument in type_args {
                synthesized_names(argument, out);
            }
        }
        TypeKind::Nullable(inner) | TypeKind::Reference { inner, .. } => {
            synthesized_names(inner, out)
        }
        TypeKind::Function {
            params,
            return_type,
            ..
        } => {
            for param in params {
                synthesized_names(param, out);
            }
            synthesized_names(return_type, out);
        }
        TypeKind::Unit | TypeKind::Star => {}
    }
}

/// Whether the written type `ty` names the type `name` anywhere in it.
fn names_type(ty: &prism_ast::Type, name: &str) -> bool {
    use prism_ast::types::TypeKind;
    match &ty.kind {
        TypeKind::Named {
            name: written,
            type_args,
        } => written == name || type_args.iter().any(|argument| names_type(argument, name)),
        TypeKind::Nullable(inner) | TypeKind::Reference { inner, .. } => names_type(inner, name),
        TypeKind::Function {
            params,
            return_type,
            ..
        } => params.iter().any(|param| names_type(param, name)) || names_type(return_type, name),
        TypeKind::Unit | TypeKind::Star => false,
    }
}

/// A constructor parameter for a capture: a private `val` when a member reads it.
fn capture_parameter(
    name: &str,
    ty: prism_ast::Type,
    stored: bool,
    is_var: bool,
    is_weak: bool,
    span: Span,
) -> ConstructorParam {
    let annotations = if stored && is_weak {
        vec![prism_ast::Annotation::named(
            prism_ast::WEAK_ANNOTATION,
            span,
        )]
    } else {
        Vec::new()
    };
    ConstructorParam {
        property: stored.then_some(PropertyModifier {
            is_var,
            visibility: Some(Visibility::Private),
        }),
        modifiers: Modifiers::default(),
        param: Param {
            annotations,
            name: name.to_string(),
            ty,
            inline_modifier: prism_ast::InlineModifier::None,
            default_value: None,
            is_vararg: false,
            span,
        },
        span,
    }
}

fn member_access(target: Expr, member: &str, span: Span) -> Expr {
    Expr::new(
        ExprKind::MemberAccess {
            target: Box::new(target),
            member: member.to_string(),
            is_safe_nav: false,
        },
        span,
    )
}
