//! Uses of the members of generic classes and interfaces (D3 of `generic-classes`).
//!
//! A generic class is compiled once: a parameter, property or result its declaration writes
//! with one of its own type parameters (a *word position*) holds a word whatever the type
//! argument. The checker decides every crossing by the declared position alone, never by the
//! call site:
//!
//! - **into a word position** (an argument, a property write), the value, checked against the
//!   type the use substitutes, is converted to the word: a box for a scalar, the reference
//!   for an object, nothing for a word (D3);
//! - **out of a word position** (a call's result, a property read) into a position of another
//!   type, the word is unboxed, checked, to the substituted type;
//! - **word to word** (the class's own `T` in its body) needs no node.
//!
//! Compile-time cost: one substitution per use of a member (linear in its signature) and at
//! most one node per argument and result.

use super::ownership::peel_indirection;
use super::TypeChecker;
use crate::types::{NominalId, Type};
use prism_ast::Span;
use prism_typed_tree::{CoercionKind, ExpressionId, ExpressionKind};

/// Whether `declared`, a type a member of a generic class or interface declares, is a word
/// position: one of the declaration's type parameters, or its nullable (D3).
pub(super) fn is_word_position(declared: &Type) -> bool {
    match declared {
        Type::Parameter(parameter) => parameter.is_class_parameter(),
        Type::Nullable(inner) => is_word_position(inner),
        _ => false,
    }
}

/// The type a use of a member records for the declared type `declared`, under the class's
/// arguments `arguments` (D3): the word, `Any?`, for a word position, and the substituted type
/// otherwise, which lowers like the declared one since a class's arguments are erased.
pub(super) fn recorded_type(declared: &Type, arguments: &[Type]) -> Type {
    if is_word_position(declared) {
        nullable_any()
    } else {
        declared.substitute(arguments)
    }
}

/// `Any?`, the word a type-parameter position holds (D2).
pub(super) fn nullable_any() -> Type {
    Type::Nullable(Box::new(Type::Any))
}

/// Whether `ty` is a word as a class's or an interface's type parameter is: the parameter or
/// its nullable, which is `Any?` in the bodies compiled once (D11).
pub(super) fn is_class_word(ty: &Type) -> bool {
    match ty {
        Type::Parameter(parameter) => parameter.is_class_parameter(),
        Type::Nullable(inner) => is_class_word(inner),
        _ => false,
    }
}

/// Whether `ty` is a value of a function's type parameter, or its nullable: a type each
/// instance of the function resolves.
fn is_function_parameter(ty: &Type) -> bool {
    match ty {
        Type::Parameter(parameter) => !parameter.is_class_parameter(),
        Type::Nullable(inner) => is_function_parameter(inner),
        _ => false,
    }
}

impl TypeChecker {
    /// The type arguments a member that the class or interface `owner` declares sees on a
    /// value of type `reached` (D6): `reached`'s own arguments when it is `owner`, else the
    /// arguments it gives `owner` through the supertype map, substituted. `None` when `owner`
    /// has no type parameters, when `reached` is written without arguments, and when the
    /// arguments are `owner`'s own parameters (a use in its body, where a word meets a word).
    pub(super) fn member_arguments(&self, reached: &Type, owner: &NominalId) -> Option<Vec<Type>> {
        let given = self.arguments_toward(reached, owner)?;
        let parameters = self.types.nominal_parameters(owner);
        // Two classes' parameters of one name and index compare equal, so the arguments are
        // the owner's own parameters only when they also bound and vary alike: a subclass's
        // `T : Named` given to its superclass's `T` is substituted, its bound with it.
        let own = given.len() == parameters.len()
            && given.iter().zip(parameters).all(|(argument, parameter)| {
                matches!(argument, Type::Parameter(p) if p == parameter
                    && p.upper_bound == parameter.upper_bound
                    && p.variance == parameter.variance
                    && p.is_word == parameter.is_word)
            });
        (!own).then_some(given)
    }

    /// The type an argument of type `found` is matched as against the declared `pattern`, for
    /// inference: when `pattern` names a generic class or interface and `found` is a subtype of
    /// it, under the same references and nullables, the supertype with the arguments `found`
    /// gives it (D6 and D7 of `generic-classes`), so that a `Labeled<Int>` given for a `Box<T>`
    /// makes `T` an `Int`, as in Kotlin. One memoized lookup of the supertype map.
    pub(super) fn supertype_found_for_pattern(&self, pattern: &Type, found: &Type) -> Type {
        match (pattern, found) {
            (Type::Reference { inner: pattern, .. }, Type::Reference { mutable, inner }) => {
                Type::Reference {
                    mutable: *mutable,
                    inner: Box::new(self.supertype_found_for_pattern(pattern, inner)),
                }
            }
            (Type::Nullable(pattern), Type::Nullable(inner)) => {
                self.supertype_found_for_pattern(pattern, inner).nullable()
            }
            (Type::Reference { inner: pattern, .. } | Type::Nullable(pattern), _) => {
                self.supertype_found_for_pattern(pattern, found)
            }
            (
                Type::Class { id: wanted, .. } | Type::Interface { id: wanted, .. },
                Type::Class { id, .. } | Type::Interface { id, .. },
            ) if wanted != id && !self.types.nominal_parameters(wanted).is_empty() => {
                match (
                    self.object_type(wanted),
                    self.arguments_toward(found, wanted),
                ) {
                    (Type::Class { id, .. }, Some(arguments)) => Type::Class { id, arguments },
                    (Type::Interface { id, .. }, Some(arguments)) => {
                        Type::Interface { id, arguments }
                    }
                    _ => found.clone(),
                }
            }
            (Type::Interface { id: wanted, .. }, found)
                if wanted.is_comparable() && found.is_comparable_builtin() =>
            {
                Type::Interface {
                    id: wanted.clone(),
                    arguments: vec![found.clone()],
                }
            }
            _ => found.clone(),
        }
    }

    /// The type arguments a value of type `reached` gives the class or interface `owner`, its
    /// supertype or itself: `None` when `owner` has no type parameters or `reached` is written
    /// without arguments.
    pub(super) fn arguments_toward(&self, reached: &Type, owner: &NominalId) -> Option<Vec<Type>> {
        let reached = match peel_indirection(reached) {
            Type::Nullable(inner) => peel_indirection(inner),
            other => other,
        };
        if reached.is_comparable_builtin() && owner.is_comparable() {
            return Some(vec![reached.clone()]);
        }
        let (id, arguments) = match reached {
            Type::Class { id, arguments } | Type::Interface { id, arguments } => (id, arguments),
            _ => return None,
        };
        let parameters = self.types.nominal_parameters(owner);
        // A type written without its arguments, which only the compiler writes, gives none.
        if parameters.is_empty()
            || (arguments.is_empty() && !self.types.nominal_parameters(id).is_empty())
        {
            return None;
        }
        Some(if id == owner {
            arguments.clone()
        } else {
            let map = self.types.supertype_arguments(id, owner)?;
            map.iter()
                .map(|argument| match argument {
                    // A star given for a bounded parameter of the receiver's class stands for a
                    // value of that bound (Kotlin's `Pen<*>` is a `Holder<out Animal>`).
                    Type::Parameter(parameter)
                        if parameter.upper_bound.as_deref().is_some_and(|bound| {
                            !bound.mentions_parameter()
                        }) && arguments
                            .get(parameter.index as usize)
                            .is_some_and(|given| {
                                matches!(given, Type::Parameter(star) if star.is_star() && star.upper_bound.is_none())
                            }) =>
                    {
                        let mut star = prism_typed_tree::TypeParameter::star();
                        star.upper_bound = parameter.upper_bound.clone();
                        Type::Parameter(star)
                    }
                    _ => argument.substitute(arguments),
                })
                .collect()
        })
    }

    /// Reads the word `word` (a node of type `Any?`, a place when `is_place`) out of a word
    /// position into a value of `target`, the type the use substitutes (D3): nothing for a
    /// word, the checked unbox otherwise. A place is read as a value, never lent: a `Copy`
    /// value is read out of the word in place, anything else from a share of it.
    pub(super) fn read_word(
        &mut self,
        word: ExpressionId,
        target: &Type,
        is_place: bool,
        span: Span,
    ) -> ExpressionId {
        if *target == Type::Error {
            return word;
        }
        let copied = self.is_copy(target);
        // A function's type parameter is resolved by each instance, which reads the word in
        // place and takes a reference only when the type argument is shared.
        let value = if is_place && !copied && !is_function_parameter(target) {
            let ty = self.ty(word);
            self.add(ExpressionKind::Share { place: word }, ty, span)
        } else {
            word
        };
        if target.is_word() && !matches!(target, Type::Any) {
            return value;
        }
        // Another class's parameter is the same word (D11): an upcast that changes no bit.
        let nothing = matches!(target, Type::Nullable(inner) if **inner == Type::Nothing);
        // `Nothing?` is read as the word, of which it is the null alone.
        if nothing {
            return value;
        }
        if is_class_word(target) {
            // The word is read as a value: a place is shared.
            let value = if self.builder.kind(value).is_place() {
                let ty = self.ty(value);
                self.add(ExpressionKind::Share { place: value }, ty, span)
            } else {
                value
            };
            let kind = ExpressionKind::Coerce {
                value,
                kind: CoercionKind::Upcast,
            };
            return self.add(kind, target.clone(), span);
        }
        let kind = ExpressionKind::Coerce {
            value,
            kind: CoercionKind::Unbox,
        };
        self.add(kind, target.clone(), span)
    }

    /// Converts `value`, a node already checked against the type a use substitutes for a word
    /// position, into the word the position holds (D3): `Any?`.
    pub(super) fn word_of(&mut self, value: ExpressionId) -> ExpressionId {
        let found = self.ty(value);
        let word = nullable_any();
        if found == word || found == Type::Error {
            return value;
        }
        let span = self.builder.span_of(value);
        // A class's own parameter is the word already (D11); a function's is resolved by
        // each instance, which boxes a scalar and passes a reference or a word as it is.
        let kind = if is_class_word(&found) {
            CoercionKind::Upcast
        } else if is_function_parameter(&found)
            || (!found.is_word()
                && self.types.has_word_form(&found)
                && !matches!(found, Type::Nothing))
        {
            // A scalar, a string, an object or the nullable of one: one box to the word.
            CoercionKind::Box
        } else {
            return self.coerce_to(value, &word);
        };
        self.add(ExpressionKind::Coerce { value, kind }, word, span)
    }
}

impl TypeChecker {
    /// Whether the node `id` is a value read out of a word position (D3): a coercion of a word
    /// or of a share of one, a temporary that no place is moved out of.
    pub(super) fn is_word_read(&self, id: ExpressionId) -> bool {
        matches!(
            self.builder.kind(id),
            ExpressionKind::Coerce {
                kind: CoercionKind::Unbox | CoercionKind::Upcast,
                ..
            } | ExpressionKind::Share { .. }
        )
    }
}

/// Whether `ty` is a value of a word type parameter (D6): a class's or an interface's, or a
/// function's that is a word, or the nullable of one.
pub(super) fn is_word_parameter(ty: &Type) -> bool {
    match ty {
        Type::Parameter(parameter) => parameter.is_word,
        Type::Nullable(inner) => is_word_parameter(inner),
        _ => false,
    }
}

/// Whether a value of `ty`, a word type parameter or its nullable, may be `null`: its bound is
/// nullable (`Any?` when none is written).
pub(super) fn may_be_null(ty: &Type) -> bool {
    match ty {
        Type::Parameter(parameter) => matches!(parameter.bound_type(), Type::Nullable(_)),
        Type::Nullable(_) => true,
        _ => false,
    }
}

impl TypeChecker {
    /// The node `id`, a value or place of a word type parameter, as the word `Any?` it holds
    /// (D6): read, a place sharing its word, and converted.
    pub(super) fn word_value(&mut self, id: ExpressionId) -> ExpressionId {
        let id = self.peel_indirection_nodes(id);
        let id = self.consume(id);
        self.word_of(id)
    }

    /// The node `id`, a value or place of a word type parameter, as an `Any` whose members of
    /// `Any` (`toString()`, `hashCode()`, `equals`) are called: the word itself, which the
    /// runtime reads as `null` when it is 0 (D6).
    pub(super) fn any_value(&mut self, id: ExpressionId) -> ExpressionId {
        let word = self.word_value(id);
        let span = self.builder.span_of(word);
        let kind = ExpressionKind::Coerce {
            value: word,
            kind: CoercionKind::Upcast,
        };
        self.add(kind, Type::Any, span)
    }
}

impl TypeChecker {
    /// The node `id`, a value of a type parameter bounded by a class or an interface, as a
    /// value of its bound, whose members are then called on it (D6): read as its word and
    /// unboxed, checked, to the bound. `None` for any other node.
    pub(super) fn bound_receiver(&mut self, id: ExpressionId) -> Option<ExpressionId> {
        let ty = self.ty(id);
        let Type::Parameter(parameter) = peel_indirection(&ty) else {
            return None;
        };
        let bound = parameter.upper_bound.as_deref()?.clone();
        if !matches!(bound, Type::Class { .. } | Type::Interface { .. }) {
            return None;
        }
        let word = self.word_value(id);
        let span = self.builder.span_of(word);
        let kind = ExpressionKind::Coerce {
            value: word,
            kind: CoercionKind::Unbox,
        };
        Some(self.add(kind, bound, span))
    }
}

/// The form a parameter or result of an override takes (D9): the word where the member it
/// overrides takes one, its written type elsewhere.
fn conventional(base: &Type, written: &Type) -> Type {
    if is_word_position(base) || (base.is_word() && !written.is_word()) {
        nullable_any()
    } else {
        written.clone()
    }
}

/// Whether a position whose function takes `conventional` and whose callers and body see
/// `written` holds a word that the written type is converted to and from.
pub(super) fn crosses_word(conventional: &Type, written: &Type) -> bool {
    *conventional == nullable_any() && !written.is_word()
}

impl TypeChecker {
    /// The type of the member function keyed `key` that the class or interface `owner`
    /// declares, as its overrides see it: its form once [`TypeChecker::give_override_forms`]
    /// has run for `owner`. Read from the members this file registered, or from the entry of
    /// a class it knows for its contents alone. `Some(None)` for a member that is not a
    /// function; `None` when `owner` declares nothing under `key`.
    fn declared_member_type(&self, owner: &NominalId, key: &str) -> Option<Option<Type>> {
        if let Some(member) = self
            .classes
            .get(owner)
            .and_then(|info| super::inheritance::member_with_key(info, key))
        {
            return Some(match member {
                super::classes::Member::Function(function) => Some(function.extension.symbol.ty()),
                _ => None,
            });
        }
        let (ty, _) = self.hidden_member_signatures.get(owner)?.get(key)?;
        Some(Some(ty.clone()))
    }

    /// Whether the member function keyed `key` of the class or interface `id`, an override,
    /// overrides an operator, directly or through other overrides: an override of an
    /// operator member is an operator whether or not it writes `operator` (D13).
    pub(super) fn overrides_operator(&self, id: &NominalId, key: &str) -> bool {
        let mut owner = id.clone();
        // A chain of overrides ends at its introducer; the bound only guards a cycle, which
        // the supertype checks reject.
        for _ in 0..256 {
            let found = self
                .override_candidates(&owner)
                .into_iter()
                .find_map(|candidate| {
                    if let Some(member) = self
                        .classes
                        .get(&candidate)
                        .and_then(|info| super::inheritance::member_with_key(info, key))
                    {
                        return Some(match member {
                            super::classes::Member::Function(function) => (
                                candidate,
                                function.extension.is_operator,
                                function.modifiers.is_override,
                            ),
                            _ => (candidate, false, false),
                        });
                    }
                    let (_, is_override) =
                        self.hidden_member_signatures.get(&candidate)?.get(key)?;
                    let is_operator = self
                        .hidden_operator_members
                        .contains(&(candidate.clone(), key.to_string()));
                    Some((candidate, is_operator, *is_override))
                });
            match found {
                Some((_, true, _)) => return true,
                Some((next, false, true)) => owner = next,
                _ => return false,
            }
        }
        false
    }

    /// The type of the member keyed `key` that an override in `id` overrides: the nearest
    /// declaration in its supertypes (in the order of [`TypeChecker::override_candidates`]),
    /// whether this file registered its members or knows it for its contents alone. `None`
    /// when no supertype declares it or the nearest declaration is not a function.
    fn overridden_type(&self, id: &NominalId, key: &str) -> Option<Type> {
        self.override_candidates(id)
            .into_iter()
            .find_map(|owner| self.declared_member_type(&owner, key))
            .flatten()
    }

    /// Gives the overrides of the class or interface `id` their forms (D9), after those of
    /// its supertypes, each class once: an override takes the form of the member it
    /// overrides, which a chain of overrides carries down. Every file gives every class it
    /// knows the same forms, from the same declarations (the entries of its imports and of
    /// the types they reach), so a caller and the class's own file agree on each function's
    /// form whatever order they meet the classes in (task 10.1).
    pub(super) fn give_override_forms(&mut self, id: &NominalId) {
        if !self.override_forms_given.insert(id.clone()) {
            return;
        }
        let Some(info) = self.classes.get(id) else {
            return;
        };
        let supertypes: Vec<NominalId> = info
            .superclass
            .iter()
            .chain(info.interfaces.iter())
            .cloned()
            .collect();
        for supertype in &supertypes {
            self.give_override_forms(supertype);
        }
        self.apply_override_conventions(id);
    }

    /// Gives each override of the class or interface `id` whose overridden member declares a
    /// type parameter at a parameter or its result the form of that member (D9): its function
    /// takes and gives words there, whatever its declaration writes, so that a call through any
    /// supertype and through its own class pass the same values. Its written signature is kept
    /// in [`TypeChecker::written_views`] for its callers and its body. An override of a class
    /// this file knows for its contents alone has its form recorded among
    /// [`TypeChecker::hidden_member_signatures`], for the overrides below it.
    fn apply_override_conventions(&mut self, id: &NominalId) {
        let Some(info) = self.classes.get(id) else {
            return;
        };
        let overrides: Vec<String> = info
            .members
            .iter()
            .filter(|(name, member)| {
                !name.contains('#')
                    && member.modifiers().is_override
                    && matches!(member, super::classes::Member::Function(_))
            })
            .map(|(name, _)| name.clone())
            .collect();
        let hidden_overrides: Vec<String> = self
            .hidden_member_signatures
            .get(id)
            .map(|members| {
                members
                    .iter()
                    .filter(|(_, (_, is_override))| *is_override)
                    .map(|(name, _)| name.clone())
                    .collect()
            })
            .unwrap_or_default();
        for name in hidden_overrides {
            let Some(base_ty) = self.overridden_type(id, &name) else {
                continue;
            };
            let Some((written, _)) = self
                .hidden_member_signatures
                .get(id)
                .and_then(|members| members.get(&name))
            else {
                continue;
            };
            if let Some(convention) = convention_of(&base_ty, written) {
                if let Some((form, _)) = self
                    .hidden_member_signatures
                    .get_mut(id)
                    .and_then(|members| members.get_mut(&name))
                {
                    *form = convention;
                }
            }
        }
        for name in overrides {
            let Some(base_ty) = self.overridden_type(id, &name) else {
                continue;
            };
            let Some(super::classes::Member::Function(function)) = self
                .classes
                .get(id)
                .and_then(|info| info.members.get(&name))
            else {
                continue;
            };
            let written = function.extension.symbol.ty();
            let Some(convention) = convention_of(&base_ty, &written) else {
                continue;
            };
            let member = prism_typed_tree::hierarchy::member_symbol(&name).to_string();
            let path = function.extension.path(&member);
            self.written_views.insert(path, written);
            if let Some(super::classes::Member::Function(function)) = self
                .classes
                .get_mut(id)
                .and_then(|info| info.members.get_mut(&name))
            {
                if let crate::scope::SymbolKind::Function { fn_type, .. } =
                    &mut function.extension.symbol.kind
                {
                    *fn_type = convention;
                }
            }
        }
    }
}

/// The form of an override written `written` whose overridden member's form is `base` (D9),
/// when it differs from what is written: the word at each position where the base takes one.
fn convention_of(base: &Type, written: &Type) -> Option<Type> {
    let (
        Type::Fn {
            params: base_params,
            ret: base_ret,
            ..
        },
        Type::Fn {
            is_compose,
            receiver,
            params,
            kinds,
            ret,
        },
    ) = (base, written)
    else {
        return None;
    };
    if base_params.len() != params.len() {
        return None;
    }
    let convention = Type::Fn {
        is_compose: *is_compose,
        receiver: *receiver,
        params: base_params
            .iter()
            .zip(params)
            .map(|(base, written)| conventional(base, written))
            .collect(),
        kinds: kinds.clone(),
        ret: Box::new(conventional(base_ret, ret)),
    };
    (convention != *written).then_some(convention)
}

/// Where the positions of the thunks the checker writes start: past any source text.
pub(super) const THUNK_POSITIONS: usize = 1 << 40;

/// A thunk the checker synthesizes for a class's interface table (D9 of `generic-classes`),
/// together with the implementing supertype its body forwards to when the class inherits the
/// implementation rather than declaring it itself.
#[derive(Debug, Clone)]
pub(crate) struct PendingThunk {
    pub(crate) declaration: prism_ast::FunctionDecl,
    pub(crate) target_owner: Option<(NominalId, NominalId, String)>,
}

/// The machine form of a member's signature `ty`: its types as the stages after the type
/// checker see them, a class's parameters the word (D9).
fn machine_form(ty: &Type) -> Type {
    ty.lowered_classes()
}

/// A written type for `ty`, for a declaration the checker writes.
fn written_type(ty: &Type, span: Span) -> prism_ast::types::Type {
    use prism_ast::types::Type as Written;
    match ty {
        Type::Nullable(inner) => Written::nullable(written_type(inner, span), span),
        Type::Class { id, arguments }
        | Type::Interface { id, arguments }
        | Type::Struct { id, arguments }
        | Type::Enum { id, arguments } => {
            if arguments.is_empty() {
                Written::named(id.name.clone(), span)
            } else {
                Written::generic(
                    id.name.clone(),
                    arguments
                        .iter()
                        .map(|argument| written_type(argument, span))
                        .collect(),
                    span,
                )
            }
        }
        Type::Bool => Written::named("Boolean", span),
        other => Written::named(other.to_string(), span),
    }
}

impl TypeChecker {
    /// The signature, in its machine form, with which the class or interface `owner`
    /// declares the member function named `name`.
    fn member_form(&self, owner: &NominalId, key: &str) -> Option<Type> {
        match self.classes.get(owner)?.members.get(key)? {
            super::classes::Member::Function(function) => {
                Some(machine_form(&function.extension.symbol.ty()))
            }
            _ => None,
        }
    }

    /// The interface among `interface` and those it extends that declares the member keyed
    /// `key`: the introducer whose form an interface call passes.
    fn interface_introducer(&self, interface: &NominalId, key: &str) -> Option<NominalId> {
        let declares = |candidate: &NominalId| {
            self.classes
                .get(candidate)
                .is_some_and(|info| info.members.contains_key(key))
        };
        if declares(interface) {
            return Some(interface.clone());
        }
        self.types
            .implemented_interfaces(interface)
            .into_iter()
            .find(|candidate| declares(candidate))
    }

    /// Whether the class `id` implements the member keyed `key` of its interface `introducer`
    /// by a class's or another interface's member whose form or caller-tracking differs from
    /// the introducer's.
    fn forms_differ(&self, id: &NominalId, key: &str, introducer: &NominalId) -> bool {
        let prism_typed_tree::hierarchy::Implementation::Declared(owner) =
            self.types.implementation(id, key)
        else {
            return false;
        };
        if &owner == introducer {
            return false;
        }
        if self.member_tracks_caller(&owner, key) != self.member_tracks_caller(introducer, key) {
            return true;
        }
        match (
            self.known_member_form(&owner, key),
            self.known_member_form(introducer, key),
        ) {
            (Some(implemented), Some(introduced)) => implemented != introduced,
            _ => false,
        }
    }

    /// The machine form of the member function keyed `key` (named `name`) of `owner`, whether
    /// this file registered its members or knows it for its contents alone.
    fn known_member_form(&self, owner: &NominalId, key: &str) -> Option<Type> {
        self.member_form(owner, key).or_else(|| {
            let (ty, _) = self.hidden_member_signatures.get(owner)?.get(key)?;
            Some(machine_form(ty))
        })
    }

    /// The members the class `id` joins in two forms (D9): a member of an interface the class
    /// implements, filled by a class's or another interface's member whose form or
    /// caller-tracking is not the interface's, unless its superclass joined them already.
    fn joined_members(&self, id: &NominalId) -> Vec<(String, NominalId)> {
        // A class that lists no interface joins nothing its superclass did not, unless it
        // overrides an interface default method inherited by its superclass (which can adopt
        // a different interface's form or caller-tracking than the default's).
        let superclass = self.types.superclass(id).cloned();
        let overrides_interface_default = superclass.as_ref().is_some_and(|superclass| {
            self.classes.get(id).is_some_and(|info| {
                info.members.keys().any(|key| {
                    matches!(
                        self.types.implementation(superclass, key),
                        prism_typed_tree::hierarchy::Implementation::Declared(owner)
                            if self.types.is_interface(&owner)
                    )
                })
            })
        });
        if !overrides_interface_default
            && self
                .types
                .class_hierarchy(id)
                .is_none_or(|hierarchy| hierarchy.interfaces.is_empty())
        {
            return Vec::new();
        }
        let mut thunks: Vec<(String, NominalId)> = Vec::new();
        for interface in self.types.implemented_interfaces(id) {
            for key in self.types.interface_table(&interface) {
                if !key.ends_with("()") {
                    continue;
                }
                let Some(introducer) = self.interface_introducer(&interface, &key) else {
                    continue;
                };
                if thunks.contains(&(key.clone(), introducer.clone()))
                    || !self.forms_differ(id, &key, &introducer)
                {
                    continue;
                }
                let joined_above = superclass.as_ref().is_some_and(|superclass| {
                    let super_impl = self.types.implementation(superclass, &key);
                    let same_or_class_owner = match &super_impl {
                        prism_typed_tree::hierarchy::Implementation::Declared(owner)
                            if self.types.is_interface(owner) =>
                        {
                            self.types.implementation(id, &key) == super_impl
                        }
                        _ => true,
                    };
                    same_or_class_owner
                        && self
                            .types
                            .implemented_interfaces(superclass)
                            .contains(&introducer)
                        && self.forms_differ(superclass, &key, &introducer)
                });
                if !joined_above {
                    thunks.push((key, introducer));
                }
            }
        }
        thunks
    }

    /// Records the thunks of another file's class `id` (D9): the members it joins in two
    /// forms, found by the rule its own file used, so that the tables this file lays out for
    /// a subclass of it fill those positions with its thunks, which its own unit defines.
    pub(super) fn record_imported_thunks(&mut self, id: &NominalId) {
        let thunks = self.joined_members(id);
        if thunks.is_empty() {
            return;
        }
        if let Some(mut hierarchy) = self.types.class_hierarchy(id).cloned() {
            hierarchy.thunks = thunks;
            self.types.set_class_hierarchy(id, hierarchy);
        }
    }

    /// Records the members the class `id` joins in two forms and writes their thunks (D9),
    /// [`Self::joined_members`]. Each thunk takes the interface's form, converts, and calls the
    /// member through the class's table.
    pub(super) fn record_thunks(&mut self, id: &NominalId) {
        let thunks = self.joined_members(id);
        if thunks.is_empty() {
            return;
        }
        let mut declarations = Vec::new();
        let mut built = Vec::new();
        let written: usize = self.pending_thunks.values().map(Vec::len).sum();
        for (key, introducer) in thunks {
            let index = written + declarations.len();
            if let Some(pending) = self.thunk_declaration(id, &key, &introducer, index) {
                declarations.push(pending);
                built.push((key, introducer));
            }
        }
        if !built.is_empty() {
            if let Some(mut hierarchy) = self.types.class_hierarchy(id).cloned() {
                hierarchy.thunks = built;
                self.types.set_class_hierarchy(id, hierarchy);
            }
            self.pending_thunks.insert(id.clone(), declarations);
        }
    }

    /// The declaration of the thunk of the class `id` for the member keyed `key` that
    /// `introducer` introduces: `fun <Class>.<member>#as(<Interface>)(...)`, taking the
    /// introducer's form with the class's arguments substituted, and calling the member with
    /// each word unboxed, checked, to the type the class gives it.
    fn thunk_declaration(
        &self,
        id: &NominalId,
        key: &str,
        introducer: &NominalId,
        index: usize,
    ) -> Option<PendingThunk> {
        use prism_ast::expr::{CallArg, Expr, ExprKind};
        let name = prism_typed_tree::hierarchy::member_symbol(key);
        let super::classes::Member::Function(declared) =
            self.classes.get(introducer)?.members.get(key)?
        else {
            return None;
        };
        let Type::Fn { params, ret, .. } = declared.extension.symbol.ty() else {
            return None;
        };
        let arguments = self
            .types
            .supertype_arguments(id, introducer)
            .map(|arguments| arguments.as_ref().clone())
            .unwrap_or_default();
        let given: Vec<Type> = params
            .iter()
            .map(|param| param.substitute(&arguments))
            .collect();
        let given_ret = ret.substitute(&arguments);
        // A position of its own, past any source text, so that its item is its own.
        let start = THUNK_POSITIONS + index;
        let span = Span {
            start,
            end: start,
            line: 1,
            column: 1,
        };
        let mut thunk_params = Vec::new();
        let mut call_args = Vec::new();
        for (index, (param, given)) in params.iter().zip(&given).enumerate() {
            let parameter = format!("value{}", index);
            let word = is_word_position(param) || param.is_word();
            let declared_ty = if word && !is_word_position(given) {
                nullable_any()
            } else {
                given.clone()
            };
            thunk_params.push(prism_ast::Param {
                annotations: Vec::new(),
                name: parameter.clone(),
                ty: written_type(&declared_ty, span),
                kind: prism_ast::ParameterKind::Plain,
                inline_modifier: prism_ast::InlineModifier::None,
                default_value: None,
                is_vararg: false,
                span,
            });
            let read = Expr::new(ExprKind::Ident(parameter), span);
            let value = if word && !given.is_word() && !is_word_position(given) {
                Expr::new(
                    ExprKind::Cast {
                        expr: Box::new(read),
                        ty: written_type(given, span),
                        safe: false,
                    },
                    span,
                )
            } else {
                read
            };
            call_args.push(CallArg {
                name: None,
                value,
                span,
                is_trailing_lambda: false,
                is_spread: false,
            });
        }
        let ret_ty = if is_word_position(&ret) || ret.is_word() {
            nullable_any()
        } else {
            given_ret
        };
        // A generic class's thunk takes its receiver with the class's own type parameters
        // (`C<T, ...>`), so its body checks once over words with `T` in scope, just as the
        // class's own member functions do.
        let receiver_ty = match self.own_object_type(id) {
            Type::Class { arguments, .. } if arguments.is_empty() => {
                prism_ast::types::Type::named(id.name.clone(), span)
            }
            Type::Class { arguments, .. } => prism_ast::types::Type::generic(
                id.name.clone(),
                arguments
                    .iter()
                    .map(|argument| written_type(argument, span))
                    .collect(),
                span,
            ),
            _ => return None,
        };
        let target_owner = match self.types.implementation(id, key) {
            prism_typed_tree::hierarchy::Implementation::Declared(owner) if owner != *id => {
                Some((id.clone(), owner, name.to_string()))
            }
            _ => None,
        };
        let call = Expr::new(
            ExprKind::Call {
                callee: Box::new(Expr::new(ExprKind::Ident(name.to_string()), span)),
                type_arguments: Vec::new(),
                args: call_args,
            },
            span,
        );
        let declaration = prism_ast::FunctionDecl {
            annotations: Vec::new(),
            context: None,
            visibility: prism_ast::Visibility::Public,
            is_compose: false,
            is_inline: false,
            is_operator: false,
            receiver: Some(Box::new(prism_ast::Receiver {
                ty: receiver_ty,
                mode: prism_ast::ReceiverMode::Consuming,
                span,
            })),
            name: format!(
                "{}#as({})",
                prism_typed_tree::hierarchy::thunk_member_name(key),
                introducer.name
            ),
            type_parameters: Vec::new(),
            params: thunk_params,
            return_type: Some(written_type(&ret_ty, span)),
            body: Some(prism_ast::FunctionBody::Expr(call)),
            library: None,
            span,
        };
        Some(PendingThunk {
            declaration,
            target_owner,
        })
    }
}
