//! Objects (D10 of `data-enum-sealed`): an object's name, or a companion's class's name, read
//! as a value.
//!
//! The parser declares, for every object, a hidden top-level value holding its instance
//! ([`prism_ast::object::instance_name`]), initialized on its first read by the top-level
//! value mechanism. Here an object's name in a value position (`Registry`, `UiState.Loading`)
//! is a read of that value, and the name of a class with a companion object (`Todo`,
//! `Modifier`) a read of its companion's, so that `Todo.create(1)` and `Todo.MAX` reach the
//! companion's members. Inside the object's own body its name is `this`, the instance being
//! initialized, as Kotlin reads it there. Nothing else constructs an object (`E4047`).
//!
//! Compile-time cost: one probe of the class scope and one of the scope per identifier that
//! names no local, and one probe of a class's nested classes per member access on a class
//! name.

use super::TypeChecker;
use crate::types::{NominalId, Type};
use prism_ast::{Expr, ExprKind, Span};
use prism_typed_tree::{DeclarationPath, ExpressionId, ExpressionKind};

impl TypeChecker {
    /// The instance the bare name `name` reads, when it names an object or a class with a
    /// companion object where the checker is and no local or value hides it.
    pub(super) fn object_named(&mut self, name: &str, span: Span) -> Option<ExpressionId> {
        if self.env.resolves_to_local(name) {
            return None;
        }
        let id = self.class_named_by(name)?;
        // A top-level value or function of the name, declared beside a nested class of it
        // elsewhere, is what the name means outside that class's body.
        self.object_value(&id, span)
    }

    /// The instance `Outer.Inner` reads, when `target` names a class and `member` an object
    /// nested in it, or a class nested in it that has a companion object.
    pub(super) fn nested_object_named(
        &mut self,
        target: &Expr,
        member: &str,
        span: Span,
    ) -> Option<ExpressionId> {
        if !matches!(
            target.kind,
            ExprKind::Ident(_) | ExprKind::MemberAccess { .. }
        ) {
            return None;
        }
        let outer = self.class_named(target)?;
        let nested = self.classes.get(&outer)?.nested.get(member)?.clone();
        self.object_value(&nested, span)
    }

    /// The instance the class `id` stands for as a value: its own when it is an object, its
    /// companion's when it has one.
    pub(super) fn object_value(&mut self, id: &NominalId, span: Span) -> Option<ExpressionId> {
        let info = self.classes.get(id)?;
        if info.object.is_some() {
            return Some(self.object_instance(id, span));
        }
        let companion = self.companion_of(id)?;
        Some(self.object_instance(&companion, span))
    }

    /// The companion object of the class `id`, when it declares one.
    pub(super) fn companion_of(&self, id: &NominalId) -> Option<NominalId> {
        self.classes.get(id)?.nested.values().find_map(|nested| {
            (self.classes.get(nested)?.object == Some(prism_ast::ObjectKind::Companion))
                .then(|| nested.clone())
        })
    }

    /// Whether `expr` names the instance of an object, or of a class's companion: its storage
    /// is never written while `main` runs, so a read that goes on to a member stays in place
    /// and takes no share (D10 of `data-enum-sealed`).
    pub(super) fn names_object_instance(&self, expr: &Expr) -> bool {
        let id = match &expr.kind {
            ExprKind::Ident(name) => self.class_named_by(name),
            ExprKind::MemberAccess {
                target,
                member,
                is_safe_nav: false,
            } => self
                .class_named(target)
                .and_then(|outer| self.classes.get(&outer)?.nested.get(member).cloned()),
            _ => None,
        };
        id.is_some_and(|id| self.is_object(&id) || self.companion_of(&id).is_some())
    }

    /// Whether the class `id` is an object or a companion object.
    pub(super) fn is_object(&self, id: &NominalId) -> bool {
        self.classes
            .get(id)
            .is_some_and(|info| info.object.is_some())
    }

    /// A read of the instance of the object `id`: `this` in its own body, else its hidden
    /// top-level value.
    fn object_instance(&mut self, id: &NominalId, span: Span) -> ExpressionId {
        let ty = Type::plain_class(id.clone());
        let receiver_is_object = self.class_scope.last() == Some(id)
            && matches!(
                self.env.lookup(super::THIS).map(|symbol| &symbol.kind),
                Some(crate::scope::SymbolKind::Variable { ty: this, .. }) if this == &ty
            );
        if receiver_is_object {
            return self.infer_expr(&Expr::new(ExprKind::This, span));
        }
        let name = prism_ast::object::instance_name(&id.name);
        if id.module == self.module_path {
            self.ensure_inferred(&name, span);
        }
        let path = DeclarationPath::new(id.module.clone(), &name);
        self.add(ExpressionKind::TopLevelValue(path), ty, span)
    }

    /// Whether the body being checked is the initializer of the hidden instance of the object
    /// `id`, the one place that constructs it.
    pub(super) fn constructs_object_instance(&self, id: &NominalId) -> bool {
        let owner = &self.builder.body().owner;
        owner.module == self.module_path
            && id.module == self.module_path
            && owner.name == prism_ast::object::instance_name(&id.name)
    }
}
