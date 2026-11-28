//! Extension tables and lookup: which extension a receiver type and a name resolve to.
//!
//! Extensions are kept apart from the name scopes, by the type constructor of their receiver
//! and their name ([`ReceiverKey`]): the file's own, which shadow those of its imports. A
//! lookup also chooses among extensions that differ by context parameter, from the context
//! candidates of the position (D7 and D8 of `receiver-lambdas`).

use super::ownership::{peel_references, Layer};
use super::{operator_declarations, TypeChecker};
use crate::error::TypeError;
use crate::scope::{Symbol, SymbolKind};
use crate::types::{NominalId, Type};
use prism_ast::decl::ReceiverMode;
use prism_ast::Span;
use prism_typed_tree::{
    BorrowOrigin, BuiltinFunction, DeclarationPath, ExpressionId, ExpressionKind,
};
use std::collections::HashMap;

/// An extension function known to the file (the `extension-functions` spec): declared in it, or
/// exported by a direct import. Extensions live in their own tables, keyed
/// by receiver type and name, apart from the name scopes, so `fun greet()` and
/// `fun User.greet()` coexist. An intrinsic extension of the bundled library is a member of its
/// receiver type instead (D7 of `standard-library`), in the members table.
#[derive(Debug, Clone)]
pub(crate) struct Extension {
    pub(crate) mode: ReceiverMode,
    /// The declared receiver type, which may mention the extension's type parameters
    /// (`Box<T>` in `fun <T> Box<T>.get()`).
    pub(crate) receiver: Type,
    /// The defining module.
    pub(crate) module: String,
    /// The function's signature, parameter names, defaults and visibility. Its name is the
    /// method's name. An intrinsic property's symbol is a function of no parameters returning
    /// the property's type.
    pub(crate) symbol: Symbol,
    /// The built-in function an intrinsic member is a call of (D6 of `standard-library`);
    /// `None` for a declared extension.
    pub(crate) builtin: Option<BuiltinFunction>,
    /// Whether the member is an intrinsic property, read without parentheses (`s.length`).
    pub(crate) property: bool,
    /// The type of the extension's context parameter, if it has one (D8 of `receiver-lambdas`).
    pub(crate) context: Option<Type>,
    /// Whether the extension is declared `operator`, so operator syntax may call it (D1 of
    /// `operator-conventions`).
    pub(crate) is_operator: bool,
}

/// The extensions of one receiver type constructor and name in one layer (the file's own, the
/// imports'), by context type, `None` for the one without a context, each with
/// the modules declaring it (D8 of `receiver-lambdas`). A call finds its extension with one map
/// lookup per context candidate, whatever the number of contexts.
#[derive(Debug, Clone, Default)]
pub(crate) struct ExtensionsOfName {
    by_context: HashMap<Option<Type>, Vec<(String, Extension)>>,
    /// The contexts in the order they were first declared, for diagnostics.
    order: Vec<Option<Type>>,
    /// How many extensions the layer holds for the name, over every context.
    count: usize,
}

impl ExtensionsOfName {
    /// Adds `extension` of `module`, unless that module already declares one of its context
    /// that it does not overload ([`Self::duplicate`]); returns whether it was added.
    pub(crate) fn insert(&mut self, module: &str, extension: Extension) -> bool {
        if self.duplicate(module, &extension).is_some() {
            return false;
        }
        if !self.by_context.contains_key(&extension.context) {
            self.order.push(extension.context.clone());
        }
        self.by_context
            .entry(extension.context.clone())
            .or_default()
            .push((module.to_string(), extension));
        self.count += 1;
        true
    }

    /// How many extensions the layer holds for the name, over every context.
    pub(crate) fn count(&self) -> usize {
        self.count
    }

    /// The extension of `module` and of the context of `extension` that `extension` would
    /// duplicate (D1 of `overloads`): one of equal parameter types, or any when either is a
    /// property, which has no parameter to differ by.
    pub(crate) fn duplicate(&self, module: &str, extension: &Extension) -> Option<&Extension> {
        self.of_context(&extension.context)
            .iter()
            .filter(|(declaring, _)| declaring == module)
            .map(|(_, declared)| declared)
            .find(|declared| {
                declared.property
                    || extension.property
                    || declared.symbol.same_parameter_types(&extension.symbol)
            })
    }

    /// The extensions of the name, context by context, mutably.
    pub(super) fn contexts_mut(&mut self) -> impl Iterator<Item = &mut Vec<(String, Extension)>> {
        self.by_context.values_mut()
    }

    /// The extensions of the context `context`, with their modules.
    pub(super) fn of_context(&self, context: &Option<Type>) -> &[(String, Extension)] {
        self.by_context.get(context).map_or(&[], Vec::as_slice)
    }

    /// The extension of the context `context` declared at `span`, mutably.
    pub(super) fn of_context_mut(
        &mut self,
        context: &Option<Type>,
        span: Span,
    ) -> Option<&mut Extension> {
        self.by_context
            .get_mut(context)?
            .iter_mut()
            .map(|(_, extension)| extension)
            .find(|extension| extension.symbol.span == span)
    }

    /// The contexts declared, `None` for no context, in the order they were first declared.
    pub(super) fn declared_contexts(&self) -> &[Option<Type>] {
        &self.order
    }

    /// The context types declared, sorted by name: the order of declarations depends on the
    /// order of the file's imports, which a diagnostic does not ("Reordering imports changes
    /// only the key", `build-cache`). Called only for `E4034`.
    fn contexts(&self) -> Vec<Type> {
        let mut contexts: Vec<Type> = self.order.iter().flatten().cloned().collect();
        contexts.sort_by_cached_key(Type::to_string);
        contexts
    }
}

impl Extension {
    /// The extension's declaration path.
    pub(super) fn path(&self, name: &str) -> DeclarationPath {
        let name = operator_declarations::extension_name(
            name.trim_end_matches(operator_declarations::MUTABLE_ACCESSOR_SUFFIX),
            self.mode,
            self.is_operator,
        );
        DeclarationPath::extension(self.module.clone(), self.receiver.clone(), name)
            .with_context(self.context.clone())
            .with_signature(self.symbol.signature())
    }

    /// The name the extension is kept under in an extension table: `name`, or the `mut`
    /// accessor's own name (D9 of `operator-conventions`).
    pub(super) fn table_name(&self, name: &str) -> String {
        operator_declarations::extension_name(
            name.trim_end_matches(operator_declarations::MUTABLE_ACCESSOR_SUFFIX),
            self.mode,
            self.is_operator,
        )
    }
}

/// What extensions are keyed by: the type constructor of their receiver, without type arguments
/// (D10 of `generics`), so `fun Box<Int>.sum()` and `fun <T> Box<T>.sum()` share a key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum ReceiverKey {
    /// A struct or enum, by identity.
    Nominal(NominalId),
    /// Any list, whatever its element type (D2 of `collections`).
    List,
    /// Any other receiver type, as it is.
    Other(Type),
}

impl ReceiverKey {
    pub(crate) fn of(ty: &Type) -> Self {
        match ty {
            Type::List(_) => ReceiverKey::List,
            _ => match ty.nominal_id() {
                Some(id) => ReceiverKey::Nominal(id.clone()),
                None => ReceiverKey::Other(ty.clone()),
            },
        }
    }
}

/// The result of looking an extension up by receiver type and name.
pub(super) enum ExtensionLookup {
    /// No visible extension matches.
    None,
    /// The file's own extension, or the single import exporting one.
    Found {
        extension: Box<Extension>,
        /// Whether the extension is the file's own, whose type may be inferred on demand.
        own: bool,
    },
    /// Several imports export a matching extension; holds their module paths (`E4012`).
    Ambiguous(Vec<String>),
    /// Several extensions of the receiver and name may be meant, over every layer: the call's
    /// arguments choose among them (`overloads::choose_extension`, D9 of `overloads`).
    Overloaded,
    /// The first layer declaring an extension of the receiver and name declares it only for
    /// contexts the call does not have; holds those context types (`E4034`, D8 of
    /// `receiver-lambdas`).
    MissingContext(Vec<Type>),
}

/// A candidate of a position's context (D7 of `receiver-lambdas`): a binding, its type (a
/// borrow of the receiver or context, or an owned `consuming` receiver), the type it refers
/// to, and where it comes from, for diagnostics.
#[derive(Debug, Clone)]
pub(super) struct ContextCandidate {
    local: prism_typed_tree::LocalId,
    ty: Type,
    referent: Type,
    source: ContextSource,
}

/// Where a context candidate comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ContextSource {
    /// The `this` of the innermost lambda with a receiver.
    LambdaReceiver,
    /// The receiver of the enclosing extension.
    ExtensionReceiver,
    /// The context parameter of the enclosing function, by name.
    ContextParameter(String),
}

impl TypeChecker {
    /// The extension named `name` on receiver type `receiver` visible in this file: its own one,
    /// which shadows imported ones, else the single import exporting one.
    /// Within the first of these layers that declares an extension of the key, the one whose
    /// context is a candidate of the current context is chosen, else the one without a context
    /// (D8 of `receiver-lambdas`).
    pub(super) fn find_extension(&self, receiver: &Type, name: &str) -> ExtensionLookup {
        let key = (ReceiverKey::of(receiver), name.to_string());
        match self.extension_layer(&key) {
            // Several extensions of the receiver and name: in this layer, or over both,
            // which is asked of the set only when some name is declared in both layers,
            // so that a file whose extensions are declared once pays no lookup for it.
            Some((extensions, _))
                if (extensions.count() > 1 || self.extensions_over_layers)
                    && self.overloaded_extensions.contains(&key) =>
            {
                self.overloaded_lookup(&key)
            }
            Some((extensions, own)) => self.choose_by_context(extensions, own),
            None => ExtensionLookup::None,
        }
    }

    /// The lookup of a receiver and name that several extensions are declared for, over
    /// both layers and every context: the one the call's context leaves, if it leaves one,
    /// else that the call's arguments choose (D8 and D9 of `overloads`). The first layer
    /// decides a missing context, as for any name.
    fn overloaded_lookup(&self, key: &(ReceiverKey, String)) -> ExtensionLookup {
        // A property is read by name alone, and a missing context is the first layer's to
        // report: that layer decides, as for any name.
        if let Some((_, extensions, own)) = self.extension_layers(key).first() {
            let chosen = self.context_choice(extensions);
            if chosen.is_empty() || chosen.iter().any(|(_, extension)| extension.property) {
                return self.choose_by_context(extensions, *own);
            }
        }
        match self.extension_candidates(key).as_slice() {
            [] => ExtensionLookup::None,
            [(_, _, extension, own)] => ExtensionLookup::Found {
                extension: Box::new((*extension).clone()),
                own: *own,
            },
            _ => ExtensionLookup::Overloaded,
        }
    }

    /// The extensions of `key` that a call in the current context may mean, layer by layer
    /// in the order names resolve (D8 and D9 of `overloads`): each with its level, its
    /// module and whether it is the file's own. A layer that has none for the call's context
    /// ends the list.
    pub(super) fn extension_candidates(
        &self,
        key: &(ReceiverKey, String),
    ) -> Vec<(u8, &str, &Extension, bool)> {
        let mut found: Vec<(u8, &str, &Extension, bool)> = Vec::new();
        for (level, extensions, own) in self.extension_layers(key) {
            let chosen = self.context_choice(extensions);
            if chosen.is_empty() {
                break;
            }
            found.extend(
                chosen
                    .iter()
                    .map(|(module, extension)| (level, module.as_str(), extension, own)),
            );
        }
        found
    }

    /// The layers that declare an extension of `key`, in the order names resolve, each with
    /// its level (`scope::Callable::level`) and whether it is the file's own: the file, then
    /// the files it imports.
    pub(super) fn extension_layers(
        &self,
        key: &(ReceiverKey, String),
    ) -> Vec<(u8, &ExtensionsOfName, bool)> {
        let mut layers = Vec::new();
        layers.extend(
            self.own_extensions
                .get(key)
                .map(|extensions| (crate::scope::OWN_LEVEL, extensions, true)),
        );
        layers.extend(
            self.imported_extensions
                .get(key)
                .map(|extensions| (crate::scope::IMPORT_LEVEL, extensions, false)),
        );
        layers
    }

    /// Records that an extension is declared for `key`, in any layer and context, the first
    /// of its layer when `first_of_layer`.
    pub(super) fn note_extension(&mut self, key: &(ReceiverKey, String), first_of_layer: bool) {
        self.note_receiver_name(&key.1);
        if self.extension_keys.contains(key) {
            self.overloaded_extensions.insert(key.clone());
            self.extensions_over_layers |= first_of_layer;
        } else {
            self.extension_keys.insert(key.clone());
        }
    }

    /// Records that an extension, a member, a field of a struct or a member of a class is
    /// named `name`.
    pub(super) fn note_receiver_name(&mut self, name: &str) {
        if !self.receiver_names.contains(name) {
            self.receiver_names.insert(name.to_string());
        }
    }

    /// Whether an extension, a member, a field of a struct or a member of a class is named
    /// `name`: among what this file declares and imports, or among the members of the
    /// built-in types, which the program's checkers share.
    pub(super) fn is_receiver_name(&self, name: &str) -> bool {
        self.receiver_names.contains(name)
            || self
                .member_scope
                .as_ref()
                .is_some_and(|members| members.declares(name))
    }

    /// Records the names of the fields of the struct `definition`.
    pub(super) fn note_field_names(&mut self, definition: &crate::types::TypeDef) {
        if let crate::types::TypeDef::Struct { fields, .. } = definition {
            for (name, _, _) in fields {
                self.note_receiver_name(name);
            }
        }
    }

    /// The first layer that declares an extension of `key`, and whether it is the file's own:
    /// the file itself, which shadows, then the files it imports. One hash lookup per layer.
    fn extension_layer(&self, key: &(ReceiverKey, String)) -> Option<(&ExtensionsOfName, bool)> {
        if let Some(extensions) = self.own_extensions.get(key) {
            return Some((extensions, true));
        }
        self.imported_extensions
            .get(key)
            .map(|extensions| (extensions, false))
    }

    /// The type of the innermost implicit receiver of the current position: what the first
    /// candidate of its context refers to.
    pub(super) fn implicit_receiver_type(&self) -> Option<Type> {
        self.context_candidates
            .first()
            .map(|candidate| candidate.referent.clone())
    }

    /// The context of the current position, for `E4034`: what its candidates are, or that it
    /// has none.
    pub(super) fn describe_context(&self) -> String {
        let Some(first) = self.context_candidates.first() else {
            return "this position has no receiver".to_string();
        };
        if first.source == ContextSource::LambdaReceiver {
            return format!(
                "the innermost receiver here is '{}', the receiver of this lambda",
                first.referent
            );
        }
        let described: Vec<String> = self
            .context_candidates
            .iter()
            .map(|candidate| match &candidate.source {
                ContextSource::ContextParameter(name) => format!(
                    "the context parameter '{}' has type '{}'",
                    name, candidate.referent
                ),
                _ => format!(
                    "the receiver of the enclosing extension is '{}'",
                    candidate.referent
                ),
            })
            .collect();
        described.join(" and ")
    }

    /// The context argument of a call of `function`, whose context parameter has type
    /// `context`: a shared borrow of the referent of the first context candidate of that type
    /// (D7 of `receiver-lambdas`), or `None` after reporting `E4034`.
    pub(super) fn context_argument(
        &mut self,
        function: &str,
        context: &Type,
        span: Span,
    ) -> Option<ExpressionId> {
        let candidate = self
            .context_candidates
            .iter()
            .find(|candidate| &candidate.referent == context)
            .cloned();
        let Some(candidate) = candidate else {
            let found = self.describe_context();
            self.errors.push(TypeError::MissingContext {
                function: function.to_string(),
                needed: vec![context.clone()],
                found,
                span,
            });
            return None;
        };
        self.builder.use_local(candidate.local, span);
        let node = self.add(ExpressionKind::Local(candidate.local), candidate.ty, span);
        let place = self.deref_until(node, &candidate.referent);
        Some(self.borrow(false, BorrowOrigin::Argument, place))
    }

    /// The context candidate of the binding `symbol`, a receiver or context parameter.
    pub(super) fn context_candidate(
        symbol: &Symbol,
        source: ContextSource,
    ) -> Option<ContextCandidate> {
        let SymbolKind::Variable {
            ty,
            local: Some(local),
            ..
        } = &symbol.kind
        else {
            return None;
        };
        Some(ContextCandidate {
            local: *local,
            ty: ty.clone(),
            referent: peel_references(ty).clone(),
            source,
        })
    }

    /// The extension of one layer's `extensions` that a call in the current context resolves
    /// to: the one whose context type is the referent of the first context candidate that has
    /// one, else the one without a context, else none, naming the layer's contexts. A context
    /// several modules declare is an ambiguity (`E4012`).
    fn choose_by_context(&self, extensions: &ExtensionsOfName, own: bool) -> ExtensionLookup {
        let chosen = self.context_choice(extensions);
        match chosen {
            [] => ExtensionLookup::MissingContext(extensions.contexts()),
            [(_, extension)] => ExtensionLookup::Found {
                extension: Box::new(extension.clone()),
                own,
            },
            // A property has no argument to be chosen by: several files giving one is an
            // ambiguity (`E4012`).
            many if many.iter().any(|(_, extension)| extension.property) => {
                ExtensionLookup::Ambiguous(many.iter().map(|(m, _)| m.clone()).collect())
            }
            // Several functions of one layer: the call's arguments choose among them.
            _ => ExtensionLookup::Overloaded,
        }
    }

    /// The extensions of one layer's `extensions` that a call in the current context may
    /// mean: those whose context type is the referent of the first context candidate that has
    /// some, else those without a context.
    pub(super) fn context_choice<'a>(
        &self,
        extensions: &'a ExtensionsOfName,
    ) -> &'a [(String, Extension)] {
        self.context_candidates
            .iter()
            .map(|candidate| extensions.of_context(&Some(candidate.referent.clone())))
            .find(|declared| !declared.is_empty())
            .unwrap_or_else(|| extensions.of_context(&None))
    }

    // Also ownership: the reference, box and share layers looked through.
    /// The extension `member` of `reached` or of what it reaches through its `&`, `&mut` and
    /// `Heap<T>` layers, the outermost first, with the type it was found on; each layer looked
    /// through is pushed onto `layers`.
    pub(super) fn find_extension_through_indirection(
        &self,
        mut reached: Type,
        member: &str,
        layers: &mut Vec<Layer>,
    ) -> (ExtensionLookup, Type) {
        loop {
            // Several member functions of the name, or one beside extensions of the name: the
            // call's arguments choose, members first (D3 of
            // `class-constructors-and-overloads`).
            if self.member_call_is_overloaded(&reached, member) {
                return (ExtensionLookup::Overloaded, reached);
            }
            // An intrinsic member takes precedence over every extension (D7 of
            // `standard-library`): the list members.
            if let Some(extension) = self.member(&reached, member).filter(|m| !m.property) {
                let found = ExtensionLookup::Found {
                    extension: Box::new(extension.clone()),
                    own: false,
                };
                return (found, reached);
            }
            match self.find_extension(&reached, member) {
                ExtensionLookup::None => {}
                found => return (found, reached),
            }
            // An extension of a supertype applies to a value of a class or interface, as in
            // Kotlin (`Iterable<T>.map` on a `List<Int>`): the nearest ancestor that has one,
            // with the arguments the value gives it; the caller upcasts the receiver to it.
            if let Some(found) = self.ancestor_extension(&reached, member) {
                return found;
            }
            // The members and extensions of an embedded field's type apply to its struct, whose
            // receiver converts to the field (D7 of `library-state`).
            if let Some((_, _, field_ty)) = self.embedded_field(&reached) {
                if let Some(extension) = self.member(&field_ty, member).filter(|m| !m.property) {
                    let found = ExtensionLookup::Found {
                        extension: Box::new(extension.clone()),
                        own: false,
                    };
                    return (found, field_ty);
                }
                match self.find_extension(&field_ty, member) {
                    ExtensionLookup::None => {}
                    found => return (found, field_ty),
                }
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
                _ => return (ExtensionLookup::None, reached),
            }
        }
    }

    /// The extension `member` of the nearest ancestor of `reached`, a class or interface type,
    /// that has one, with that ancestor's type as `reached` gives its arguments: of the
    /// ancestors that have one, the one no other of them is a subtype of (`List<T>.last` before
    /// `Collection<T>.last` on a `MutableList`, whose interfaces are walked by name), the first
    /// in the walk among several. A name no extension of the file or its imports has costs one
    /// set lookup.
    pub(super) fn ancestor_extension(
        &self,
        reached: &Type,
        member: &str,
    ) -> Option<(ExtensionLookup, Type)> {
        if reached.is_comparable_builtin() {
            if !self.receiver_names.contains(member)
                || !self.extension_keys.iter().any(|(_, name)| name == member)
            {
                return None;
            }
            let comparable = Type::Interface {
                id: NominalId::comparable(),
                arguments: vec![reached.clone()],
            };
            return match self.find_extension(&comparable, member) {
                ExtensionLookup::None => None,
                lookup => Some((lookup, comparable)),
            };
        }
        let (Type::Class { id, .. } | Type::Interface { id, .. }) = reached else {
            return None;
        };
        if !self.receiver_names.contains(member)
            || !self.extension_keys.iter().any(|(_, name)| name == member)
        {
            return None;
        }
        let mut found: Vec<(NominalId, ExtensionLookup, Type)> = Vec::new();
        for ancestor in self.types.ancestors(id) {
            // An ancestor without type parameters takes no argument; one whose arguments the
            // value does not give is skipped, not the end of the walk.
            let arguments = if self.types.nominal_parameters(&ancestor).is_empty() {
                Vec::new()
            } else {
                match self.arguments_toward(reached, &ancestor) {
                    Some(arguments) => arguments,
                    None => continue,
                }
            };
            let ty = match self.object_type(&ancestor) {
                Type::Class { id, .. } => Type::Class { id, arguments },
                Type::Interface { id, .. } => Type::Interface { id, arguments },
                _ => continue,
            };
            match self.find_extension(&ty, member) {
                ExtensionLookup::None => {}
                lookup => found.push((ancestor, lookup, ty)),
            }
        }
        if found.len() > 1 {
            // An ancestor that another found one derives from is farther: the nearest stays.
            let farther: Vec<bool> = found
                .iter()
                .map(|(ancestor, _, _)| {
                    found.iter().any(|(other, _, _)| {
                        other != ancestor
                            && self.types.ancestor_references(other).contains(&ancestor)
                    })
                })
                .collect();
            let nearest = farther.iter().position(|farther| !farther).unwrap_or(0);
            let (_, lookup, ty) = found.swap_remove(nearest);
            return Some((lookup, ty));
        }
        found.pop().map(|(_, lookup, ty)| (lookup, ty))
    }

    /// Whether a call of `name` on a value of the class or interface type `reached` chooses
    /// among several candidates: several member functions of the name are visible, or one is
    /// and an extension of the name is too. A name no known type overloads costs one member
    /// lookup, and an extension lookup only when it has a member.
    pub(super) fn member_call_is_overloaded(&self, reached: &Type, name: &str) -> bool {
        let (Type::Class { id, .. } | Type::Interface { id, .. }) = reached else {
            return false;
        };
        let members = if self.overloaded_member_names.contains(name) {
            self.visible_member_functions(id, name).len()
        } else {
            usize::from(self.member(reached, name).is_some_and(|m| !m.property))
        };
        members > 1
            || (members == 1
                && !matches!(self.find_extension(reached, name), ExtensionLookup::None))
    }

    /// Whether the extensions named `member` on the type constructor of `reached` that the file
    /// sees, its own or else its imports', include a property: a read of the name then reads
    /// it, and a call calls the value read (D6 of `core-library-in-prism`).
    pub(super) fn names_extension_property(&self, reached: &Type, member: &str) -> bool {
        let key = (ReceiverKey::of(reached), member.to_string());
        self.own_extensions
            .get(&key)
            .or_else(|| self.imported_extensions.get(&key))
            .is_some_and(|extensions| {
                extensions
                    .by_context
                    .values()
                    .flatten()
                    .any(|(_, extension)| extension.property)
            })
    }

    /// Whether an extension named `name` is visible on the type behind `ty`, at any layer of
    /// references, `Heap<T>` and `?`.
    pub(super) fn extension_named(&self, ty: &Type, name: &str) -> bool {
        let mut ty = ty;
        loop {
            // A property is read like a field (D6 of `core-library-in-prism`).
            if self.names_extension_property(ty, name) {
                return false;
            }
            if !matches!(self.find_extension(ty, name), ExtensionLookup::None) {
                return true;
            }
            match ty {
                Type::Reference { inner, .. }
                | Type::Heap(inner)
                | Type::Rc(inner)
                | Type::Nullable(inner) => ty = inner,
                _ => return false,
            }
        }
    }
}
