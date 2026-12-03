//! Classes (`classes`): their declarations, members and constructors.
//!
//! A class is a type of its own, [`Type::Class`], whose object holds its stored properties:
//! the fields of the struct definition the type table keeps under the class's identity, the
//! object's contents (D2). A member function, a written getter and a written setter are
//! checked and compiled as functions whose receiver is the class, passed by value (D5), in
//! the shape an extension has, so that calls, defaults and operators need no second
//! machinery; they live in the class's own table, where one hash probe finds a member and a
//! member wins over an extension (D9). A constructor is a function named like its class,
//! whose body this module builds in Kotlin's construction order (D12).
//!
//! What a file is given of a class another file declares is that class's ABI entry (D17):
//! the members that are not private, and the stored properties it reaches in place.

use super::arguments::{parameter_list, CheckedArguments, NormalizedArguments};
use super::bodies::{Inference, InferenceKey, PendingDecl};
use super::extensions::{Extension, ReceiverKey};
use super::ownership::peel_indirection;
use super::{Origin, TypeChecker, THIS};
use crate::error::TypeError;
use crate::scope::{Mutability, Symbol, SymbolKind};
use crate::types::{type_from_abi, NominalId, Type, TypeDef, TypeParameter};
use prism_abi::AbiModifiers;
use prism_ast::decl::SETTER_SUFFIX;
use prism_ast::expr::CallArg;
use prism_ast::{
    ClassDecl, ClassKind, ClassMember, Declaration, Expr, FunctionBody, FunctionDecl, PropertyDecl,
    ReceiverMode, SourceFile, Span, Visibility,
};
use prism_typed_tree::{
    BorrowOrigin, BuiltinFunction, Call, Callee, ClassDef, ClassItem, ClassProperty,
    DeclarationPath, ExpressionId, ExpressionKind, FunctionItem, Item, LocalKind, StatementId,
    StatementKind as TreeStatementKind,
};
use std::collections::HashMap;

/// What the checker knows of a class, the file's own or one it was given.
#[derive(Debug, Clone)]
pub(crate) struct ClassInfo {
    pub(crate) visibility: Visibility,
    /// The package of the declaring file, with dots; empty for the root package.
    pub(crate) package: String,
    /// Whether the declaring file is one of the bundled library.
    pub(crate) in_library: bool,
    /// Whether this file declares the class.
    pub(crate) own: bool,
    /// The class whose body declares it, for a nested class.
    pub(crate) outer: Option<NominalId>,
    /// The members this file may know of, by name.
    pub(crate) members: HashMap<String, Member>,
    /// The keys of the member functions of each name that has one whose key carries its
    /// parameter types, sorted (D2 of `class-constructors-and-overloads`).
    pub(crate) overloads: HashMap<String, Vec<String>>,
    pub(crate) constructors: Vec<Constructor>,
    /// The classes nested in it, by their own names.
    pub(crate) nested: HashMap<String, NominalId>,
    /// The plain parameters of the primary constructor, in scope in initializers and `init`
    /// blocks: what the initializer of a property inferred before its class's constructor is
    /// checked may read.
    pub(crate) plain_parameters: Vec<(String, Type, Span)>,
    /// A class or an interface (D2 of `interfaces-and-inheritance`).
    pub(crate) kind: ClassKind,
    /// `open` or `abstract` before `class`.
    pub(crate) is_open: bool,
    pub(crate) is_abstract: bool,
    /// The superclass, once the supertype list is resolved.
    pub(crate) superclass: Option<NominalId>,
    /// The interfaces it lists, in written order, once resolved.
    pub(crate) interfaces: Vec<NominalId>,
    /// The type arguments the superclass is given, in this type's own type parameters (D6 of
    /// `generic-classes`).
    pub(crate) superclass_arguments: Vec<Type>,
    /// The type arguments each of [`Self::interfaces`] is given.
    pub(crate) interface_arguments: Vec<Vec<Type>>,
    /// Whether the class is a data class whose declaration breaks a rule (`E4044`): its
    /// generated members are not checked, since they would only repeat the error.
    pub(crate) invalid_data_class: bool,
    /// An object or a companion object (D10 of `data-enum-sealed`): its name in a value
    /// position is its instance, and nothing constructs it.
    pub(crate) object: Option<prism_ast::ObjectKind>,
    /// A sealed class or interface (D11 of `data-enum-sealed`), with its direct subtypes this
    /// file may name and how many others it has.
    pub(crate) is_sealed: bool,
    pub(crate) sealed_subtypes: Vec<NominalId>,
    pub(crate) hidden_sealed_subtypes: u32,
}

impl ClassInfo {
    /// The record of a type known by its name alone.
    pub(crate) fn new(
        visibility: Visibility,
        package: String,
        in_library: bool,
        own: bool,
        outer: Option<NominalId>,
        kind: ClassKind,
    ) -> Self {
        ClassInfo {
            visibility,
            package,
            in_library,
            own,
            outer,
            members: HashMap::new(),
            overloads: HashMap::new(),
            constructors: Vec::new(),
            nested: HashMap::new(),
            plain_parameters: Vec::new(),
            kind,
            is_open: false,
            is_abstract: false,
            superclass: None,
            interfaces: Vec::new(),
            superclass_arguments: Vec::new(),
            interface_arguments: Vec::new(),
            invalid_data_class: false,
            object: None,
            is_sealed: false,
            sealed_subtypes: Vec::new(),
            hidden_sealed_subtypes: 0,
        }
    }

    /// Whether it is an interface.
    pub(crate) fn is_interface(&self) -> bool {
        self.kind.is_interface()
    }

    /// Whether a subclass may extend it: `open` or `abstract`.
    pub(crate) fn is_extensible(&self) -> bool {
        self.is_open || self.is_abstract
    }
}

/// A constructor of a class: a function named like the class.
#[derive(Debug, Clone)]
pub(crate) struct Constructor {
    pub(crate) visibility: Visibility,
    pub(crate) symbol: Symbol,
}

/// A member of a class.
#[derive(Debug, Clone)]
pub(crate) enum Member {
    Property(Box<Property>),
    Function(Box<MemberFunction>),
}

impl Member {
    /// The member's visibility.
    pub(crate) fn visibility(&self) -> Visibility {
        match self {
            Member::Property(property) => property.visibility,
            Member::Function(function) => function.visibility,
        }
    }

    /// Its inheritance modifiers, and whether it has a body.
    pub(crate) fn modifiers(&self) -> AbiModifiers {
        match self {
            Member::Property(property) => property.modifiers,
            Member::Function(function) => function.modifiers,
        }
    }
}

/// A property of a class (D11 of `classes`).
#[derive(Debug, Clone)]
pub(crate) struct Property {
    pub(crate) visibility: Visibility,
    /// Its inheritance modifiers (D5 of `interfaces-and-inheritance`), and whether it has a
    /// value or a getter.
    pub(crate) modifiers: AbiModifiers,
    /// The visibility of assignments: the setter's when written, else the property's.
    pub(crate) setter_visibility: Visibility,
    pub(crate) is_var: bool,
    /// The declared type, or the inferred one once inferred. `None` for a property of this
    /// file not inferred yet, and for one of another file whose declaration writes no type.
    pub(crate) ty: Option<Type>,
    /// The index of its backing field in the contents this file sees, when it has one there.
    pub(crate) field: Option<usize>,
    /// Whether a read is a read of the backing field.
    pub(crate) default_getter: bool,
    /// Whether an assignment is a write of the backing field.
    pub(crate) default_setter: bool,
    /// Whether this property is delegated (`by expr`, D2 of `property-delegation`): its backing
    /// field stores the hidden delegate (`<name>#delegate`), checked for early reads.
    pub(crate) is_delegated: bool,
    /// Whether this property is annotated `@Weak` (`weak-references` D2).
    pub(crate) is_weak: bool,
    /// The written getter, read without parentheses.
    pub(crate) getter: Option<Extension>,
    /// The written setter, the function `name#set`.
    pub(crate) setter: Option<Extension>,
    pub(crate) span: Span,
}

/// A member function of a class.
#[derive(Debug, Clone)]
pub(crate) struct MemberFunction {
    pub(crate) visibility: Visibility,
    /// Its inheritance modifiers, and whether it has a body.
    pub(crate) modifiers: AbiModifiers,
    pub(crate) extension: Extension,
    /// Whether its declaration gives its result type (D14 of `classes`).
    pub(crate) written: bool,
    /// Its parameter types as written, which tell it from the other members of its name and
    /// match it with what it overrides (D1 and D2 of `class-constructors-and-overloads`).
    pub(crate) parameters: prism_typed_tree::Signature,
    /// The data class member it is when the compiler declares it (D3 of `data-enum-sealed`).
    pub(crate) generated: Option<prism_ast::GeneratedMember>,
    pub(crate) span: Span,
}

/// The key a member function of an entry has before the hierarchy's keys are given: its name,
/// or with its parameter types when the entry has several functions of its name.
fn abi_function_key(
    class: &prism_abi::AbiClass,
    member: &prism_abi::AbiMember,
    parameters: &prism_typed_tree::Signature,
) -> String {
    let several = class
        .functions
        .iter()
        .filter(|other| other.name == member.name)
        .nth(1)
        .is_some();
    if several {
        prism_typed_tree::hierarchy::function_key_of(&member.name, Some(parameters))
    } else {
        function_key(&member.name)
    }
}

/// Whether the class `class` has a primary constructor: a parameter list, or no secondary
/// constructor (then an implied one without parameters).
pub(super) fn has_primary_constructor(class: &ClassDecl) -> bool {
    class.constructor.is_some() || class.secondary_constructors().next().is_none()
}

/// Gives the symbols of a class's constructors their parameter types when they are overloads:
/// one that other files see when another such one exists, a private one when any other does
/// (D13 of `overloads`).
pub(super) fn set_constructor_signatures(constructors: &mut [Constructor]) {
    let all = constructors.len();
    let visible = constructors
        .iter()
        .filter(|constructor| constructor.visibility != Visibility::Private)
        .count();
    for constructor in constructors.iter_mut() {
        let overloaded = if constructor.visibility == Visibility::Private {
            all > 1
        } else {
            visible > 1
        };
        constructor.symbol.set_signature(overloaded);
    }
}

/// The parameter types of the function symbol `symbol` as its declaration writes them.
pub(crate) fn written_parameters(symbol: &Symbol) -> prism_typed_tree::Signature {
    symbol
        .parameter_signature()
        .unwrap_or(prism_typed_tree::Signature {
            parameters: Vec::new(),
            vararg: None,
        })
}

/// A property of this file whose type comes from its initializer, waiting to be inferred.
#[derive(Debug, Clone)]
pub(crate) struct PendingProperty {
    pub(crate) class: NominalId,
    pub(crate) name: String,
    pub(crate) is_var: bool,
    pub(crate) is_weak: bool,
    pub(crate) delegate: Option<Span>,
    pub(crate) initializer: Expr,
}

/// The order of visibilities, the widest last.
pub(super) fn rank(visibility: Visibility) -> u8 {
    match visibility {
        Visibility::Private => 0,
        Visibility::Protected => 1,
        Visibility::Package => 2,
        Visibility::Internal => 3,
        Visibility::Public => 4,
    }
}

/// The type parameters of a class or an interface as written, before their bounds are lowered:
/// words, each with its variance (D2 of `generic-classes`).
pub(super) fn class_type_parameters(parameters: &[prism_ast::TypeParameter]) -> Vec<TypeParameter> {
    parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| TypeParameter {
            index: index as u32,
            name: parameter.name.clone(),
            owner: prism_typed_tree::ParameterOwner::Class,
            variance: parameter.variance,
            is_word: true,
            ..Default::default()
        })
        .collect()
}

/// The classes of `file`, each before the classes nested in it.
fn classes_of(file: &SourceFile) -> Vec<&ClassDecl> {
    file.declarations
        .iter()
        .filter_map(|declaration| match declaration {
            Declaration::Class(class) => Some(class),
            _ => None,
        })
        .flat_map(|class| class.with_nested())
        .collect()
}

impl TypeChecker {
    pub(super) fn class_id(&self, class: &ClassDecl) -> NominalId {
        NominalId::new(self.module_path.clone(), class.qualified_name.clone())
    }

    /// The visibility `id` has where it is used: its own, or the least of the classes around
    /// it when one of them is less visible (a public class nested in a private one is private
    /// to the file).
    pub(super) fn effective_visibility(&self, id: &NominalId) -> Visibility {
        let mut visibility = Visibility::Public;
        let mut current = Some(id.clone());
        while let Some(id) = current {
            let Some(info) = self.classes.get(&id) else {
                break;
            };
            if rank(info.visibility) < rank(visibility) {
                visibility = info.visibility;
            }
            current = info.outer.clone();
        }
        visibility
    }

    /// The classes around `id`, outermost first, then `id`: the class scope of its body.
    pub(super) fn class_chain(&self, id: &NominalId) -> Vec<NominalId> {
        let mut chain = vec![id.clone()];
        let mut current = id;
        while let Some(outer) = self
            .classes
            .get(current)
            .and_then(|info| info.outer.as_ref())
        {
            chain.push(outer.clone());
            current = outer;
        }
        chain.reverse();
        chain
    }

    // --- Pass 1.

    /// Declares the type of every class of the file, nested ones included, before any
    /// annotation is lowered: an empty class record that [`Self::register_class_members`]
    /// fills.
    pub(super) fn register_class_names(&mut self, file: &SourceFile) {
        for declaration in &file.declarations {
            let Declaration::Class(top) = declaration else {
                continue;
            };
            for class in top.with_nested() {
                let id = self.class_id(class);
                // A file in an import cycle sees its own classes in the ABI of the file that
                // imports it back; its declaration replaces what that ABI said.
                if self.classes.get(&id).is_some_and(|info| !info.own) {
                    self.classes.remove(&id);
                }
                if self.classes.contains_key(&id) {
                    self.errors.push(TypeError::DuplicateSymbol {
                        name: format!("duplicate class '{}'", class.qualified_name),
                        span: class.name_span,
                    });
                    continue;
                }
                self.types.insert_marker(id.clone(), None, Vec::new());
                // Its type parameters are words, their bounds lowered once every name is
                // declared (D2 and D6 of `generic-classes`).
                self.check_type_parameter_names(&class.type_parameters);
                let parameters = class_type_parameters(&class.type_parameters);
                // An interface has no contents: its record is all there is of it (D2 of
                // `interfaces-and-inheritance`).
                if class.kind.is_interface() {
                    self.types.insert_interface(
                        id.clone(),
                        prism_typed_tree::InterfaceDef {
                            is_fun: class.kind == ClassKind::FunInterface,
                            parameters,
                            ..Default::default()
                        },
                    );
                } else {
                    self.types.insert_definition(
                        id.clone(),
                        TypeDef::Struct {
                            parameters,
                            fields: Vec::new(),
                        },
                    );
                    self.types.insert_class(id.clone(), ClassDef::default());
                }
                let outer = class
                    .qualified_name
                    .rsplit_once('.')
                    .map(|(outer, _)| NominalId::new(self.module_path.clone(), outer.to_string()));
                if let Some(outer) = &outer {
                    if let Some(info) = self.classes.get_mut(outer) {
                        if info.nested.insert(class.name.clone(), id.clone()).is_some() {
                            self.errors.push(TypeError::DuplicateSymbol {
                                name: format!("duplicate class '{}'", class.qualified_name),
                                span: class.name_span,
                            });
                        }
                    }
                }
                let mut info = ClassInfo::new(
                    class.visibility,
                    self.current_package.clone().unwrap_or_default(),
                    self.in_library,
                    true,
                    outer,
                    class.kind,
                );
                info.is_open = class.modifiers.is_open;
                // A sealed class is abstract (D11 of `data-enum-sealed`).
                info.is_abstract = class.modifiers.is_abstract
                    || (class.modifiers.is_sealed && !class.kind.is_interface());
                info.is_sealed = class.modifiers.is_sealed;
                info.object = class.object;
                self.classes.insert(id.clone(), info);
                if class.qualified_name == class.name {
                    let is_object = self.is_object_class(&id);
                    let symbol = Symbol::class_decl(
                        id,
                        class.visibility,
                        self.current_package.clone(),
                        class.span,
                    );
                    let symbol = if class.kind.is_interface() {
                        symbol.as_interface()
                    } else {
                        symbol
                    };
                    // An object expression's class is declared where its expression is
                    // checked, inside the scopes of a body (D18 of
                    // `interfaces-and-inheritance`).
                    if is_object {
                        self.env.define_in_module(symbol);
                    } else if let Err(error) = self.env.define(symbol) {
                        self.errors.push(error);
                    }
                }
            }
        }
    }

    /// Records the members and the constructors of every class of the file, once every type
    /// name is declared: its stored properties as the fields of its contents, its member
    /// functions and written accessors as functions with the class as their receiver.
    pub(super) fn register_class_members(&mut self, file: &SourceFile) {
        // The supertypes are registered with the names, before any signature (D4 of
        // `interfaces-and-inheritance`, D6 of `generic-classes`).
        for class in classes_of(file) {
            let id = self.class_id(class);
            if !self.classes.get(&id).is_some_and(|info| info.own) {
                continue;
            }
            let chain = self.class_chain(&id);
            let saved = std::mem::replace(&mut self.class_scope, chain);
            self.register_members_of(class, &id);
            self.class_scope = saved;
        }
        // Validate `@Weak` property target types once every class in the file has its data-class
        // record installed (so forward references to `val`-only data classes are rejected, D2).
        for class in classes_of(file) {
            let id = self.class_id(class);
            if !self.classes.get(&id).is_some_and(|info| info.own) {
                continue;
            }
            if let Some(constructor) = &class.constructor {
                for parameter in &constructor.params {
                    if parameter.property.is_some() && parameter.is_weak() {
                        if let Some(ty) = self
                            .class_property(&id, &parameter.param.name)
                            .and_then(|property| property.ty.clone())
                        {
                            self.check_weak_type(&ty, parameter.param.ty.span);
                        }
                    }
                }
            }
            for member in &class.members {
                if let ClassMember::Property(property) = member {
                    if property.is_weak()
                        && !class.kind.is_interface()
                        && !property.modifiers.is_abstract
                        && !property.is_const
                        && property.delegate.is_none()
                    {
                        if let Some(ty) = self
                            .class_property(&id, &property.name)
                            .and_then(|registered| registered.ty.clone())
                        {
                            let span = property
                                .ty
                                .as_ref()
                                .map_or(property.name_span, |ty| ty.span);
                            self.check_weak_type(&ty, span);
                        }
                    }
                }
            }
        }
        // The keys of overloaded member functions follow from the hierarchy (D2 of
        // `class-constructors-and-overloads`).
        let own: Vec<NominalId> = classes_of(file)
            .into_iter()
            .map(|class| self.class_id(class))
            .filter(|id| self.classes.get(id).is_some_and(|info| info.own))
            .collect();
        self.finish_member_keys(&own);
        // An override that writes no visibility takes its overridden member's, bases first so
        // that a chain of them carries it down.
        let mut ordered: Vec<(&ClassDecl, NominalId, usize)> = classes_of(file)
            .into_iter()
            .map(|class| {
                let id = self.class_id(class);
                let depth = self.types.superclass_chain(&id).len();
                (class, id, depth)
            })
            .collect();
        ordered.sort_by_key(|(_, _, depth)| *depth);
        for (class, id, _) in &ordered {
            if self.classes.get(id).is_some_and(|info| info.own) {
                self.inherit_override_visibilities(class, id);
            }
        }
        // An override takes the form of the member it overrides (D9 of `generic-classes`),
        // bases first so that a chain of overrides carries it down.
        // Only a generic class or interface declares a member in another form: a file that
        // knows none skips the walk. Whether it knows one is decided once, not per object
        // expression, whose class is registered here too (one probe per class, once).
        let any_generic = match self.knows_generic_classes {
            Some(known) => known,
            None => {
                let known = self
                    .classes
                    .keys()
                    .any(|id| !self.types.nominal_parameters(id).is_empty());
                self.knows_generic_classes = Some(known);
                known
            }
        } || ordered
            .iter()
            .any(|(class, _, _)| !class.type_parameters.is_empty());
        if any_generic && !self.imported_conventions_applied {
            self.imported_conventions_applied = true;
            // Another file's classes too, each after its supertypes: an override there takes
            // the form of the member it overrides as the class's own file gave it, which a
            // call from this file must pass (task 10.1).
            let mut imported: Vec<NominalId> = self
                .classes
                .iter()
                .filter(|(id, info)| {
                    // Those given their forms already (the shared tables' classes, D26 of
                    // `kotlin-collections`) are skipped by `give_override_forms` anyway.
                    !info.own
                        && !self.override_forms_given.contains(*id)
                        && (info
                            .members
                            .values()
                            .any(|member| member.modifiers().is_override)
                            || self
                                .hidden_member_signatures
                                .get(*id)
                                .is_some_and(|members| {
                                    members.values().any(|(_, is_override)| *is_override)
                                }))
                })
                .map(|(id, _)| id.clone())
                .collect();
            imported.sort();
            for id in &imported {
                self.give_override_forms(id);
            }
            // Another file's classes join members in two forms by the same rule as in their
            // own file, whose units define the thunks: a subclass declared here fills those
            // positions with them (D9 of `generic-classes`).
            let mut joining: Vec<NominalId> = self
                .classes
                .iter()
                .filter(|(_, info)| !info.own && !info.is_interface())
                .map(|(id, _)| id.clone())
                .collect();
            joining.sort();
            for id in &joining {
                self.record_imported_thunks(id);
            }
        }
        for (_, id, _) in &ordered {
            if any_generic && self.classes.get(id).is_some_and(|info| info.own) {
                self.give_override_forms(id);
            }
        }
        for (_, id, _) in &ordered {
            if self.classes.get(id).is_some_and(|info| info.own) {
                self.record_hierarchy(id);
            }
        }
        for (_, id, _) in &ordered {
            if self.classes.get(id).is_some_and(|info| info.own) {
                self.record_overrides_below(id);
            }
        }
        // The members a class joins in two forms get thunks (D9 of `generic-classes`), bases
        // first so that a subclass sees where its superclass joined them.
        for (_, id, _) in &ordered {
            if self
                .classes
                .get(id)
                .is_some_and(|info| info.own && !info.is_interface())
            {
                self.record_thunks(id);
            }
        }
        self.check_implementations(file);
        // A `fun interface` has one abstract function, which a lambda implements (D18 of
        // `interfaces-and-inheritance`).
        for class in classes_of(file) {
            if class.kind == ClassKind::FunInterface {
                self.check_fun_interface(class);
            }
        }
    }

    /// Lowers the bounds of the type parameters of the file's classes and interfaces, with
    /// their parameters in scope (`T : Comparable<T>`): a class, an interface, `Any` or `Any?`
    /// (D6 of `generic-classes`).
    pub(super) fn register_class_bounds(&mut self, file: &SourceFile) {
        for class in classes_of(file) {
            if class
                .type_parameters
                .iter()
                .all(|parameter| parameter.upper_bound.is_none())
            {
                continue;
            }
            let id = self.class_id(class);
            if !self.classes.get(&id).is_some_and(|info| info.own) {
                continue;
            }
            let chain = self.class_chain(&id);
            let saved = std::mem::replace(&mut self.class_scope, chain);
            let mut parameters = self.types.nominal_parameters(&id).to_vec();
            for (parameter, written) in parameters.iter_mut().zip(&class.type_parameters) {
                let Some(bound) = &written.upper_bound else {
                    continue;
                };
                self.check_annotation_names(bound);
                let lowered = self.lower_type(bound);
                if self.is_valid_bound(&lowered, bound.span) {
                    parameter.upper_bound = Some(Box::new(lowered));
                }
            }
            self.class_scope = saved;
            self.types.set_nominal_parameters(&id, parameters);
        }
    }

    /// Whether `bound` may bound a type parameter: a class, an interface, `Any` or `Any?` (D6
    /// of `generic-classes`); reports `E4044` at `span` otherwise.
    pub(super) fn is_valid_bound(&mut self, bound: &Type, span: Span) -> bool {
        let payload = match bound {
            Type::Nullable(inner) => inner.as_ref(),
            other => other,
        };
        if matches!(
            payload,
            Type::Class { .. } | Type::Interface { .. } | Type::Any | Type::Error
        ) {
            return true;
        }
        self.invalid_class(
            format!(
                "'{}' cannot bound a type parameter: a bound is a class, an interface, 'Any' or 'Any?'",
                bound
            ),
            None,
            span,
        );
        false
    }

    /// The type of a value of the class or interface `id` inside its own body: with its own
    /// type parameters as arguments (`Box<T>` in `class Box<T>`).
    pub(super) fn own_object_type(&self, id: &NominalId) -> Type {
        let arguments: Vec<Type> = self
            .types
            .nominal_parameters(id)
            .iter()
            .map(TypeParameter::as_type)
            .collect();
        match self.object_type(id) {
            Type::Interface { id, .. } => Type::Interface { id, arguments },
            Type::Class { id, .. } => Type::Class { id, arguments },
            other => other,
        }
    }

    /// The type of a value of the class or interface `id`: [`Type::Class`] or
    /// [`Type::Interface`].
    pub(super) fn object_type(&self, id: &NominalId) -> Type {
        if self.classes.get(id).is_some_and(ClassInfo::is_interface) || self.types.is_interface(id)
        {
            Type::plain_interface(id.clone())
        } else {
            Type::plain_class(id.clone())
        }
    }

    /// The function of the member `declaration`, a member function or an accessor of the
    /// class of type `class_ty`, as the class's table keeps it.
    fn member_extension(
        &mut self,
        declaration: &FunctionDecl,
        class_ty: &Type,
        property: bool,
    ) -> Extension {
        let saved = std::mem::replace(&mut self.member_registration, true);
        let symbol = self.function_symbol(declaration);
        self.member_registration = saved;
        Extension {
            mode: ReceiverMode::Consuming,
            receiver: class_ty.clone(),
            module: self.module_path.clone(),
            symbol,
            builtin: None,
            property,
            context: None,
            is_operator: declaration.is_operator,
        }
    }

    /// Whether the member function `declaration` of `class`, annotated `@IterationList`, may
    /// give the list a `for` loop over the class's objects walks (`state-objects` D11): a final
    /// member with a body of a final class, without parameters or type parameters, not
    /// composable, whose written return type is an `ArrayList`, and the class's only one
    /// (`another` says one came before). Reports `E4029` at the annotation otherwise: a loop
    /// calls the member through the class's descriptor, so nothing may override it or give
    /// another kind of list.
    fn check_iteration_list(
        &mut self,
        class: &ClassDecl,
        member: &prism_ast::MemberFunction,
        declaration: &FunctionDecl,
        extension: &Extension,
        another: bool,
    ) -> bool {
        let span = declaration
            .annotations
            .iter()
            .find(|annotation| annotation.name == prism_ast::ITERATION_LIST_ANNOTATION)
            .map_or(declaration.span, |annotation| annotation.span);
        let final_class = !class.kind.is_interface()
            && class.object.is_none()
            && !class.modifiers.is_open
            && !class.modifiers.is_abstract
            && !class.modifiers.is_sealed;
        let returns_array_list = declaration.return_type.is_some()
            && matches!(
                &extension.symbol.kind,
                SymbolKind::Function { fn_type: Type::Fn { ret, .. }, .. }
                    if matches!(
                        ret.as_ref(),
                        Type::Class { id, .. }
                            if id.module == "prism/collections/array_list"
                                && id.name == "ArrayList"
                    )
            );
        let problem = if !final_class {
            Some("'@IterationList' applies only to a member of a final class: a loop calls it through the class's descriptor, which no subclass may change")
        } else if member.modifiers.is_open
            || member.modifiers.is_abstract
            || member.modifiers.is_override
            || declaration.body.is_none()
        {
            Some("'@IterationList' applies only to a final member function with a body")
        } else if !declaration.params.is_empty()
            || !declaration.type_parameters.is_empty()
            || declaration.is_compose
        {
            Some("'@IterationList' applies only to a function without parameters or type parameters that is not composable")
        } else if !returns_array_list {
            Some("'@IterationList' applies only to a function whose written return type is an 'ArrayList'")
        } else if another {
            Some("a class has at most one '@IterationList' member")
        } else {
            None
        };
        if let Some(message) = problem {
            self.errors.push(TypeError::InvalidLibraryDeclaration {
                message: message.to_string(),
                help: Some("'@IterationList' marks the one member of a final class that gives the 'ArrayList' a 'for' loop over its objects walks: 'internal fun iterationList(): ArrayList<T>'".to_string()),
                span,
            });
            return false;
        }
        true
    }

    pub(super) fn invalid_class(&mut self, message: String, help: Option<String>, span: Span) {
        self.errors.push(TypeError::InvalidClassDeclaration {
            message,
            help,
            span,
        });
    }

    fn register_members_of(&mut self, class: &ClassDecl, id: &NominalId) {
        let class_ty = self.own_object_type(id);
        // A type parameter in a member's declared type is a word (D5 of `generic-classes`).
        self.check_member_declared_types(class);
        let interface = class.kind.is_interface();
        let mut members: HashMap<String, Member> = HashMap::new();
        let mut fields: Vec<(String, bool, Type)> = Vec::new();
        let mut checked: Vec<bool> = Vec::new();
        let mut weak: Vec<bool> = Vec::new();
        let mut plain_parameters = Vec::new();
        let mut constructors = Vec::new();
        let mut iteration_list: Option<String> = None;
        let duplicate =
            |checker: &mut Self, members: &HashMap<String, Member>, name: &str, span: Span| {
                let found = members.contains_key(name);
                if found {
                    checker.errors.push(TypeError::DuplicateSymbol {
                        name: format!("duplicate member '{}' in class '{}'", name, class.name),
                        span,
                    });
                }
                found
            };

        // The primary constructor: a function named like the class, and a property for each
        // parameter written with `val` or `var`.
        let constructor_path =
            DeclarationPath::new(self.module_path.clone(), &class.qualified_name);
        // A class whose header has no parameter list and that declares secondary constructors
        // has no primary constructor (D6 of `class-constructors-and-overloads`).
        let has_primary = has_primary_constructor(class);
        let parameters: Vec<&prism_ast::ConstructorParam> = class
            .constructor
            .as_ref()
            .map(|constructor| constructor.params.iter().collect())
            .unwrap_or_default();
        let mut parameter_types = Vec::new();
        for parameter in &parameters {
            self.check_annotation_names(&parameter.param.ty);
            let ty = self.parameter_type(&parameter.param);
            parameter_types.push(ty.clone());
            match parameter.property {
                Some(modifier) => {
                    let name = &parameter.param.name;
                    if duplicate(self, &members, name, parameter.span) {
                        continue;
                    }
                    let visibility = modifier.visibility.unwrap_or(Visibility::Public);
                    let index = fields.len();
                    let is_weak = parameter.is_weak();
                    fields.push((name.clone(), modifier.is_var, ty.property_storage()));
                    checked.push(ty.is_checked_property());
                    weak.push(is_weak);
                    members.insert(
                        name.clone(),
                        Member::Property(Box::new(Property {
                            visibility,
                            modifiers: AbiModifiers {
                                is_open: parameter.modifiers.is_open,
                                is_abstract: false,
                                is_override: parameter.modifiers.is_override,
                                is_final: parameter.modifiers.is_final,
                                has_body: true,
                                tracks_caller: false,
                                gives_iteration_list: false,
                            },
                            setter_visibility: visibility,
                            is_var: modifier.is_var,
                            ty: Some(ty),
                            field: Some(index),
                            default_getter: true,
                            default_setter: modifier.is_var,
                            is_delegated: false,
                            is_weak,
                            getter: None,
                            setter: None,
                            span: parameter.span,
                        })),
                    );
                }
                None => {
                    plain_parameters.push((parameter.param.name.clone(), ty, parameter.param.span))
                }
            }
        }
        if class.is_data() {
            self.check_data_class_declaration(class, &parameter_types);
        } else if let Some(parameter) = parameters
            .iter()
            .find(|parameter| parameter.property.is_some() && parameter.param.is_vararg)
        {
            self.invalid_class(
                "'vararg' properties are not supported yet".to_string(),
                Some("take a 'List' property, or a plain 'vararg' parameter".to_string()),
                parameter.span,
            );
        }
        // An interface has no constructor; an abstract class's is called only by its
        // subclasses' constructors (D5 of `interfaces-and-inheritance`).
        if !interface && has_primary {
            let names: Vec<String> = parameters.iter().map(|p| p.param.name.clone()).collect();
            let defaults = parameters
                .iter()
                .enumerate()
                .map(|(index, parameter)| {
                    parameter.param.default_value.as_ref().map(|default| {
                        prism_ast::default_inputs(default, None, false, &names[..index])
                    })
                })
                .collect();
            let fn_type = Type::Fn {
                is_compose: false,
                receiver: false,
                params: parameter_types,
                ret: Box::new(class_ty.clone()),
            };
            let visibility = class
                .constructor
                .as_ref()
                .and_then(|constructor| constructor.visibility)
                .unwrap_or(Visibility::Public);
            let symbol = Symbol::function_with_defaults(
                class.qualified_name.clone(),
                fn_type,
                names,
                defaults,
                visibility,
                self.current_package.clone(),
                class.name_span,
            )
            .with_module(self.module_path.clone())
            .with_vararg(parameters.iter().position(|p| p.param.is_vararg));
            constructors.push(Constructor { visibility, symbol });
        }
        // The secondary constructors, functions named like the class too, in written order.
        if !interface {
            for secondary in class.secondary_constructors() {
                let names: Vec<String> = secondary.params.iter().map(|p| p.name.clone()).collect();
                let defaults = secondary
                    .params
                    .iter()
                    .enumerate()
                    .map(|(index, parameter)| {
                        parameter.default_value.as_ref().map(|default| {
                            prism_ast::default_inputs(default, None, false, &names[..index])
                        })
                    })
                    .collect();
                let params: Vec<Type> = secondary
                    .params
                    .iter()
                    .map(|parameter| {
                        self.check_annotation_names(&parameter.ty);
                        self.parameter_type(parameter)
                    })
                    .collect();
                let fn_type = Type::Fn {
                    is_compose: false,
                    receiver: false,
                    params,
                    ret: Box::new(class_ty.clone()),
                };
                let visibility = secondary.visibility.unwrap_or(Visibility::Public);
                let symbol = Symbol::function_with_defaults(
                    class.qualified_name.clone(),
                    fn_type,
                    names,
                    defaults,
                    visibility,
                    self.current_package.clone(),
                    secondary.span,
                )
                .with_module(self.module_path.clone())
                .with_vararg(secondary.params.iter().position(|p| p.is_vararg));
                // Two constructors of equal parameter types are one declaration (D1 of
                // `overloads`); the second is still checked, under the error.
                if let Some(earlier) = constructors
                    .iter()
                    .find(|earlier: &&Constructor| earlier.symbol.same_parameter_types(&symbol))
                {
                    self.errors.push(TypeError::DuplicateOverload {
                        declared: symbol.overload_text(),
                        earlier: earlier.symbol.overload_text(),
                        constructor: false,
                        span: secondary.span,
                    });
                }
                constructors.push(Constructor { visibility, symbol });
            }
            // Several constructors are overloads: their symbols carry their parameter types
            // (D2 of `class-constructors-and-overloads`, D13 of `overloads`).
            set_constructor_signatures(&mut constructors);
            // A constructor tracks its caller: an object's creation site is the construction
            // expression (D12).
            for constructor in &constructors {
                self.track_caller.insert(
                    constructor_path
                        .clone()
                        .with_signature(constructor.symbol.signature()),
                );
            }
        }

        let mut function_counts: HashMap<&str, usize> = HashMap::new();
        for member in &class.members {
            if let ClassMember::Function(function) = member {
                *function_counts
                    .entry(function.function.name.as_str())
                    .or_default() += 1;
            }
        }
        for member in &class.members {
            match member {
                ClassMember::Property(property) => {
                    if duplicate(self, &members, &property.name, property.span) {
                        continue;
                    }
                    if (property.getter.is_some()
                        || property.written_setter().is_some()
                        || property.delegate.is_some())
                        && duplicate(self, &members, &function_key(&property.name), property.span)
                    {
                        continue;
                    }
                    let registered = self.register_property(class, id, &class_ty, property);
                    let mut registered = registered;
                    // An abstract property, and one of an interface, has no backing field:
                    // the object's class implements it (D5 of `interfaces-and-inheritance`).
                    let abstract_property = interface || property.modifiers.is_abstract;
                    if property.delegate.is_some() && !abstract_property {
                        // Delegated property: store its hidden delegate in declaration order,
                        // always checked for early reads (D2 of `property-delegation`).
                        registered.field = Some(fields.len());
                        checked.push(true);
                        weak.push(false);
                        fields.push((
                            super::delegation::delegate_field_name(&property.name),
                            false,
                            Type::Error,
                        ));
                    } else if property.is_stored() && !abstract_property {
                        registered.field = Some(fields.len());
                        let storage = registered
                            .ty
                            .as_ref()
                            .map_or(Type::Error, Type::property_storage);
                        checked.push(
                            registered
                                .ty
                                .as_ref()
                                .is_some_and(Type::is_checked_property),
                        );
                        weak.push(registered.is_weak);
                        fields.push((property.name.clone(), property.is_var, storage));
                    }
                    // In its accessors `field` names the backing field (D11): a member
                    // no source can spell, stored where the property is, with the default
                    // accessors.
                    if registered.field.is_some()
                        && !registered.is_delegated
                        && (registered.getter.is_some() || registered.setter.is_some())
                    {
                        members.insert(
                            backing_field_member(&property.name),
                            Member::Property(Box::new(Property {
                                visibility: Visibility::Private,
                                setter_visibility: Visibility::Private,
                                is_var: true,
                                default_getter: true,
                                default_setter: true,
                                is_delegated: false,
                                getter: None,
                                setter: None,
                                ..registered.clone()
                            })),
                        );
                    }
                    members.insert(
                        property.name.clone(),
                        Member::Property(Box::new(registered)),
                    );
                }
                ClassMember::Function(member) => {
                    let declaration = class.member_function(member);
                    // A function and a property may share a name, as in Kotlin, unless the
                    // property's accessor is a function of that name itself.
                    let accessor_clash = matches!(
                        members.get(&declaration.name),
                        Some(Member::Property(property))
                            if property.getter.is_some() || property.setter.is_some()
                    );
                    if accessor_clash {
                        duplicate(self, &members, &declaration.name, declaration.span);
                        continue;
                    }
                    // Functions of one name are overloads, keyed by their parameter types; two
                    // with equal ones are one declaration (D1 of
                    // `class-constructors-and-overloads`). The keys of inherited names are
                    // given once the hierarchy is known (`finish_member_keys`).
                    let extension = self.member_extension(&declaration, &class_ty, false);
                    let parameters = written_parameters(&extension.symbol);
                    let key = if function_counts
                        .get(declaration.name.as_str())
                        .is_some_and(|count| *count > 1)
                    {
                        prism_typed_tree::hierarchy::function_key_of(
                            &declaration.name,
                            Some(&parameters),
                        )
                    } else {
                        function_key(&declaration.name)
                    };
                    if duplicate(self, &members, &key, declaration.span) {
                        continue;
                    }
                    if declaration.is_operator {
                        if !self.check_operator_declaration(&declaration, Some(&class_ty), true) {
                            continue;
                        }
                        // The conventions whose receiver is lent are those of values that are
                        // not objects yet.
                        if !matches!(
                            declaration.name.as_str(),
                            "plus"
                                | "compareTo"
                                | "contains"
                                | "minus"
                                | "times"
                                | "div"
                                | "rem"
                                | "unaryMinus"
                                | "not"
                                | "invoke"
                                | "get"
                                | "set"
                                | "iterator"
                                | "hasNext"
                                | "next"
                                | "getValue"
                                | "setValue"
                        ) && !is_component_name(&declaration.name)
                        {
                            self.invalid_class(
                                format!(
                                    "the operator '{}' is not supported as a member of a class yet",
                                    declaration.name
                                ),
                                Some(
                                    "declare an ordinary member function and call it by name"
                                        .to_string(),
                                ),
                                declaration.span,
                            );
                            continue;
                        }
                    }
                    let written = declaration.return_type.is_some()
                        || !matches!(declaration.body, Some(FunctionBody::Expr(_)));
                    if !written {
                        let key = InferenceKey::Extension {
                            receiver: ReceiverKey::Nominal(id.clone()),
                            name: declaration.name.clone(),
                            context: None,
                            at: declaration.span.start,
                        };
                        self.inference.insert(
                            key,
                            Inference::Pending(Box::new(PendingDecl::Function(
                                declaration.clone(),
                            ))),
                        );
                    }
                    self.note_receiver_name(&declaration.name);
                    if declaration.gives_iteration_list() {
                        let accepted = self.check_iteration_list(
                            class,
                            member,
                            &declaration,
                            &extension,
                            iteration_list.is_some(),
                        );
                        if accepted {
                            iteration_list = Some(key.clone());
                        }
                    }
                    members.insert(
                        key,
                        Member::Function(Box::new(MemberFunction {
                            visibility: declaration.visibility,
                            modifiers: AbiModifiers {
                                is_open: member.modifiers.is_open,
                                is_abstract: member.modifiers.is_abstract,
                                is_override: member.modifiers.is_override,
                                is_final: member.modifiers.is_final,
                                // A data class's generated `equals`, `hashCode` and
                                // `toString` have glue for a body (D2 of `data-enum-sealed`).
                                has_body: declaration.body.is_some() || member.generated.is_some(),
                                tracks_caller: declaration.tracks_caller(),
                                gives_iteration_list: declaration.gives_iteration_list(),
                            },
                            extension,
                            written,
                            parameters,
                            generated: member.generated,
                            span: declaration.span,
                        })),
                    );
                }
                ClassMember::Init(_) | ClassMember::Constructor(_) | ClassMember::Class(_) => {}
            }
        }

        if !interface {
            let parameters = self.types.nominal_parameters(id).to_vec();
            self.types
                .replace_definition(id.clone(), TypeDef::Struct { parameters, fields });
            let hierarchy = self.types.class_hierarchy(id).cloned().unwrap_or_default();
            self.types.insert_class(
                id.clone(),
                ClassDef {
                    checked,
                    weak,
                    imported: false,
                    hierarchy,
                    data: Self::data_class_record(class),
                    opaque: false,
                    iteration_list,
                    weak_candidates: Vec::new(),
                },
            );
        }
        // A bare name is looked for on the receivers in scope only when something is named
        // so (D10): the members' names are such names.
        let names: Vec<String> = members
            .keys()
            .map(|name| prism_typed_tree::hierarchy::member_symbol(name).to_string())
            .collect();
        for name in &names {
            self.note_receiver_name(name);
        }
        if let Some(info) = self.classes.get_mut(id) {
            info.members = members;
            info.constructors = constructors;
            info.plain_parameters = plain_parameters;
        }
    }

    /// The property `property` of `class` as its table keeps it, without its backing field's
    /// index: its type when its declaration gives it, its accessors, and the declaration's own
    /// rules (`E4044`).
    fn register_property(
        &mut self,
        class: &ClassDecl,
        id: &NominalId,
        class_ty: &Type,
        property: &PropertyDecl,
    ) -> Property {
        let visibility = property.visibility.unwrap_or(Visibility::Public);
        let setter_visibility = property.setter_visibility().unwrap_or(visibility);
        if property.initializer.is_some() && class.kind.is_interface() {
            self.invalid_class(
                format!(
                    "the initializer of '{}' is not allowed: an interface holds no state",
                    property.name
                ),
                Some("give the property a getter, 'get() = ...', or leave it abstract".to_string()),
                property.name_span,
            );
        } else if (property.initializer.is_some() || property.delegate.is_some())
            && property.modifiers.is_abstract
        {
            self.errors.push(TypeError::InvalidOverride {
                message: format!(
                    "the abstract property '{}' has no value: its subclasses give it one",
                    property.name
                ),
                help: Some(if property.delegate.is_some() {
                    "remove 'abstract', or the delegate ('by')".to_string()
                } else {
                    "remove 'abstract', or the initializer".to_string()
                }),
                span: property.name_span,
            });
        } else if !property.is_stored() && property.initializer.is_some() {
            self.invalid_class(
                format!(
                    "the initializer of '{}' is not allowed: the property has no backing field, since its accessors are written and do not use 'field'",
                    property.name
                ),
                Some("remove the initializer, or read and write 'field' in an accessor".to_string()),
                property.name_span,
            );
        }
        if !property.is_var && property.setter.is_some() {
            self.invalid_class(
                format!(
                    "the property '{}' is declared 'val', so it has no setter",
                    property.name
                ),
                Some("declare it 'var' to assign it".to_string()),
                property
                    .setter
                    .as_ref()
                    .map_or(property.span, |setter| setter.span),
            );
        }
        if rank(setter_visibility) > rank(visibility) {
            self.invalid_class(
                format!(
                    "the setter of '{}' is '{}', more visible than the property, which is '{}'",
                    property.name, setter_visibility, visibility
                ),
                None,
                property
                    .setter
                    .as_ref()
                    .map_or(property.span, |setter| setter.span),
            );
        }
        // The type its text gives: a written type, or the type of a literal initializer.
        let written = property.ty.clone().or_else(|| {
            let name = property
                .initializer
                .as_ref()
                .and_then(prism_abi::literal_type_name)?;
            Some(prism_ast::Type::named(name, property.name_span))
        });
        let ty = written.as_ref().map(|written| {
            if property.ty.is_some() {
                self.check_annotation_names(written);
            }
            self.lower_type(written)
        });
        let mut getter = None;
        let mut setter = None;
        let is_delegated = property.delegate.is_some();
        let has_accessor = property.getter.is_some() || property.written_setter().is_some();
        if let Some(delegate) = &property.delegate {
            if let Some(written) = &written {
                let declaration = class.abstract_accessor(property, written, false);
                getter = Some(self.member_extension(&declaration, class_ty, true));
                if property.is_var {
                    let declaration = class.abstract_accessor(property, written, true);
                    setter = Some(self.member_extension(&declaration, class_ty, false));
                    self.setter_names.insert(property.name.clone());
                }
            } else {
                if property.is_var {
                    self.setter_names.insert(property.name.clone());
                }
                self.inference.insert(
                    InferenceKey::Property(id.clone(), property.name.clone()),
                    Inference::Pending(Box::new(PendingDecl::Property(PendingProperty {
                        class: id.clone(),
                        name: property.name.clone(),
                        is_var: property.is_var,
                        is_weak: false,
                        delegate: Some(delegate.by_span),
                        initializer: delegate.expr.clone(),
                    }))),
                );
            }
        } else {
            match (&written, has_accessor) {
                (None, true) => self.invalid_class(
                    format!(
                        "the property '{}' has a written accessor, so it declares its type",
                        property.name
                    ),
                    Some(format!(
                        "write the type after the name, as in '{} {}: Type'",
                        if property.is_var { "var" } else { "val" },
                        property.name
                    )),
                    property.name_span,
                ),
                // An abstract property is read and assigned through accessors without a body,
                // which the object's class implements (D5 of `interfaces-and-inheritance`).
                (Some(written), false)
                    if property.modifiers.is_abstract || class.kind.is_interface() =>
                {
                    let declaration = class.abstract_accessor(property, written, false);
                    getter = Some(self.member_extension(&declaration, class_ty, true));
                    if property.is_var {
                        let declaration = class.abstract_accessor(property, written, true);
                        setter = Some(self.member_extension(&declaration, class_ty, false));
                        self.setter_names.insert(property.name.clone());
                    }
                }
                (Some(written), true) => {
                    if let Some(mut declaration) = class.getter_function(property) {
                        declaration.return_type = Some(written.clone());
                        getter = Some(self.member_extension(&declaration, class_ty, true));
                    }
                    if property.is_var {
                        if let Some(declaration) = class.setter_function(property, written) {
                            setter = Some(self.member_extension(&declaration, class_ty, false));
                            self.setter_names.insert(property.name.clone());
                        }
                    }
                }
                _ => {}
            }
            if ty.is_none() {
                if let Some(initializer) = &property.initializer {
                    self.inference.insert(
                        InferenceKey::Property(id.clone(), property.name.clone()),
                        Inference::Pending(Box::new(PendingDecl::Property(PendingProperty {
                            class: id.clone(),
                            name: property.name.clone(),
                            is_var: property.is_var,
                            is_weak: property.is_weak(),
                            delegate: None,
                            initializer: initializer.clone(),
                        }))),
                    );
                }
            }
        }
        Property {
            visibility,
            modifiers: AbiModifiers {
                is_open: property.modifiers.is_open,
                is_abstract: property.modifiers.is_abstract,
                is_override: property.modifiers.is_override,
                is_final: property.modifiers.is_final,
                has_body: if class.kind.is_interface() {
                    property.getter.is_some()
                } else {
                    !property.modifiers.is_abstract
                },
                tracks_caller: property.tracks_caller(),
                gives_iteration_list: false,
            },
            setter_visibility,
            is_var: property.is_var,
            ty,
            field: None,
            default_getter: !is_delegated && getter.is_none(),
            default_setter: !is_delegated && property.is_var && setter.is_none(),
            is_delegated,
            is_weak: property.is_weak(),
            getter,
            setter,
            span: property.span,
        }
    }

    // --- What another file declares.

    /// Records the class `id` that another file declares, from its ABI entry `class`: its
    /// contents as this file sees them (D18 of `classes`), and, when the file can see the
    /// class, its members and constructors.
    pub(super) fn ingest_class(
        &mut self,
        id: &NominalId,
        visibility: Visibility,
        package: &str,
        in_library: bool,
        class: &prism_abi::AbiClass,
    ) {
        // A class first reached through a signature is known for its contents alone
        // (`Visibility::Private`); the import of its file then gives its members.
        if let Some(known) = self.classes.get(id) {
            if known.own
                || known.visibility != Visibility::Private
                || visibility == Visibility::Private
            {
                return;
            }
        }
        let interface = class.kind.is_interface();
        let (fields, record) = crate::types::class_contents_from_abi(class);
        let class_parameters = crate::types::class_type_parameters_from_abi(&class.type_parameters);
        self.types.insert_marker(id.clone(), None, Vec::new());
        if interface {
            self.types
                .insert_interface(id.clone(), crate::types::interface_from_abi(class));
        } else {
            self.types.insert_definition(
                id.clone(),
                TypeDef::Struct {
                    parameters: class_parameters.clone(),
                    fields: fields.clone(),
                },
            );
            self.types.insert_class(id.clone(), record);
        }
        self.member_owners.borrow_mut().clear();
        self.member_sets.borrow_mut().clear();
        self.table_positions.borrow_mut().clear();
        self.note_seen_nominal(&id.name, id);
        let class_arguments: Vec<Type> = class_parameters
            .iter()
            .map(TypeParameter::as_type)
            .collect();
        let class_ty = if interface {
            Type::Interface {
                id: id.clone(),
                arguments: class_arguments,
            }
        } else {
            Type::Class {
                id: id.clone(),
                arguments: class_arguments,
            }
        };
        let visible = match visibility {
            Visibility::Public => true,
            Visibility::Internal => in_library == self.in_library,
            Visibility::Package => package == self.current_package.as_deref().unwrap_or(""),
            Visibility::Private | Visibility::Protected => false,
        };
        let outer = id
            .name
            .rsplit_once('.')
            .map(|(outer, _)| NominalId::new(id.module.clone(), outer.to_string()));
        let mut info = ClassInfo::new(
            visibility,
            package.to_string(),
            in_library,
            false,
            outer,
            class.kind,
        );
        info.is_open = class.is_open;
        info.is_abstract = class.is_abstract;
        info.is_sealed = class.is_sealed;
        info.object = if class.is_companion {
            Some(prism_ast::ObjectKind::Companion)
        } else if class.is_object {
            Some(prism_ast::ObjectKind::Object)
        } else {
            None
        };
        info.sealed_subtypes = class
            .sealed_subtypes
            .iter()
            .map(|name| NominalId::new(id.module.clone(), name.clone()))
            .collect();
        info.hidden_sealed_subtypes = class.hidden_sealed_subtypes;
        let hierarchy = crate::types::class_hierarchy_from_abi(class);

        info.superclass = hierarchy.superclass;
        info.interfaces = hierarchy.interfaces;
        info.superclass_arguments = hierarchy.superclass_arguments;
        info.interface_arguments = hierarchy.interface_arguments;
        // A class reached through an import's signature (`Visibility::Private` here) has its
        // members too: a subtype the file imports inherits them, and a use on a value of the
        // class itself is `E4014` at the receiver ([`Self::reject_unimported_receiver`]; owner's
        // decision 6 of `kotlin-collections`). Its entry is in the importing file's key already
        // (`reachable_definitions`), so no dependency is added.
        if visible || visibility == Visibility::Private {
            self.hidden_member_signatures.remove(id);
            if visible {
                self.exported_nominals.insert(id.clone());
            }
            let package = Some(package.to_string()).filter(|package| !package.is_empty());
            let function = |member: &prism_abi::AbiMember, name: String| {
                let params: Vec<Type> = member
                    .params
                    .iter()
                    .map(|parameter| type_from_abi(&parameter.ty, &class_parameters))
                    .collect();
                let vararg = member.params.iter().position(|p| p.is_vararg);
                let inline_parameters = crate::scope::inline_parameters_of(
                    member.is_inline,
                    &params,
                    member.params.iter().map(|p| p.inline_modifier),
                    vararg,
                );
                let fn_type = Type::Fn {
                    is_compose: member.is_compose,
                    receiver: false,
                    params,
                    ret: Box::new(
                        member
                            .return_type
                            .as_ref()
                            .map_or(Type::Error, |ty| type_from_abi(ty, &class_parameters)),
                    ),
                };
                Symbol::function_with_defaults(
                    name,
                    fn_type,
                    member.params.iter().map(|p| p.name.clone()).collect(),
                    member
                        .params
                        .iter()
                        .map(|p| p.default.is_some().then_some(p.default_inputs))
                        .collect(),
                    member.visibility,
                    package.clone(),
                    Span::dummy(),
                )
                .with_module(id.module.clone())
                .with_vararg(vararg)
                .with_inline_parameters(inline_parameters)
            };
            let extension = |symbol: Symbol, property: bool, is_operator: bool| Extension {
                mode: ReceiverMode::Consuming,
                receiver: class_ty.clone(),
                module: id.module.clone(),
                symbol,
                builtin: None,
                property,
                context: None,
                is_operator,
            };
            for constructor in &class.constructors {
                info.constructors.push(Constructor {
                    visibility: constructor.visibility,
                    symbol: function(constructor, id.name.clone()),
                });
            }
            set_constructor_signatures(&mut info.constructors);
            for constructor in &info.constructors {
                self.track_caller.insert(
                    DeclarationPath::new(id.module.clone(), id.name.clone())
                        .with_signature(constructor.symbol.signature()),
                );
            }
            for member in &class.functions {
                self.note_receiver_name(&member.name);
                let parameters = crate::types::abi_signature(member, &class_parameters);
                // Keyed as the record keys it until the hierarchy's keys are given
                // (`finish_member_keys`).
                let key = abi_function_key(class, member, &parameters);
                info.members.insert(
                    key,
                    Member::Function(Box::new(MemberFunction {
                        visibility: member.visibility,
                        modifiers: member.modifiers,
                        extension: extension(
                            function(member, member.name.clone()),
                            false,
                            member.is_operator,
                        ),
                        written: member.return_type.is_some(),
                        parameters,
                        generated: member
                            .generated
                            .then(|| prism_ast::GeneratedMember::named(&member.name))
                            .flatten(),
                        span: Span::dummy(),
                    })),
                );
            }
            for property in &class.properties {
                let ty = property
                    .ty
                    .as_ref()
                    .map(|ty| type_from_abi(ty, &class_parameters));
                // A property a subclass may replace is read and written through its accessors,
                // which its file gives it (D9 of `interfaces-and-inheritance`).
                let through_accessors = interface || property.is_overridable();
                let default_getter = property.default_getter && !through_accessors;
                let default_setter = property.default_setter && !through_accessors;
                let accessor = |name: String,
                                params: Vec<Type>,
                                names: Vec<String>,
                                ret: Type,
                                compose: bool| {
                    Symbol::function_with_defaults(
                        name,
                        Type::function(compose, params, ret),
                        names.clone(),
                        vec![None; names.len()],
                        property.visibility,
                        package.clone(),
                        Span::dummy(),
                    )
                    .with_module(id.module.clone())
                };
                let getter = match (&ty, default_getter) {
                    (Some(ty), false) => Some(extension(
                        accessor(
                            property.name.clone(),
                            Vec::new(),
                            Vec::new(),
                            ty.clone(),
                            property.compose_getter,
                        ),
                        true,
                        false,
                    )),
                    _ => None,
                };
                let setter = match (&ty, property.is_var && !default_setter) {
                    (Some(ty), true) => {
                        self.setter_names.insert(property.name.clone());
                        Some(extension(
                            accessor(
                                format!("{}{}", property.name, SETTER_SUFFIX),
                                vec![ty.clone()],
                                vec!["value".to_string()],
                                Type::Unit,
                                false,
                            ),
                            false,
                            false,
                        ))
                    }
                    _ => None,
                };
                self.note_receiver_name(&property.name);
                info.members.insert(
                    property.name.clone(),
                    Member::Property(Box::new(Property {
                        visibility: property.visibility,
                        modifiers: property.modifiers,
                        setter_visibility: property.setter_visibility,
                        is_var: property.is_var,
                        ty,
                        field: fields
                            .iter()
                            .position(|(name, _, _)| name == &property.name),
                        default_getter,
                        default_setter,
                        is_delegated: false,
                        is_weak: property.is_weak,
                        getter,
                        setter,
                        span: Span::dummy(),
                    })),
                );
            }
            for nested in &class.nested {
                let own = nested.rsplit('.').next().unwrap_or(nested).to_string();
                info.nested
                    .insert(own, NominalId::new(id.module.clone(), nested.clone()));
            }
        } else {
            // A class or interface known for its contents alone: the declared types of its
            // member functions, from which an override in another file takes its form (D9
            // and task 10.1 of `generic-classes`). A class that is not generic counts too: a
            // member it introduces gives its overrides its own form.
            let mut signatures: HashMap<String, (Type, bool)> = class
                .functions
                .iter()
                .map(|member| {
                    let params = member
                        .params
                        .iter()
                        .map(|parameter| type_from_abi(&parameter.ty, &class_parameters))
                        .collect();
                    let ret = member
                        .return_type
                        .as_ref()
                        .map_or(Type::Error, |ty| type_from_abi(ty, &class_parameters));
                    let parameters = crate::types::abi_signature(member, &class_parameters);
                    (
                        abi_function_key(class, member, &parameters),
                        (
                            Type::function(member.is_compose, params, ret),
                            member.modifiers.is_override,
                        ),
                    )
                })
                .collect();
            for property in &class.properties {
                if let Some(ty) = property
                    .ty
                    .as_ref()
                    .map(|ty| type_from_abi(ty, &class_parameters))
                {
                    signatures.insert(
                        property.name.clone(),
                        (
                            Type::function(property.compose_getter, Vec::new(), ty.clone()),
                            property.modifiers.is_override,
                        ),
                    );
                    if property.is_var {
                        signatures.insert(
                            format!("{}{}", property.name, SETTER_SUFFIX),
                            (
                                Type::function(false, vec![ty], Type::Unit),
                                property.modifiers.is_override,
                            ),
                        );
                    }
                }
            }
            self.hidden_member_signatures.insert(id.clone(), signatures);
            for member in class.functions.iter().filter(|member| member.is_operator) {
                let parameters = crate::types::abi_signature(member, &class_parameters);
                self.hidden_operator_members
                    .insert((id.clone(), abi_function_key(class, member, &parameters)));
            }
        }
        self.classes.insert(id.clone(), info);
    }

    // --- Lookups.

    /// Whether a member of the class `id` declared with `visibility` is visible where the
    /// checker is: `private` in the body of the class, of the classes nested in it and in the
    /// lambdas written there; the other levels as for any declaration (D14 of `classes`).
    pub(super) fn class_member_visible(&self, id: &NominalId, visibility: Visibility) -> bool {
        let Some(info) = self.classes.get(id) else {
            return false;
        };
        match visibility {
            Visibility::Public => true,
            Visibility::Private => self.class_scope.contains(id),
            Visibility::Internal => info.in_library == self.in_library,
            Visibility::Package => info.package == self.current_package.as_deref().unwrap_or(""),
            // In the bodies of the class and of its subclasses (D5 of
            // `interfaces-and-inheritance`).
            Visibility::Protected => self.protected_visible(id),
        }
    }

    /// The entry `key` of the table of the class `id` when it is visible where the checker
    /// is. A member that is not visible takes no part in resolving a name.
    fn visible_member(&self, id: &NominalId, key: &str) -> Option<&Member> {
        let member = self.classes.get(id)?.members.get(key)?;
        let visibility = match member {
            Member::Property(property) => property.visibility,
            Member::Function(function) => function.visibility,
        };
        self.class_member_visible(id, visibility).then_some(member)
    }

    /// The member `name` of the class `id` that is visible where the checker is: its member
    /// function, which a call names, or else its property.
    pub(super) fn class_member(&self, id: &NominalId, name: &str) -> Option<&Member> {
        self.visible_member(id, &function_key(name))
            .or_else(|| {
                // An overloaded name: the first of its functions the class declares. A name no
                // known type overloads costs nothing more.
                if !self.overloaded_member_names.contains(name) {
                    return None;
                }
                let set = self.member_functions(id, name);
                let (_, key) = set
                    .iter()
                    .find(|(owner, key)| owner == id && self.visible_member(id, key).is_some())?;
                self.visible_member(id, key)
            })
            .or_else(|| self.visible_member(id, name))
    }

    /// The member functions named `name` of the class or interface `id`, each key once, with
    /// the type that declares it: what `id` declares, then what it inherits, its superclasses
    /// nearest first, then its interfaces, a key that a nearer type declares hiding the
    /// inherited one (D1 of `class-constructors-and-overloads`). Visible or not; computed once
    /// per type and name.
    pub(super) fn member_functions(
        &self,
        id: &NominalId,
        name: &str,
    ) -> std::rc::Rc<Vec<(NominalId, String)>> {
        let cache_key = (id.clone(), name.to_string());
        if let Some(found) = self.member_sets.borrow().get(&cache_key) {
            return found.clone();
        }
        let mut found: Vec<(NominalId, String)> = Vec::new();
        let mut owners: Vec<NominalId> = vec![id.clone()];
        owners.extend(self.types.ancestors(id));
        for owner in owners {
            let Some(info) = self.classes.get(&owner) else {
                continue;
            };
            let single = function_key(name);
            let keys: Vec<&String> = match info.overloads.get(name) {
                Some(keys) => keys.iter().collect(),
                None => match info.members.get_key_value(&single) {
                    Some((key, Member::Function(_))) => vec![key],
                    _ => Vec::new(),
                },
            };
            for key in keys {
                match found.iter().position(|(_, known)| known == key) {
                    // An interface declaring a key again below another: the nearer one.
                    Some(index) => {
                        if self.types.is_interface(&owner)
                            && self
                                .types
                                .implemented_interfaces(&owner)
                                .contains(&found[index].0)
                        {
                            found[index].0 = owner.clone();
                        }
                    }
                    None => found.push((owner.clone(), key.clone())),
                }
            }
        }
        let found = std::rc::Rc::new(found);
        self.member_sets
            .borrow_mut()
            .insert(cache_key, found.clone());
        found
    }

    /// The member functions named `name` of the class or interface `id` that are visible where
    /// the checker is, each with the type that declares it and its key.
    pub(super) fn visible_member_functions(
        &self,
        id: &NominalId,
        name: &str,
    ) -> Vec<(NominalId, String)> {
        self.member_functions(id, name)
            .iter()
            .filter(|(owner, key)| self.visible_member(owner, key).is_some())
            .cloned()
            .collect()
    }

    /// The member function named `name` that the class or interface `id` itself declares with
    /// the parameter types of `extension`: the overload a call chose.
    pub(super) fn member_function_like(
        &self,
        id: &NominalId,
        name: &str,
        extension: &Extension,
    ) -> Option<&MemberFunction> {
        let wanted = extension.symbol.parameter_signature();
        if !self.overloaded_member_names.contains(name) {
            return self
                .member_function_with_key(id, &function_key(name))
                .filter(|function| function.extension.symbol.parameter_signature() == wanted);
        }
        let set = self.member_functions(id, name);
        set.iter()
            .filter(|(owner, _)| owner == id)
            .find_map(|(_, key)| {
                let function = self.member_function_with_key(id, key)?;
                (function.extension.symbol.parameter_signature() == wanted).then_some(function)
            })
    }

    /// The member function the class or interface `id` of this file declares at `span`.
    pub(super) fn member_function_at(
        &self,
        id: &NominalId,
        name: &str,
        span: Span,
    ) -> Option<&MemberFunction> {
        let info = self.classes.get(id).filter(|info| info.own)?;
        let at = |key: &String| match info.members.get(key) {
            Some(Member::Function(function)) if function.span == span => Some(&**function),
            _ => None,
        };
        at(&function_key(name)).or_else(|| info.overloads.get(name)?.iter().find_map(at))
    }

    /// The constructors of the class `id` visible where the checker is, in declaration order:
    /// the candidates of a construction (D5 of `class-constructors-and-overloads`).
    pub(super) fn visible_constructors(&self, id: &NominalId) -> Vec<&Constructor> {
        match self.classes.get(id) {
            Some(info) => info
                .constructors
                .iter()
                .filter(|constructor| self.class_member_visible(id, constructor.visibility))
                .collect(),
            None => Vec::new(),
        }
    }

    /// The member function keyed `key` of the class or interface `owner`.
    pub(super) fn member_function_with_key(
        &self,
        owner: &NominalId,
        key: &str,
    ) -> Option<&MemberFunction> {
        match self.classes.get(owner)?.members.get(key)? {
            Member::Function(function) => Some(function),
            Member::Property(_) => None,
        }
    }

    /// The visibility of the member `name` of the class `id` when it exists and no member of
    /// that name is visible where the checker is.
    pub(super) fn hidden_class_member(&self, id: &NominalId, name: &str) -> Option<Visibility> {
        if self.class_member(id, name).is_some() {
            return None;
        }
        let members = &self.classes.get(id)?.members;
        let member = members
            .get(name)
            .or_else(|| members.get(&function_key(name)))?;
        Some(match member {
            Member::Property(property) => property.visibility,
            Member::Function(function) => function.visibility,
        })
    }

    /// The property `name` of the class `id`, when it is visible here.
    pub(super) fn class_property(&self, id: &NominalId, name: &str) -> Option<&Property> {
        match self.visible_member(id, name)? {
            Member::Property(property) => Some(property),
            Member::Function(_) => None,
        }
    }

    /// The member function `name` of the class `id`, when it is visible here.
    pub(super) fn class_function(&self, id: &NominalId, name: &str) -> Option<&MemberFunction> {
        match self.visible_member(id, &function_key(name))? {
            Member::Function(function) => Some(function),
            Member::Property(_) => None,
        }
    }

    /// The function a class's table keeps under `name` for calls and reads: a member function,
    /// a written getter, or, for `name#set`, a written setter.
    pub(super) fn class_member_extension(&self, id: &NominalId, name: &str) -> Option<&Extension> {
        if let Some(property) = name.strip_suffix(SETTER_SUFFIX) {
            return self.class_property(id, property)?.setter.as_ref();
        }
        match self.class_member(id, name)? {
            Member::Function(function) => Some(&function.extension),
            Member::Property(property) => property.getter.as_ref(),
        }
    }

    /// The `E4007` of a use, at `span`, of the member `name` of class `id` that is hidden
    /// there.
    pub(super) fn hidden_member_error(
        &self,
        id: &NominalId,
        name: &str,
        visibility: Visibility,
        span: Span,
    ) -> TypeError {
        TypeError::HiddenMember {
            member: Some(name.to_string()),
            class: id.name.clone(),
            visibility,
            span,
        }
    }

    /// The class a type name written as the expression `expr` names: a class in scope by its
    /// name, a class nested in one of the classes around the body being checked by its own
    /// name, or `Outer.Inner`.
    pub(super) fn class_named(&self, expr: &Expr) -> Option<NominalId> {
        match &expr.kind {
            prism_ast::ExprKind::Ident(name) => self.class_named_by(name),
            prism_ast::ExprKind::MemberAccess {
                target,
                member,
                is_safe_nav: false,
            } => {
                let outer = self.class_named(target)?;
                self.classes.get(&outer)?.nested.get(member).cloned()
            }
            _ => None,
        }
    }

    /// The class the bare name `name` names where the checker is, unless a local hides it.
    pub(super) fn class_named_by(&self, name: &str) -> Option<NominalId> {
        if self.env.resolves_to_local(name) {
            return None;
        }
        self.class_type_head(name)
    }

    /// The class the bare type name `name` names where the checker is: a class nested in one
    /// of the classes around the body being checked, innermost first, or a class in scope.
    fn class_type_head(&self, name: &str) -> Option<NominalId> {
        for scope in self.class_scope.iter().rev() {
            if let Some(nested) = self
                .classes
                .get(scope)
                .and_then(|info| info.nested.get(name))
            {
                return Some(nested.clone());
            }
        }
        match &self.env.lookup_type(name)?.kind {
            crate::scope::SymbolKind::Class { id, .. } => Some(id.clone()),
            _ => None,
        }
    }

    /// The class the written type name `name` names: a bare name, or a dotted `Outer.Inner`.
    pub(super) fn class_type_named(&self, name: &str) -> Option<NominalId> {
        let mut parts = name.split('.');
        let mut id = self.class_type_head(parts.next()?)?;
        for part in parts {
            id = self.classes.get(&id)?.nested.get(part)?.clone();
        }
        Some(id)
    }

    /// The extension `f` as it is checked when its receiver is a class: it receives the
    /// object, another reference to it, where an extension on any other type borrows its
    /// receiver (D5 of `classes`). `None` for any other declaration.
    pub(super) fn class_receiver_declaration(&self, f: &FunctionDecl) -> Option<FunctionDecl> {
        let receiver = f.receiver.as_ref()?;
        if receiver.mode == ReceiverMode::Consuming {
            return None;
        }
        let prism_ast::types::TypeKind::Named { name, .. } = &receiver.ty.kind else {
            return None;
        };
        self.class_type_named(name)?;
        let mut declaration = f.clone();
        if let Some(receiver) = declaration.receiver.as_mut() {
            receiver.mode = ReceiverMode::Consuming;
        }
        Some(declaration)
    }

    /// Reports what an extension `f` on the class `id` may not be (D5, D9 and D23 of
    /// `classes`): declared with a receiver mode, a hook or an `equals` operator, or named
    /// like a member of its own file's class that is visible there. Gives whether it is
    /// registered.
    pub(super) fn check_class_extension(&mut self, f: &FunctionDecl, id: &NominalId) -> bool {
        let written_mode = f.receiver.as_ref().map(|receiver| receiver.mode);
        let hook = f.is_operator && matches!(f.name.as_str(), "drop" | "clone");
        if let (false, Some(mode @ (ReceiverMode::Mutable | ReceiverMode::Consuming))) =
            (hook, written_mode)
        {
            let word = if mode == ReceiverMode::Mutable {
                "mut"
            } else {
                "consuming"
            };
            self.invalid_class(
                format!(
                    "an extension on the class '{}' takes no receiver mode: every reference to an object can change it",
                    id.name
                ),
                Some(format!("remove '{}'", word)),
                f.span,
            );
        }
        if f.is_operator {
            let message = match f.name.as_str() {
                "drop" => Some(format!(
                    "the class '{}' has no destructor in this version: a drop hook is declared for a struct or an enum",
                    id.name
                )),
                "clone" => Some(format!(
                    "a value of the class '{}' is shared, never copied: a class has no clone hook",
                    id.name
                )),
                "equals" => Some(format!(
                    "values of the class '{}' are equal when they are one object: 'equals' needs 'override', which is not supported yet",
                    id.name
                )),
                _ => None,
            };
            if let Some(message) = message {
                self.invalid_class(message, None, f.span);
                return false;
            }
        }
        let own = self.classes.get(id).is_some_and(|info| info.own);
        // A member the class inherits hides the extension too (D6 of
        // `interfaces-and-inheritance`).
        // Only a member with the extension's parameter types hides it: an extension of other
        // parameter types is reached when no member accepts a call (D3 of
        // `class-constructors-and-overloads`).
        let shadowed = own && self.has_object_member(id, &f.name) && {
            let functions = self.member_functions(id, &f.name);
            functions.is_empty() || {
                let parameters: Vec<Type> =
                    f.params.iter().map(|p| self.parameter_type(p)).collect();
                functions.iter().any(|(owner, key)| {
                    self.member_function_with_key(owner, key)
                        .is_some_and(|function| function.parameters.parameters == parameters)
                })
            }
        };
        if shadowed {
            self.errors.push(TypeError::DuplicateSymbol {
                name: format!(
                    "{}.{}: the class declares a member of this name, which a call or a read always means",
                    id.name, f.name
                ),
                span: f.span,
            });
            return false;
        }
        true
    }

    /// Records the type `ty` inferred for the property `name` of the class `id` of this file:
    /// in its table, and as the storage of its backing field.
    fn set_property_type(&mut self, id: &NominalId, name: &str, ty: Type) {
        let Some(Member::Property(property)) = self
            .classes
            .get_mut(id)
            .and_then(|info| info.members.get_mut(name))
        else {
            return;
        };
        property.ty = Some(ty.clone());
        if !property.is_delegated {
            if let Some(index) = property.field {
                self.types.set_class_property(
                    id,
                    index,
                    ty.property_storage(),
                    ty.is_checked_property(),
                );
            }
        }
    }

    /// Before the property `name` of class `id` is read at `span`, infers its type if it
    /// still waits for it (D14 of `classes`).
    pub(super) fn ensure_property_inferred(&mut self, id: &NominalId, name: &str, span: Span) {
        if self.classes.get(id).is_some_and(|info| info.own) {
            self.ensure_key_inferred(&InferenceKey::Property(id.clone(), name.to_string()), span);
        }
    }

    /// Infers the type of the pending property `pending` from its initializer, checked in a
    /// body of its own that is discarded: what the constructor's body will check again, in
    /// its place, against the type found here. Only a property used before its class's
    /// constructor is checked pays for it.
    pub(super) fn infer_property_type(&mut self, pending: &PendingProperty) {
        let reported = self.errors.len();
        let scope = self.class_chain(&pending.class);
        let saved_scope = std::mem::replace(&mut self.class_scope, scope);
        let saved_constructing = self.constructing.take();
        self.env.enter_scope();
        let class_ty = self.class_this_type(&pending.class);
        let this = self.bind_local(
            THIS,
            class_ty,
            Mutability::Val,
            LocalKind::Receiver,
            pending.initializer.span,
        );
        self.define_local(this);
        let parameters = self
            .classes
            .get(&pending.class)
            .map(|info| info.plain_parameters.clone())
            .unwrap_or_default();
        for (name, ty, span) in parameters {
            let symbol = self.bind_local(&name, ty, Mutability::Val, LocalKind::Parameter, span);
            self.define_local(symbol);
        }
        let value = self.with_origin(Origin::Value, |c| {
            c.with_consuming(true, |c| c.infer_expr(&pending.initializer))
        });
        if let Some(by_span) = pending.delegate {
            let delegate_ty = self.ty(value);
            let before_resolve = self.errors.len();
            let _ = self.resolve_delegated_property(
                &pending.class,
                &pending.name,
                pending.is_var,
                None,
                &delegate_ty,
                by_span,
            );
            self.env.exit_scope();
            self.constructing = saved_constructing;
            self.class_scope = saved_scope;
            // Errors from resolving `getValue`/`setValue` run once here and are kept;
            // errors from the delegate expression itself are reported in the constructor body.
            let resolve_errors: Vec<_> = self.errors.drain(before_resolve..).collect();
            let mut kept = Vec::new();
            for error in self.errors.drain(reported..) {
                if matches!(error, TypeError::CannotInferType { .. }) {
                    kept.push(error);
                }
            }
            self.errors.extend(kept);
            self.errors.extend(resolve_errors);
            return;
        }
        let ty = self.property_type_of(value, &pending.name, pending.initializer.span, false);
        let ty = if pending.is_weak {
            self.infer_weak_type(ty, pending.initializer.span, false)
        } else {
            ty
        };
        self.env.exit_scope();
        self.constructing = saved_constructing;
        self.class_scope = saved_scope;
        // What the initializer reports is reported where the constructor checks it; a type
        // that depends on itself is reported here, where it is found.
        let mut kept = Vec::new();
        for error in self.errors.drain(reported..) {
            if matches!(error, TypeError::CannotInferType { .. }) {
                kept.push(error);
            }
        }
        self.errors.extend(kept);
        self.set_property_type(&pending.class, &pending.name, ty);
    }

    /// The type a property named `name` takes from its initializer `value`: its type, which
    /// must be one a property can hold. `report` says whether to report one that cannot.
    fn property_type_of(
        &mut self,
        value: ExpressionId,
        name: &str,
        span: Span,
        report: bool,
    ) -> Type {
        let ty = self.ty(value);
        let unusable = match &ty {
            Type::Nothing | Type::Unit => Some("has no value to store"),
            Type::Nullable(inner) if **inner == Type::Nothing => Some("is only 'null'"),
            other if other.reference_outside_functions().is_some() => Some("holds a borrow"),
            _ => None,
        };
        match unusable {
            Some(why) => {
                if report {
                    self.invalid_class(
                        format!(
                            "the type of the property '{}' cannot be taken from its initializer, which {} ('{}')",
                            name, why, ty
                        ),
                        Some("write the property's type after its name".to_string()),
                        span,
                    );
                }
                Type::Error
            }
            None => ty,
        }
    }

    // --- Pass 2.

    /// Checks the bodies of the class `class` and of the classes nested in it: its constructor,
    /// then its member functions and written accessors.
    pub(super) fn check_class(&mut self, class: &ClassDecl) {
        let id = self.class_id(class);
        if !self.classes.get(&id).is_some_and(|info| info.own) {
            return;
        }
        let chain = self.class_chain(&id);
        let saved = std::mem::replace(&mut self.class_scope, chain);
        // Infer any unannotated delegated properties before checking overrides and bodies so
        // their property types and synthesized accessor extensions are available everywhere.
        for member in &class.members {
            if let ClassMember::Property(property) = member {
                if property.delegate.is_some() && property.ty.is_none() {
                    self.ensure_property_inferred(&id, &property.name, property.span);
                }
            }
        }
        // Two members of one key and different parameter types, which no thunk joins (D4 of
        // `class-constructors-and-overloads`).
        let joined = self.check_member_joins(&id, class.name_span);
        // The thunks the class defines, bodies of its own (D9 of `generic-classes`).
        for thunk in self.pending_thunks.remove(&id).unwrap_or_default() {
            if joined {
                let saved_target = std::mem::replace(&mut self.thunk_target, thunk.target_owner);
                self.check_function_body(&thunk.declaration);
                self.thunk_target = saved_target;
            }
        }
        self.check_overrides(class, &id);
        if !class.kind.is_interface() {
            self.check_constructor(class, &id);
        }
        for member in &class.members {
            match member {
                // An abstract member has no body to check.
                ClassMember::Function(member) if member.function.body.is_none() => {}
                // A data class whose declaration is rejected has members that would repeat it.
                ClassMember::Function(member)
                    if member.generated.is_some()
                        && self
                            .classes
                            .get(&id)
                            .is_some_and(|info| info.invalid_data_class) => {}
                ClassMember::Function(member) => {
                    if self
                        .member_function_at(&id, &member.function.name, member.function.span)
                        .is_none()
                    {
                        continue;
                    }
                    let declaration = class.member_function(member);
                    let key = InferenceKey::Extension {
                        receiver: ReceiverKey::Nominal(id.clone()),
                        name: declaration.name.clone(),
                        context: None,
                        at: declaration.span.start,
                    };
                    if self.inference.contains_key(&key) {
                        self.ensure_key_inferred(&key, declaration.span);
                    } else {
                        self.check_function_body(&declaration);
                    }
                }
                ClassMember::Property(property) => {
                    let Some(Member::Property(registered)) = self
                        .classes
                        .get(&id)
                        .and_then(|info| info.members.get(&property.name))
                    else {
                        continue;
                    };
                    if registered.span != property.span {
                        continue;
                    }
                    if property.delegate.is_some() {
                        self.check_delegated_property_accessors(class, &id, property);
                        continue;
                    }
                    let (has_getter, has_setter) =
                        (registered.getter.is_some(), registered.setter.is_some());
                    let written = property.ty.clone().or_else(|| {
                        let name = property
                            .initializer
                            .as_ref()
                            .and_then(prism_abi::literal_type_name)?;
                        Some(prism_ast::Type::named(name, property.name_span))
                    });
                    let Some(written) = written else {
                        continue;
                    };
                    if has_getter {
                        if let Some(mut declaration) = class.getter_function(property) {
                            declaration.return_type = Some(written.clone());
                            self.accessor_of = Some(property.name.clone());
                            self.check_function_body(&declaration);
                        }
                    }
                    if has_setter {
                        if let Some(declaration) = class.setter_function(property, &written) {
                            self.accessor_of = Some(property.name.clone());
                            self.check_function_body(&declaration);
                        }
                    }
                    self.accessor_of = None;
                }
                ClassMember::Class(nested) => self.check_class(nested),
                ClassMember::Init(_) | ClassMember::Constructor(_) => {}
            }
        }
        if let Some(captured) = self.object_delegated_captures.get(&id).cloned() {
            for (alias_name, capture_span) in captured {
                self.check_captured_delegated_property_accessors(&id, &alias_name, capture_span);
            }
        }
        self.class_scope = saved;
    }

    /// The place of the backing field `index`, named `name`, of the object the local `this`
    /// refers to, of the field's storage type.
    fn this_storage(
        &mut self,
        this: prism_typed_tree::LocalId,
        id: &NominalId,
        index: usize,
        name: &str,
        span: Span,
    ) -> ExpressionId {
        let class_ty = Type::plain_class(id.clone());
        self.builder.use_local(this, span);
        let object = self.add(ExpressionKind::Local(this), class_ty.clone(), span);
        let contents = class_ty.shared_contents().expect("a class has contents");
        let contents = self.add(ExpressionKind::Deref { pointer: object }, contents, span);
        let storage = self
            .types
            .instantiated_field(id, &[], index)
            .unwrap_or(Type::Error);
        self.add(
            ExpressionKind::Field {
                base: contents,
                index,
                name: name.to_string(),
            },
            storage,
            span,
        )
    }

    /// The statement that stores `value`, of the property's type, in the backing field
    /// `index` of `this`.
    fn store_property(
        &mut self,
        this: prism_typed_tree::LocalId,
        id: &NominalId,
        index: usize,
        name: &str,
        value: ExpressionId,
        span: Span,
    ) -> StatementId {
        let target = self.this_storage(this, id, index, name, span);
        let storage = self.ty(target);
        let value = self.coerce_to(value, &storage);
        let value = if self.types.is_weak_property(id, index)
            && storage != Type::Error
            && self.ty(value) != Type::Error
        {
            self.add(ExpressionKind::WeakMake { value }, storage, span)
        } else {
            value
        };
        self.builder.add_statement(
            TreeStatementKind::Assign {
                target,
                value,
                initializing: false,
            },
            span,
        )
    }

    /// Checks the constructor of `class` (D12 of `classes`, D14 of
    /// `interfaces-and-inheritance`): for a final class one function named like it; for an open
    /// or abstract class an initializer `<class>#init`, which runs the construction steps on an
    /// object it is given, and, unless the class is abstract, the function named like it, which
    /// makes the object and calls the initializer.
    fn check_constructor(&mut self, class: &ClassDecl, id: &NominalId) {
        let Some(info) = self.classes.get(id) else {
            return;
        };
        let (extensible, is_abstract) = (info.is_extensible(), info.is_abstract);
        let secondaries: Vec<&prism_ast::SecondaryConstructor> =
            class.secondary_constructors().collect();
        if secondaries.is_empty() {
            if extensible {
                self.check_constructor_body(class, id, ConstructorBody::Initializer, None, 0);
                if !is_abstract {
                    self.check_constructor_body(class, id, ConstructorBody::Allocating, None, 0);
                }
            } else {
                self.check_constructor_body(class, id, ConstructorBody::Whole, None, 0);
            }
            return;
        }
        // Every constructor of a class with secondary ones has an initializer, which a
        // delegation and a subclass call, and an allocating function (D6 of
        // `class-constructors-and-overloads`).
        let has_primary = class.constructor.is_some();
        if has_primary {
            self.check_constructor_body(class, id, ConstructorBody::Initializer, None, 0);
            if !is_abstract {
                self.check_constructor_body(class, id, ConstructorBody::Allocating, None, 0);
            }
        }
        let first = usize::from(has_primary);
        let mut initializers_reported = has_primary;
        for (offset, secondary) in secondaries.iter().enumerate() {
            let mut view = self.secondary_view(class, id, secondary);
            // No `super(...)` calls the superclass's constructor without arguments, which it
            // must have (Kotlin's "explicit 'this' or 'super' call is required").
            if !has_primary && secondary.delegation.is_none() {
                if let Some(superclass) = self
                    .classes
                    .get(id)
                    .and_then(|info| info.superclass.clone())
                {
                    if !self.has_constructor_without_arguments(&superclass) {
                        self.invalid_class(
                            format!(
                                "'{}' has no constructor without arguments, so this constructor must call one",
                                superclass.name
                            ),
                            Some("write ': super(...)' with its arguments, or ': this(...)'".to_string()),
                            secondary.span,
                        );
                        for supertype in &mut view.supertypes {
                            supertype.arguments = None;
                        }
                    }
                }
            }
            let index = first + offset;
            let errors_before = self.errors.len();
            self.check_constructor_body(
                &view,
                id,
                ConstructorBody::Initializer,
                Some(secondary),
                index,
            );
            // The property initializers and `init` blocks are checked in each constructor that
            // does not delegate, and their errors reported once (D6 of
            // `class-constructors-and-overloads`).
            if secondary.delegation.is_none() || secondary.super_call {
                if initializers_reported {
                    // Only an error reported before is dropped: one this constructor alone
                    // causes must stop the build, since its body was not judged.
                    let new: Vec<TypeError> = self
                        .errors
                        .drain(errors_before..)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .filter(|error| {
                            matches!(error, TypeError::PropertyNotInitialized { .. })
                                || !self.errors.contains(error)
                        })
                        .collect();
                    self.errors.extend(new);
                }
                initializers_reported = true;
            }
            if !is_abstract {
                self.check_constructor_body(
                    &view,
                    id,
                    ConstructorBody::Allocating,
                    Some(secondary),
                    index,
                );
            }
        }
        self.check_delegation_cycles(id, &secondaries, first);
    }

    /// The class `class` as the secondary constructor `secondary` constructs it: its
    /// parameters as plain parameters of a primary constructor, and its `super(...)`
    /// arguments, or none, as the superclass's in the supertype list.
    fn secondary_view(
        &self,
        class: &ClassDecl,
        id: &NominalId,
        secondary: &prism_ast::SecondaryConstructor,
    ) -> ClassDecl {
        let mut view = class.clone();
        // Its bodies are kept under its own spans: the initializer under the constructor's,
        // the allocating function under the word `constructor`'s.
        view.span = secondary.span;
        // (Items are kept by where they start, so the second starts one column later.)
        view.name_span = Span::new(
            secondary.span.start + 1,
            secondary.span.start + "constructor".len(),
            secondary.span.line,
            secondary.span.column + 1,
        );
        view.constructor = Some(prism_ast::PrimaryConstructor {
            visibility: secondary.visibility,
            has_keyword: true,
            params: secondary
                .params
                .iter()
                .map(|param| prism_ast::ConstructorParam {
                    property: None,
                    modifiers: prism_ast::Modifiers::default(),
                    param: param.clone(),
                    span: param.span,
                })
                .collect(),
            span: secondary.span,
        });
        if class.constructor.is_none() {
            let superclass = self
                .classes
                .get(id)
                .and_then(|info| info.superclass.clone());
            let arguments = match &secondary.delegation {
                Some((arguments, _)) if secondary.super_call => arguments.clone(),
                _ => Vec::new(),
            };
            for supertype in &mut view.supertypes {
                let written = supertype.ty.to_string();
                let head = written.split('<').next().unwrap_or("").to_string();
                if superclass.as_ref().is_some_and(|superclass| {
                    superclass.name.rsplit('.').next() == Some(head.as_str())
                }) {
                    supertype.arguments = Some(arguments.clone());
                    supertype.span = match &secondary.delegation {
                        Some((_, span)) => *span,
                        None => secondary.span,
                    };
                }
            }
        }
        view
    }

    /// Whether the class `id` has a constructor visible here that takes no argument: every
    /// parameter has a default or is a `vararg`.
    fn has_constructor_without_arguments(&self, id: &NominalId) -> bool {
        self.visible_constructors(id)
            .iter()
            .any(|constructor| match &constructor.symbol.kind {
                SymbolKind::Function {
                    fn_type: Type::Fn { params, .. },
                    defaults,
                    vararg,
                    ..
                } => (0..params.len()).all(|index| {
                    *vararg == Some(index) || defaults.get(index).is_some_and(Option::is_some)
                }),
                _ => false,
            })
    }

    /// Reports `E4044` at each secondary constructor of the class `id` whose `this(...)`
    /// delegations lead back to it; `first` is the index of the first of `secondaries` among
    /// the class's constructors.
    fn check_delegation_cycles(
        &mut self,
        id: &NominalId,
        secondaries: &[&prism_ast::SecondaryConstructor],
        first: usize,
    ) {
        let targets = std::mem::take(&mut self.delegation_targets);
        for (offset, secondary) in secondaries.iter().enumerate() {
            let start = first + offset;
            let mut current = start;
            for _ in 0..=secondaries.len() {
                let Some(next) = targets.get(&(id.clone(), current)) else {
                    break;
                };
                if *next == start {
                    self.invalid_class(
                        "the delegations of these constructors form a cycle: one of them must call the primary constructor or 'super(...)'".to_string(),
                        Some("make one of them call another constructor that ends the chain".to_string()),
                        secondary.span,
                    );
                    break;
                }
                current = *next;
            }
        }
    }

    /// Checks one body of the constructor of `class`, as `body` says: its body makes the object
    /// (or takes it, for an initializer) and binds `this` to it, runs the superclass's
    /// initializer, stores each `val` or `var` parameter in its property, runs the property
    /// initializers and `init` blocks in the order they are written, and gives `this`. An
    /// allocating body calls the initializer instead of the steps.
    fn check_constructor_body(
        &mut self,
        class: &ClassDecl,
        id: &NominalId,
        body: ConstructorBody,
        secondary: Option<&prism_ast::SecondaryConstructor>,
        index: usize,
    ) {
        let class_ty = Type::plain_class(id.clone());
        // An overloaded constructor's functions carry its parameter types (D2 of
        // `class-constructors-and-overloads`).
        let signature = self
            .classes
            .get(id)
            .and_then(|info| info.constructors.get(index))
            .and_then(|constructor| constructor.symbol.signature());
        let path = match body {
            ConstructorBody::Initializer => DeclarationPath::new(
                self.module_path.clone(),
                initializer_name(&class.qualified_name),
            ),
            _ => DeclarationPath::new(self.module_path.clone(), &class.qualified_name),
        }
        .with_signature(signature.clone());
        // `this(...)`: the constructor runs another of its class on the object, then its body.
        let delegation = secondary.and_then(|secondary| {
            secondary
                .delegation
                .as_ref()
                .filter(|_| !secondary.super_call)
        });
        let previous = self.start_body(path.clone());
        let errors_before = self.errors.len();
        let previous_in_function = std::mem::replace(&mut self.in_function, true);
        let outer_candidates = std::mem::take(&mut self.context_candidates);
        let previous_return = self.current_expected_return.take();
        self.push_compose_context(false);
        self.env.enter_scope();

        // The parameters, each default checked before its parameter is bound, as a
        // function's.
        let parameters: Vec<&prism_ast::ConstructorParam> = class
            .constructor
            .as_ref()
            .map(|constructor| constructor.params.iter().collect())
            .unwrap_or_default();
        let mut bound = Vec::new();
        let mut declared = Vec::new();
        for parameter in &parameters {
            let p = &parameter.param;
            let ty = self.parameter_type(p);
            let inputs = (
                self.builder.body_mut().parameters.clone(),
                self.builder.closure_depth(),
            );
            let saved_inputs = self.default_inputs.replace(inputs);
            self.push_compose_context(false);
            let saved_in_default = std::mem::replace(&mut self.in_default, true);
            let default_ty = ty.clone();
            let default = p.default_value.as_ref().map(|default| {
                self.with_consuming(true, |c| {
                    c.check_argument(default, &default_ty, Origin::Value)
                })
            });
            self.in_default = saved_in_default;
            self.pop_compose_context();
            self.default_inputs = saved_inputs;
            self.builder.body_mut().defaults.push(default);
            let symbol = self.bind_local(
                &p.name,
                ty.clone(),
                Mutability::Val,
                LocalKind::Parameter,
                p.span,
            );
            let local = Self::local_of(&symbol).expect("a bound local");
            self.builder.body_mut().parameters.push(local);
            self.define_local(symbol.clone());
            bound.push((symbol, local, parameter.property.is_some()));
            declared.push((p.name.clone(), ty));
        }

        // `this`: the object made here, or, in an initializer, the one given last.
        let mut statements = Vec::new();
        let span = class.name_span;
        let this_symbol = self.bind_local(
            THIS,
            class_ty.clone(),
            Mutability::Val,
            if body == ConstructorBody::Initializer {
                LocalKind::Parameter
            } else {
                LocalKind::Let
            },
            span,
        );
        let this = Self::local_of(&this_symbol).expect("a bound local");
        if body == ConstructorBody::Initializer {
            self.builder.body_mut().parameters.push(this);
            self.builder.body_mut().defaults.push(None);
        } else {
            // The allocating constructor of an open class calls its initializer, whose entry
            // can raise before any property is written: the object is zeroed, so that the error
            // releases nothing it holds (D13 of `error-unwinding`).
            let allocation = self.add(
                ExpressionKind::Call(Call {
                    callee: Callee::Builtin(BuiltinFunction::ObjectAllocate { zeroed: true }),
                    arguments: Vec::new(),
                    parameters: Vec::new(),
                    inline_parameters: prism_typed_tree::InlineParameters::NONE,
                    type_arguments: Vec::new(),
                    evaluation_order: Vec::new(),
                    has_receiver: false,
                    has_context: false,
                    is_compose: false,
                    operator: None,
                    keeps: Vec::new(),
                }),
                class_ty.clone(),
                span,
            );
            statements.push(self.builder.add_statement(
                TreeStatementKind::Let {
                    local: this,
                    initializer: allocation,
                },
                span,
            ));
        }
        // The allocating body of an open class calls its initializer with every parameter.
        if body == ConstructorBody::Allocating {
            let arguments: Vec<ExpressionId> = bound
                .iter()
                .map(|(_, local, _)| {
                    let ty = self.builder.body().locals[*local].ty.clone();
                    self.builder.use_local(*local, span);
                    let read = self.add(ExpressionKind::Local(*local), ty, span);
                    self.consume(read)
                })
                .collect();
            let statement =
                self.initializer_call(id, &declared, arguments, this, span, signature.clone());
            statements.push(statement);
        }
        // An object expression's captures are stored before the superclass's construction,
        // which may call an override that reads them (D18 of `interfaces-and-inheritance`).
        let captures_first = self.is_object_class(id);
        if captures_first && body != ConstructorBody::Allocating {
            self.store_parameter_properties(id, &parameters, &bound, this, &mut statements);
        }
        // A secondary constructor of a class with a primary one delegates to another (D6 of
        // `class-constructors-and-overloads`).
        let has_primary = self
            .classes
            .get(id)
            .is_some_and(|info| info.constructors.len() > class.secondary_constructors().count());
        if body == ConstructorBody::Initializer && has_primary {
            if let Some(secondary) = secondary.filter(|_| delegation.is_none()) {
                self.invalid_class(
                    format!(
                        "this constructor of '{}' must call its primary constructor",
                        class.name
                    ),
                    Some("delegate to it with ': this(...)'".to_string()),
                    secondary.span,
                );
            }
        }
        // `this(...)`: its arguments, with the parameters in scope and no `this`, then the
        // chosen constructor's initializer on the object.
        if body == ConstructorBody::Initializer {
            if let Some((arguments, delegation_span)) = delegation {
                if let Some(statement) =
                    self.delegate_construction(id, index, arguments, *delegation_span, this, &bound)
                {
                    statements.push(statement);
                }
            }
        }
        // The superclass's construction, with every parameter in scope and no `this` (D4
        // and D14 of `interfaces-and-inheritance`).
        if body != ConstructorBody::Allocating && delegation.is_none() {
            if let Some(statement) = self.super_construction(class, id, this, &bound) {
                statements.push(statement);
            }
        }
        if body == ConstructorBody::Allocating {
            self.builder.use_local(this, span);
            let object = self.add(ExpressionKind::Local(this), class_ty.clone(), span);
            let result = self.add(
                ExpressionKind::Move { place: object },
                class_ty.clone(),
                span,
            );
            let value = self.add(
                ExpressionKind::Block {
                    statements,
                    tail: Some(result),
                    close_brace: class.span,
                },
                class_ty.clone(),
                class.span,
            );
            self.builder.body_mut().value = Some(value);
            self.env.exit_scope();
            self.pop_compose_context();
            self.current_expected_return = previous_return;
            self.context_candidates = outer_candidates;
            self.in_function = previous_in_function;
            self.finish_constructor(class, &parameters, declared, path, previous, class_ty);
            return;
        }

        // In initializers and `init` blocks only the plain parameters are in scope: the name
        // of a `val` or `var` parameter is its property there. A secondary constructor's
        // parameters are in scope in its own body only, as in Kotlin: the initializers it runs
        // belong to the class, and see no constructor's parameters.
        self.env.exit_scope();
        self.env.enter_scope();
        if secondary.is_none() {
            for (symbol, _, is_property) in &bound {
                if !is_property {
                    self.define_local(symbol.clone());
                }
            }
        }
        // A `return` belongs to no function here.
        self.in_function = false;
        self.define_local(this_symbol);
        let saved_constructing = self
            .constructing
            .replace((id.clone(), self.builder.closure_depth()));

        // Each `val` or `var` parameter is stored in its property, in parameter order.
        if !captures_first && delegation.is_none() {
            self.store_parameter_properties(id, &parameters, &bound, this, &mut statements);
        }

        // The property initializers and the `init` blocks, in the order they are written; a
        // constructor that delegates has them run by the one it calls.
        let members: &[ClassMember] = if delegation.is_some() {
            &[]
        } else {
            &class.members
        };
        for member in members {
            match member {
                ClassMember::Property(property) => {
                    if let Some(delegate) = &property.delegate {
                        let registered = match self
                            .classes
                            .get(id)
                            .and_then(|info| info.members.get(&property.name))
                        {
                            Some(Member::Property(registered))
                                if registered.span == property.span =>
                            {
                                Some((registered.ty.clone(), registered.field))
                            }
                            _ => None,
                        };
                        let value = self.with_origin(Origin::Value, |c| {
                            c.with_consuming(true, |c| c.infer_expr(&delegate.expr))
                        });
                        let Some((declared_ty, field)) = registered else {
                            statements.push(self.builder.add_statement(
                                TreeStatementKind::Expression { value },
                                property.span,
                            ));
                            continue;
                        };
                        let delegate_ty = self.ty(value);
                        let _ = self.resolve_delegated_property(
                            id,
                            &property.name,
                            property.is_var,
                            declared_ty.as_ref(),
                            &delegate_ty,
                            delegate.by_span,
                        );
                        statements.push(match field {
                            Some(index) if delegate_ty != Type::Error => self.store_property(
                                this,
                                id,
                                index,
                                &super::delegation::delegate_field_name(&property.name),
                                value,
                                property.span,
                            ),
                            _ => self.builder.add_statement(
                                TreeStatementKind::Expression { value },
                                property.span,
                            ),
                        });
                        continue;
                    }
                    let Some(initializer) = &property.initializer else {
                        continue;
                    };
                    let registered = match self
                        .classes
                        .get(id)
                        .and_then(|info| info.members.get(&property.name))
                    {
                        Some(Member::Property(registered)) if registered.span == property.span => {
                            Some((registered.ty.clone(), registered.field))
                        }
                        _ => None,
                    };
                    let Some((declared_ty, field)) = registered else {
                        // A duplicate: its initializer is still checked.
                        let value = self.with_origin(Origin::Value, |c| c.infer_expr(initializer));
                        statements.push(
                            self.builder.add_statement(
                                TreeStatementKind::Expression { value },
                                property.span,
                            ),
                        );
                        continue;
                    };
                    let value = match declared_ty {
                        Some(ty) => self.with_origin(Origin::Value, |c| {
                            c.with_consuming(true, |c| c.check_expr(initializer, &ty))
                        }),
                        None => {
                            // Its type is its initializer's (D14).
                            let key = InferenceKey::Property(id.clone(), property.name.clone());
                            self.inference.insert(key.clone(), Inference::InProgress);
                            let value = self.with_origin(Origin::Value, |c| {
                                c.with_consuming(true, |c| c.infer_expr(initializer))
                            });
                            let ty = self.property_type_of(
                                value,
                                &property.name,
                                initializer.span,
                                true,
                            );
                            let ty = if property.is_weak() {
                                self.infer_weak_type(ty, initializer.span, true)
                            } else {
                                ty
                            };
                            self.set_property_type(id, &property.name, ty);
                            self.inference.insert(key, Inference::Done);
                            value
                        }
                    };
                    statements.push(match field {
                        Some(index) if self.ty(value) != Type::Error => self.store_property(
                            this,
                            id,
                            index,
                            &property.name,
                            value,
                            property.span,
                        ),
                        _ => self
                            .builder
                            .add_statement(TreeStatementKind::Expression { value }, property.span),
                    });
                }
                ClassMember::Init(init) => {
                    let block = self.with_origin(Origin::Value, |c| {
                        c.check_block(&init.block, Some(&Type::Unit))
                    });
                    statements.push(
                        self.builder.add_statement(
                            TreeStatementKind::Expression { value: block },
                            init.span,
                        ),
                    );
                }
                ClassMember::Function(_) | ClassMember::Constructor(_) | ClassMember::Class(_) => {}
            }
        }
        // A secondary constructor's body, last (D6 of `class-constructors-and-overloads`).
        if body == ConstructorBody::Initializer {
            if let Some(written) = secondary.and_then(|secondary| secondary.body.as_ref()) {
                for (symbol, _, _) in &bound {
                    self.define_local(symbol.clone());
                }
                let value =
                    self.with_origin(Origin::Value, |c| c.check_block(written, Some(&Type::Unit)));
                statements.push(
                    self.builder
                        .add_statement(TreeStatementKind::Expression { value }, written.span),
                );
            }
        }
        self.constructing = saved_constructing;

        // The object is given to the caller: the one move of a class value out of a place. An
        // initializer gives nothing: its caller holds the object.
        let tail = if body == ConstructorBody::Initializer {
            None
        } else {
            self.builder.use_local(this, span);
            let object = self.add(ExpressionKind::Local(this), class_ty.clone(), span);
            Some(self.add(
                ExpressionKind::Move { place: object },
                class_ty.clone(),
                span,
            ))
        };
        let block_ty = if tail.is_some() {
            class_ty.clone()
        } else {
            Type::Unit
        };
        let value = self.add(
            ExpressionKind::Block {
                statements,
                tail,
                close_brace: class.span,
            },
            block_ty,
            class.span,
        );
        self.builder.body_mut().value = Some(value);

        // The initialization pass (D13): what construction leaves uninitialized, the reads
        // that need no check, the first writes and whether the object is zeroed. A body with
        // errors is not judged: an initializer that did not check initializes nothing.
        if self.errors.len() == errors_before {
            let mut properties: Vec<Option<crate::class_initialization::StoredProperty>> =
                Vec::new();
            properties.resize_with(
                self.struct_fields(id).map_or(0, |fields| fields.len()),
                || None,
            );
            if let Some(info) = self.classes.get(id) {
                for (name, member) in &info.members {
                    let Member::Property(property) = member else {
                        continue;
                    };
                    let Some(index) = property.field else {
                        continue;
                    };
                    if name.contains('#') || index >= properties.len() {
                        continue;
                    }
                    properties[index] = Some(crate::class_initialization::StoredProperty {
                        name: name.clone(),
                        is_var: property.is_var && !property.is_delegated,
                        is_delegated: property.is_delegated,
                        span: property.span,
                    });
                }
            }
            if let Some(properties) = properties.into_iter().collect::<Option<Vec<_>>>() {
                let mut found = crate::class_initialization::check_from(
                    self.builder.body(),
                    this,
                    id,
                    &class.name,
                    &properties,
                    delegation.is_some(),
                );
                // The superclass's construction runs code that may call an override before
                // this class's properties are written: what it reads is zero (D13 of
                // `interfaces-and-inheritance`).
                if self
                    .classes
                    .get(id)
                    .is_some_and(|info| info.superclass.is_some())
                {
                    found.zeroed = true;
                }
                found.apply(self.builder.body_mut(), this);
                self.errors.extend(found.errors);
            }
        }

        self.env.exit_scope();
        self.pop_compose_context();
        self.current_expected_return = previous_return;
        self.context_candidates = outer_candidates;
        self.in_function = previous_in_function;
        if body == ConstructorBody::Initializer {
            declared.push((THIS.to_string(), class_ty));
            self.finish_constructor(class, &parameters, declared, path, previous, Type::Unit);
        } else {
            self.finish_constructor(class, &parameters, declared, path, previous, class_ty);
        }
    }

    /// Appends to `statements` the stores of each `val` or `var` parameter of `parameters`,
    /// bound as `bound`, in its property of `this`, in parameter order.
    fn store_parameter_properties(
        &mut self,
        id: &NominalId,
        parameters: &[&prism_ast::ConstructorParam],
        bound: &[(Symbol, prism_typed_tree::LocalId, bool)],
        this: prism_typed_tree::LocalId,
        statements: &mut Vec<StatementId>,
    ) {
        for (parameter, (_, local, is_property)) in parameters.iter().zip(bound) {
            if !is_property {
                continue;
            }
            let name = &parameter.param.name;
            let Some(index) = self.backing_field(id, name, parameter.span) else {
                continue;
            };
            let ty = self.builder.body().locals[*local].ty.clone();
            self.builder.use_local(*local, parameter.span);
            let read = self.add(ExpressionKind::Local(*local), ty, parameter.span);
            let value = self.consume(read);
            statements.push(self.store_property(this, id, index, name, value, parameter.span));
        }
    }

    /// Finishes a body of the constructor of `class`, the function `path` of the parameters
    /// `declared` and the result `return_type`. An initializer is kept under the class's span,
    /// the function named like the class under its name's.
    #[allow(clippy::too_many_arguments)]
    fn finish_constructor(
        &mut self,
        class: &ClassDecl,
        parameters: &[&prism_ast::ConstructorParam],
        declared: Vec<(String, Type)>,
        path: DeclarationPath,
        previous: crate::builder::BodyBuilder,
        return_type: Type,
    ) {
        let names: Vec<String> = parameters.iter().map(|p| p.param.name.clone()).collect();
        let mut default_inputs: Vec<prism_ast::DefaultInputs> = parameters
            .iter()
            .enumerate()
            .map(|(index, parameter)| {
                parameter
                    .param
                    .default_value
                    .as_ref()
                    .map_or(prism_ast::DefaultInputs::ALL, |default| {
                        prism_ast::default_inputs(default, None, false, &names[..index])
                    })
            })
            .collect();
        if declared.len() > parameters.len() {
            default_inputs.push(prism_ast::DefaultInputs::ALL);
        }
        let visibility = class
            .constructor
            .as_ref()
            .and_then(|constructor| constructor.visibility)
            .unwrap_or(Visibility::Public);
        let key = if return_type == Type::Unit {
            class.span
        } else {
            class.name_span
        };
        self.finish_body(previous, false, key, |body| {
            Item::Function(FunctionItem {
                path,
                visibility,
                is_compose: false,
                explicit_groups: false,
                type_parameters: Vec::new(),
                receiver: None,
                context: None,
                parameters: declared,
                default_inputs,
                return_type,
                body,
                span: class.span,
            })
        });
    }

    /// The call of the initializer of the open class `id` on `this` with `arguments`, the
    /// parameters `declared` of its constructor, in the class's allocating constructor.
    fn initializer_call(
        &mut self,
        id: &NominalId,
        declared: &[(String, Type)],
        arguments: Vec<ExpressionId>,
        this: prism_typed_tree::LocalId,
        span: Span,
        signature: Option<prism_typed_tree::Signature>,
    ) -> StatementId {
        let class_ty = Type::plain_class(id.clone());
        self.builder.use_local(this, span);
        let object = self.add(ExpressionKind::Local(this), class_ty.clone(), span);
        let object = self.consume(object);
        let mut all: Vec<prism_typed_tree::Argument> = arguments
            .into_iter()
            .map(prism_typed_tree::Argument::Written)
            .collect();
        all.push(prism_typed_tree::Argument::Written(object));
        let mut parameters: Vec<(Option<String>, Type)> = declared
            .iter()
            .map(|(name, ty)| (Some(name.clone()), ty.clone()))
            .collect();
        parameters.push((Some(THIS.to_string()), class_ty));
        let count = parameters.len();
        let call = Call {
            callee: Callee::Function(
                DeclarationPath::new(id.module.clone(), initializer_name(&id.name))
                    .with_signature(signature),
            ),
            arguments: all,
            parameters,
            inline_parameters: prism_typed_tree::InlineParameters::NONE,
            type_arguments: Vec::new(),
            evaluation_order: (0..count).collect(),
            has_receiver: false,
            has_context: false,
            is_compose: false,
            operator: None,
            keeps: Vec::new(),
        };
        let call = self.add(ExpressionKind::Call(call), Type::Unit, span);
        self.builder
            .add_statement(TreeStatementKind::Expression { value: call }, span)
    }

    /// The construction of the superclass of the class `id` on `this` (D14 of
    /// `interfaces-and-inheritance`): its constructor's arguments, as `class` writes them in its
    /// supertype list, checked with the constructor's parameters `bound` in scope and without
    /// `this`, then a call of the superclass's initializer. `None` for a class without a
    /// superclass.
    fn super_construction(
        &mut self,
        class: &ClassDecl,
        id: &NominalId,
        this: prism_typed_tree::LocalId,
        bound: &[(Symbol, prism_typed_tree::LocalId, bool)],
    ) -> Option<StatementId> {
        let superclass = self.classes.get(id)?.superclass.clone()?;
        let supertype = class
            .supertypes
            .iter()
            .find(|supertype| supertype.arguments.is_some())?;
        let args = supertype.arguments.clone().unwrap_or_default();
        let span = supertype.span;
        // The object is not initialized yet: no argument reads it (D4).
        let parameters: Vec<&str> = bound
            .iter()
            .map(|(symbol, _, _)| symbol.name.as_str())
            .collect();
        let errors_before = self.errors.len();
        for arg in &args {
            self.reject_object_reads(&arg.value, id, &parameters);
        }
        // An argument that reads the object is not checked further: its names would only be
        // unresolved.
        if self.errors.len() > errors_before {
            return None;
        }
        // The superclass's constructor with the arguments the class gives it (D6 of
        // `generic-classes`), chosen among its constructors (D5 of
        // `class-constructors-and-overloads`).
        let superclass_arguments = self
            .classes
            .get(id)
            .map(|info| info.superclass_arguments.clone())
            .unwrap_or_default();
        self.construct_on(id, &superclass, superclass_arguments, &args, span, this)
            .map(|(statement, _)| statement)
    }

    /// The constructor `index` of the class `id` calling another of its constructors on
    /// `this` with `arguments`, written `this(...)`, checked with the constructor's parameters
    /// `bound` in scope and without `this` (D6 of `class-constructors-and-overloads`). The
    /// constructor chosen is recorded for the check of delegation cycles.
    fn delegate_construction(
        &mut self,
        id: &NominalId,
        index: usize,
        arguments: &[CallArg],
        span: Span,
        this: prism_typed_tree::LocalId,
        bound: &[(Symbol, prism_typed_tree::LocalId, bool)],
    ) -> Option<StatementId> {
        let parameters: Vec<&str> = bound
            .iter()
            .map(|(symbol, _, _)| symbol.name.as_str())
            .collect();
        let errors_before = self.errors.len();
        for arg in arguments {
            self.reject_object_reads(&arg.value, id, &parameters);
        }
        if self.errors.len() > errors_before {
            return None;
        }
        let own_arguments: Vec<Type> = self
            .types
            .nominal_parameters(id)
            .iter()
            .map(TypeParameter::as_type)
            .collect();
        let (statement, chosen) =
            self.construct_on(id, id, own_arguments, arguments, span, this)?;
        if chosen == index {
            self.invalid_class(
                "a constructor cannot delegate to itself".to_string(),
                Some("call another constructor of the class with ': this(...)'".to_string()),
                span,
            );
        } else {
            self.delegation_targets.insert((id.clone(), index), chosen);
        }
        Some(statement)
    }

    /// The call, on `this` of the class `id`, of the initializer of the constructor of the
    /// class `target` (`id` itself or its superclass, given `target_arguments`) that
    /// `args` choose among its constructors visible here, with the index of the one chosen.
    fn construct_on(
        &mut self,
        id: &NominalId,
        target: &NominalId,
        target_arguments: Vec<Type>,
        args: &[CallArg],
        span: Span,
        this: prism_typed_tree::LocalId,
    ) -> Option<(StatementId, usize)> {
        let all: Vec<Constructor> = self.classes.get(target)?.constructors.clone();
        let visible: Vec<usize> = (0..all.len())
            .filter(|index| self.class_member_visible(target, all[*index].visibility))
            .collect();
        let mut overloaded = None;
        let chosen = match visible.as_slice() {
            [] => {
                let constructor = all.first()?;
                self.errors.push(TypeError::HiddenMember {
                    member: None,
                    class: target.name.clone(),
                    visibility: constructor.visibility,
                    span,
                });
                0
            }
            [only] => *only,
            _ => {
                let substituted = if target == id {
                    Vec::new()
                } else {
                    target_arguments.clone()
                };
                let source = super::overloads::Source::Constructors {
                    class: target,
                    name: &target.name,
                    arguments: &substituted,
                };
                match self.resolve_overload(&source, &[], args, false, span) {
                    super::overloads::Resolution::Chosen(call) => {
                        let chosen = visible[call.index];
                        overloaded = Some(call);
                        chosen
                    }
                    super::overloads::Resolution::Failed(children) => {
                        let error = self.error_node(children, span);
                        return Some((
                            self.builder.add_statement(
                                TreeStatementKind::Expression { value: error },
                                span,
                            ),
                            usize::MAX,
                        ));
                    }
                    super::overloads::Resolution::NotOverloaded => visible[0],
                }
            }
        };
        let constructor = all.get(chosen)?.clone();
        let statement = self.initializer_call_of(
            id,
            target,
            &target_arguments,
            &constructor,
            args,
            span,
            this,
        );
        if let Some(call) = overloaded {
            let substituted = if target == id {
                Vec::new()
            } else {
                target_arguments.clone()
            };
            let source = super::overloads::Source::Constructors {
                class: target,
                name: &target.name,
                arguments: &substituted,
            };
            self.finish_overloaded_call(&source, &call, &[], args, false, span);
        }
        Some((statement?, chosen))
    }

    /// The call of the initializer of `constructor`, a constructor of `target`, on `this` of
    /// the class `id`, with `args` checked against its parameters.
    #[allow(clippy::too_many_arguments)]
    fn initializer_call_of(
        &mut self,
        id: &NominalId,
        target: &NominalId,
        target_arguments: &[Type],
        constructor: &Constructor,
        args: &[CallArg],
        span: Span,
        this: prism_typed_tree::LocalId,
    ) -> Option<StatementId> {
        let SymbolKind::Function {
            fn_type: Type::Fn { params, .. },
            param_names,
            defaults,
            vararg,
            ..
        } = &constructor.symbol.kind
        else {
            return None;
        };
        let (declared_params, param_names, defaults, vararg) = (
            params.clone(),
            param_names.clone(),
            defaults.clone(),
            *vararg,
        );
        let substitute = target != id;
        let params: Vec<Type> = declared_params
            .iter()
            .map(|param| {
                if substitute {
                    param.substitute(target_arguments)
                } else {
                    param.clone()
                }
            })
            .collect();
        let erased_params: Option<Vec<Type>> = substitute.then(|| {
            declared_params
                .iter()
                .map(|declared| {
                    super::generic_members::erased_member_type(declared, target_arguments)
                })
                .collect()
        });
        let checked = self.check_call_arguments_in_form(
            &params,
            erased_params.as_deref(),
            &param_names,
            &defaults,
            vararg,
            args,
            span,
        );
        let NormalizedArguments {
            mut arguments,
            mut evaluation_order,
        } = match checked {
            Ok(normalized) => normalized,
            Err(CheckedArguments(children)) => {
                let error = self.error_node(children, span);
                return Some(
                    self.builder
                        .add_statement(TreeStatementKind::Expression { value: error }, span),
                );
            }
        };
        let base_ty = if substitute {
            Type::Class {
                id: target.clone(),
                arguments: target_arguments.to_vec(),
            }
        } else {
            self.own_object_type(id)
        };
        if substitute {
            for (argument, declared) in arguments.iter_mut().zip(&declared_params) {
                if let (prism_typed_tree::Argument::Written(node), true) = (
                    argument,
                    super::generic_members::has_erased_position(declared),
                ) {
                    let erased =
                        super::generic_members::erased_member_type(declared, target_arguments);
                    let node_span = self.builder.span_of(*node);
                    *node = self.convert_to_form(*node, &erased, node_span);
                }
            }
        }
        let params: Vec<Type> = if substitute {
            declared_params
                .iter()
                .map(|declared| super::generic_members::recorded_type(declared, target_arguments))
                .collect()
        } else {
            declared_params
        };
        self.builder.use_local(this, span);
        let object = self.add(ExpressionKind::Local(this), self.own_object_type(id), span);
        let object = self.consume(object);
        let object = if substitute {
            self.coerce_to(object, &base_ty)
        } else {
            object
        };
        evaluation_order.push(arguments.len());
        arguments.push(prism_typed_tree::Argument::Written(object));
        let mut parameters = parameter_list(&param_names, &params);
        parameters.push((Some(THIS.to_string()), base_ty));
        let call = Call {
            callee: Callee::Function(
                DeclarationPath::new(target.module.clone(), initializer_name(&target.name))
                    .with_signature(constructor.symbol.signature()),
            ),
            arguments,
            parameters,
            inline_parameters: prism_typed_tree::InlineParameters::NONE,
            type_arguments: Vec::new(),
            evaluation_order,
            has_receiver: false,
            has_context: false,
            is_compose: false,
            operator: None,
            keeps: Vec::new(),
        };
        let call = self.add(ExpressionKind::Call(call), Type::Unit, span);
        Some(
            self.builder
                .add_statement(TreeStatementKind::Expression { value: call }, span),
        )
    }

    /// Reports `E4045` for each read of `this` or of a member of the class `id` in `expr`, an
    /// argument of the superclass's constructor, where `parameters` are in scope (D4 of
    /// `interfaces-and-inheritance`).
    fn reject_object_reads(&mut self, expr: &Expr, id: &NominalId, parameters: &[&str]) {
        use prism_ast::ExprKind;
        let report = |checker: &mut Self, span: Span| {
            checker.errors.push(TypeError::InvalidSupertype {
                message: "the superclass's constructor is called before the object is initialized: its arguments cannot read 'this' or its members".to_string(),
                help: Some("pass a constructor parameter, or compute the value in a function outside the class".to_string()),
                span,
            });
        };
        match &expr.kind {
            ExprKind::This => report(self, expr.span),
            ExprKind::Ident(name) => {
                if !parameters.contains(&name.as_str()) && self.has_object_member(id, name) {
                    report(self, expr.span);
                }
            }
            ExprKind::Call { callee, args, .. } => {
                self.reject_object_reads(callee, id, parameters);
                for arg in args {
                    self.reject_object_reads(&arg.value, id, parameters);
                }
            }
            ExprKind::Binary { left, right, .. } => {
                self.reject_object_reads(left, id, parameters);
                self.reject_object_reads(right, id, parameters);
            }
            ExprKind::Unary { expr, .. }
            | ExprKind::TypeTest { expr, .. }
            | ExprKind::Cast { expr, .. }
            | ExprKind::Throw(expr) => self.reject_object_reads(expr, id, parameters),
            ExprKind::MemberAccess { target, .. } => {
                self.reject_object_reads(target, id, parameters)
            }
            ExprKind::Index { target, indices } => {
                self.reject_object_reads(target, id, parameters);
                for index in indices {
                    self.reject_object_reads(index, id, parameters);
                }
            }
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.reject_object_reads(cond, id, parameters);
                self.reject_object_reads(then_branch, id, parameters);
                if let Some(else_branch) = else_branch {
                    self.reject_object_reads(else_branch, id, parameters);
                }
            }
            ExprKind::Template(parts) => {
                for part in parts {
                    if let prism_ast::TemplatePart::Expression(part) = part {
                        self.reject_object_reads(part, id, parameters);
                    }
                }
            }
            ExprKind::Try {
                body,
                catches,
                finally,
            } => {
                let mut check_block = |block: &prism_ast::Block| {
                    for stmt in &block.statements {
                        if let prism_ast::StatementKind::Expression(e) = &stmt.kind {
                            self.reject_object_reads(e, id, parameters);
                        }
                    }
                    if let Some(tail) = &block.tail {
                        self.reject_object_reads(tail, id, parameters);
                    }
                };
                check_block(body);
                for clause in catches {
                    check_block(&clause.body);
                }
                if let Some(finally) = finally {
                    check_block(finally);
                }
            }
            _ => {}
        }
    }

    /// In an accessor of a property with a backing field, the member the bare name `field`
    /// stands for (D11 of `classes`).
    pub(super) fn backing_field_name(&self) -> Option<String> {
        let property = self.accessor.as_ref()?;
        let class = self.class_scope.last()?;
        let member = backing_field_member(property);
        self.classes
            .get(class)?
            .members
            .contains_key(&member)
            .then_some(member)
    }

    /// The index of the backing field of the property `name` of class `id` declared at
    /// `span`, when that declaration is the one the class's table keeps.
    fn backing_field(&self, id: &NominalId, name: &str, span: Span) -> Option<usize> {
        match self.classes.get(id)?.members.get(name)? {
            Member::Property(property) if property.span == span => property.field,
            _ => None,
        }
    }

    /// The items of the class `class` and of the classes nested in it, in the order of their
    /// declarations: the class, its constructor, then its member functions and accessors.
    pub(super) fn class_items(
        &mut self,
        class: &ClassDecl,
        checked: &mut HashMap<Span, Item>,
        items: &mut Vec<Item>,
    ) {
        let id = self.class_id(class);
        if !self.classes.get(&id).is_some_and(|info| info.own) {
            return;
        }
        let supertypes: Vec<NominalId> = self
            .classes
            .get(&id)
            .map(|info| {
                info.superclass
                    .iter()
                    .chain(info.interfaces.iter())
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        // An interface has no contents and no constructor: its item lists its members, and
        // its default bodies are items of their own.
        if class.kind.is_interface() {
            let mut members: Vec<String> = self
                .classes
                .get(&id)
                .map(|info| {
                    info.members
                        .iter()
                        .filter(|(name, _)| !name.contains('#'))
                        .map(|(name, member)| match member {
                            Member::Function(function) => match function.extension.symbol.ty() {
                                Type::Fn { params, ret, .. } => format!(
                                    "{}({}): {}",
                                    function.extension.symbol.name,
                                    params
                                        .iter()
                                        .map(ToString::to_string)
                                        .collect::<Vec<_>>()
                                        .join(", "),
                                    ret
                                ),
                                other => format!("{}: {}", name, other),
                            },
                            Member::Property(property) => format!(
                                "{} {}: {}",
                                if property.is_var { "var" } else { "val" },
                                name,
                                property
                                    .ty
                                    .as_ref()
                                    .map_or_else(|| "<inferred>".to_string(), ToString::to_string)
                            ),
                        })
                        .collect()
                })
                .unwrap_or_default();
            members.sort();
            items.push(Item::Class(ClassItem {
                id: id.clone(),
                visibility: class.visibility,
                type_parameters: self.types.nominal_parameters(&id).to_vec(),
                properties: Vec::new(),
                is_interface: true,
                supertypes: supertypes.clone(),
                members,
                span: class.span,
            }));
        }
        if !class.kind.is_interface() {
            let fields = self.struct_fields(&id).unwrap_or_default();
            let properties = fields
                .iter()
                .enumerate()
                .map(|(index, (name, is_var, _))| ClassProperty {
                    name: name.clone(),
                    is_var: *is_var,
                    ty: self
                        .types
                        .property_type(&id, &[], index)
                        .unwrap_or(Type::Error),
                    checked: self.types.is_checked_property(&id, index),
                    is_weak: self.types.is_weak_property(&id, index),
                    capture: self.capture_record(&id, name).map(|(index, record)| {
                        prism_typed_tree::PropertyCapture {
                            index,
                            source: record.source.clone(),
                            mode: record.mode,
                        }
                    }),
                })
                .collect();
            items.push(Item::Class(ClassItem {
                type_parameters: self.types.nominal_parameters(&id).to_vec(),
                id: id.clone(),
                visibility: class.visibility,
                properties,
                is_interface: false,
                supertypes,
                members: Vec::new(),
                span: class.span,
            }));
        }
        // The initializer of an open class, then the function named like the class.
        items.extend(checked.remove(&class.span));
        items.extend(checked.remove(&class.name_span));
        for member in &class.members {
            match member {
                ClassMember::Function(member) => {
                    items.extend(checked.remove(&member.function.span));
                }
                // A secondary constructor's initializer and allocating function, kept as
                // `secondary_view` places them (D6 of `class-constructors-and-overloads`).
                ClassMember::Constructor(constructor) => {
                    items.extend(checked.remove(&constructor.span));
                    let allocating = Span::new(
                        constructor.span.start + 1,
                        constructor.span.start + "constructor".len(),
                        constructor.span.line,
                        constructor.span.column + 1,
                    );
                    items.extend(checked.remove(&allocating));
                }
                ClassMember::Property(property) => {
                    if property.getter.is_some() || property.delegate.is_some() {
                        items.extend(checked.remove(&property.span));
                    }
                    if let Some(setter) = property.written_setter() {
                        items.extend(checked.remove(&setter.span));
                    } else if let Some(delegate) = &property.delegate {
                        if property.is_var {
                            items.extend(checked.remove(&delegate.by_span));
                        }
                    }
                }
                ClassMember::Class(nested) => self.class_items(nested, checked, items),
                ClassMember::Init(_) => {}
            }
        }
        if let Some(captured) = self.object_delegated_items.remove(&id) {
            items.extend(captured);
        }
    }
}

// Uses of class values and of their members.
impl TypeChecker {
    /// Whether the object at the place `id`, a place of class type, stays the one the place
    /// refers to for as long as a borrow into it lives: a local, a parameter, `this`, a
    /// temporary, the referent of a reference, or a `val` field or property of one of these.
    /// A `var` property or field, a list element and a top-level value are not: the path that
    /// continues after one reads a temporary share of it (D6 of `classes`).
    fn is_stable_place(&self, id: ExpressionId) -> bool {
        match self.builder.kind(id) {
            ExpressionKind::Local(_) | ExpressionKind::Temporary { .. } => true,
            // An object's instance is never written while `main` runs: its members are read in
            // place, without a share (D10 of `data-enum-sealed`).
            ExpressionKind::TopLevelValue(path) => prism_ast::object::is_instance_name(&path.name),

            ExpressionKind::Deref { pointer } => {
                matches!(self.builder.type_of(*pointer), Type::Reference { .. })
                    || self.is_stable_place(*pointer)
            }
            ExpressionKind::Field { base, index, .. } => {
                let unstable = match self.builder.type_of(*base) {
                    Type::Struct { id, .. } => {
                        self.types.is_weak_property(id, *index)
                            || self
                                .types
                                .struct_fields(id)
                                .and_then(|fields| fields.get(*index))
                                .is_none_or(|(_, is_var, _)| *is_var)
                    }
                    _ => true,
                };
                !unstable && self.is_stable_place(*base)
            }
            ExpressionKind::NonNullPayload { nullable: inner }
            | ExpressionKind::SmartCast { place: inner }
            | ExpressionKind::PropertyPayload { storage: inner, .. } => {
                self.is_stable_place(*inner)
            }
            _ => true,
        }
    }

    /// The place of the stored property `member` of the object `object`, a node of the class
    /// type `id`: the field of the object's contents, and, unless it is read `for_write`, the
    /// payload of a checked property's storage, tested where it is read (D13 of `classes`).
    /// An object read from a place that may be assigned while the path is used is first shared
    /// into a temporary (D6).
    pub(super) fn property_place(
        &mut self,
        object: ExpressionId,
        id: &NominalId,
        member: &str,
        span: Span,
        for_write: bool,
    ) -> ExpressionId {
        self.check_private_to_this(id, member, object, span);
        let Some(index) = self
            .class_property(id, member)
            .and_then(|property| property.field)
        else {
            return self.error_node(vec![object], span);
        };
        // The receiver's arguments, outside the class's own body (D3 of `generic-classes`).
        let object_ty = self.ty(object);
        let arguments = self.member_arguments(&object_ty, id);
        let is_weak_read = !for_write && self.types.is_weak_property(id, index);
        let weak_base_text = is_weak_read.then(|| self.place_text(object)).flatten();
        let object = if self.builder.kind(object).is_place() && !self.is_stable_place(object) {
            let (ty, at) = (self.ty(object), self.builder.span_of(object));
            let share = self.add(ExpressionKind::Share { place: object }, ty.clone(), at);
            self.add(ExpressionKind::Temporary { value: share }, ty, at)
        } else {
            self.as_place(object)
        };
        // The contents of the object as its reference reads them, with its arguments.
        let contents = match object_ty {
            Type::Class { arguments, .. } => Type::Struct {
                id: id.clone(),
                arguments,
            },
            _ => Type::Struct {
                id: id.clone(),
                arguments: Vec::new(),
            },
        };
        let contents = self.add(ExpressionKind::Deref { pointer: object }, contents, span);
        let storage = self
            .types
            .instantiated_field(id, &[], index)
            .unwrap_or(Type::Error);
        let declared = self
            .types
            .property_type(id, &[], index)
            .unwrap_or(Type::Error);
        // A property of a type parameter is the word in the object, and one of a generic
        // function type is its erased calling form (D3 of `generic-classes`, D13 of
        // `shared-function-values`).
        let storage = match &arguments {
            Some(arguments) if super::generic_members::has_erased_position(&declared) => {
                super::generic_members::erased_member_type(&storage, arguments)
            }
            Some(arguments) => storage.substitute(arguments),
            None => storage,
        };
        let field = self.add(
            ExpressionKind::Field {
                base: contents,
                index,
                name: member.to_string(),
            },
            storage.clone(),
            span,
        );
        if for_write {
            return field;
        }
        if is_weak_read {
            let shown = member
                .strip_suffix("#field")
                .unwrap_or(member)
                .strip_suffix("@capture")
                .unwrap_or(member);
            let display = match weak_base_text {
                Some(base) if base != THIS => format!("{}.{}", base, shown),
                _ => shown.to_string(),
            };
            self.builder.weak_read_spans.insert(span, display);
            return self.add(ExpressionKind::WeakRead { storage: field }, storage, span);
        }
        if !self.types.is_checked_property(id, index) {
            return field;
        }
        let payload_ty = match &arguments {
            Some(arguments) if super::generic_members::has_erased_position(&declared) => {
                super::generic_members::erased_member_type(&declared, arguments)
            }
            Some(arguments) => declared.substitute_projected(arguments, true),
            None => declared,
        };
        self.add(
            ExpressionKind::PropertyPayload {
                storage: field,
                checked: true,
            },
            payload_ty,
            span,
        )
    }

    /// The receiver argument of a call of the accessor `extension` on `object`: a class's
    /// accessor receives the object itself, another reference to it (D5 of `classes`); any
    /// other property's a shared borrow of its receiver.
    pub(super) fn accessor_receiver(
        &mut self,
        extension: &Extension,
        object: ExpressionId,
    ) -> ExpressionId {
        if extension.receiver.is_object_type() {
            self.consume(object)
        } else {
            self.borrow(false, BorrowOrigin::Receiver, object)
        }
    }

    /// Whether an assignment at `span` to the property `member` of a value of type `reached`
    /// may call its setter, reporting `E4003` when the setter is not visible here (D11 of
    /// `classes`).
    pub(super) fn check_setter_visibility(
        &mut self,
        reached: &Type,
        member: &str,
        span: Span,
    ) -> bool {
        let Type::Class { id, .. } = reached else {
            return true;
        };
        let Some(visibility) = self
            .class_property(id, member)
            .map(|property| property.setter_visibility)
        else {
            return true;
        };
        if self.class_member_visible(id, visibility) {
            return true;
        }
        self.report_hidden_setter(member, visibility, span);
        false
    }

    fn report_hidden_setter(&mut self, member: &str, visibility: Visibility, span: Span) {
        self.errors.push(TypeError::ImmutabilityViolation {
            message: format!(
                "cannot assign to '{}' here: its setter is {}",
                member, visibility
            ),
            span,
            help: Some(format!(
                "the setter of '{}' is {}: the property is read wherever it is visible, and assigned only {}",
                member,
                visibility,
                match visibility {
                    Visibility::Private => "in the body of its class",
                    Visibility::Protected => "in its class or a subclass",
                    Visibility::Package => "in its class's package",
                    _ => "in its class's own workspace or library",
                }
            )),
        });
    }

    /// Reports the use at `span` of the member `member` of the class `id` of another file
    /// whose declaration does not give its type (D14 of `classes`).
    pub(super) fn report_unwritten_member(&mut self, id: &NominalId, member: &str, span: Span) {
        self.errors.push(TypeError::TypeNotWritten {
            member: member.to_string(),
            class: id.clone(),
            declaration: None,
            span,
        });
    }

    /// The target of an assignment `base.member = value` (or `op=` when `compound`) when
    /// `base`, already inferred as `base_id`, is an object and `member` one of its stored
    /// properties: the property's storage for an assignment, its value for a compound one,
    /// with its declared type and whether it may be written here. A `val` property is written
    /// only by its class's construction, through `this` (D13 of `classes`).
    pub(super) fn class_assignment_target(
        &mut self,
        base: &Expr,
        base_id: ExpressionId,
        member: &str,
        compound: bool,
        span: Span,
        target_span: Span,
    ) -> Option<(ExpressionId, Type, bool)> {
        let base_ty = self.ty(base_id);
        let Type::Class { id, .. } = peel_indirection(&base_ty).clone() else {
            return None;
        };
        self.ensure_property_inferred(&id, member, target_span);
        let property = self.class_property(&id, member)?.clone();
        let ty = property.ty.clone()?;
        if property.is_delegated {
            if !property.is_var {
                self.errors.push(TypeError::ImmutabilityViolation {
                    message: format!(
                        "cannot assign to '{}': it is a delegated 'val' property of the class '{}'",
                        member, id.name
                    ),
                    span,
                    help: Some(
                        "declare it 'var' with a delegate that provides 'setValue'".to_string(),
                    ),
                });
            } else if self.errors.is_empty() {
                // Defensive: delegated `var` writes normally go through `check_property_write`;
                // never return an error node into an error-free typed tree.
                self.errors.push(TypeError::ImmutabilityViolation {
                    message: format!(
                        "cannot assign to the delegated property '{}': it has no setter",
                        member
                    ),
                    span,
                    help: None,
                });
            }
            return Some((self.error_node(vec![base_id], target_span), ty, false));
        }
        if property.field.is_none() || (property.is_var && !property.default_setter) {
            // A computed property is assigned through its setter, which the caller looked
            // for first; one without a setter is read-only.
            self.errors.push(TypeError::ImmutabilityViolation {
                message: format!(
                    "cannot assign to the property '{}': it has no setter",
                    member
                ),
                span,
                help: Some(
                    "its getter computes its value; to assign it, declare it 'var' with a setter, 'set(value) { ... }'"
                        .to_string(),
                ),
            });
            return Some((self.error_node(vec![base_id], target_span), ty, false));
        }
        let constructs = matches!(base.kind, prism_ast::ExprKind::This)
            && self.constructing.as_ref().is_some_and(|(class, depth)| {
                class == &id && *depth == self.builder.closure_depth()
            });
        let writable = if !property.is_var {
            if !constructs {
                self.errors.push(TypeError::ImmutabilityViolation {
                    message: format!(
                        "cannot assign to '{}': it is a 'val' property of the class '{}'",
                        member, id.name
                    ),
                    span,
                    help: Some(
                        "a 'val' property is assigned once, by its initializer or in an 'init' block of its class; declare it 'var' to assign it again"
                            .to_string(),
                    ),
                });
            }
            constructs
        } else if !self.class_member_visible(&id, property.setter_visibility) {
            self.report_hidden_setter(member, property.setter_visibility, span);
            false
        } else {
            true
        };
        let object = self.peel_indirection_nodes(base_id);
        // The value is checked against the property's type with the receiver's arguments,
        // and stored as the word at a word position (D3 of `generic-classes`).
        let ty = match self.member_arguments(&self.ty(object), &id) {
            Some(arguments) => {
                // A compound assignment to a word position is written out before
                // (`check_compound_word_property`), except `++` and `--` of a number that
                // has no literal of its own.
                if compound && super::generic_members::is_word_position(&ty) {
                    self.errors.push(TypeError::InvalidClassDeclaration {
                        message: format!(
                            "'++' and '--' of the property '{}' of a type parameter are not supported for this type yet",
                            member
                        ),
                        help: Some(format!(
                            "write the assignment out, as in 'x.{0} = (x.{0} + 1).toByte()'",
                            member
                        )),
                        span,
                    });
                }
                // Written through a star, a parameter's position takes `Nothing` (D8).
                ty.substitute_projected(&arguments, false)
            }
            None => ty,
        };
        let place = self.property_place(object, &id, member, target_span, !compound);
        Some((place, ty, writable))
    }

    /// Checks the construction `callee(args)` of an object of the class `id`: a call of the
    /// class's constructor, the function named like it (D12 of `classes`).
    pub(super) fn infer_construction(
        &mut self,
        id: &NominalId,
        callee: &Expr,
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
        expected: Option<&Type>,
        span: Span,
    ) -> ExpressionId {
        let generic = !self.types.nominal_parameters(id).is_empty();
        if !generic {
            self.reject_type_arguments(&format!("'{}'", callee), type_arguments);
        }
        // `Name { lambda }` and `Name(f)` of a `fun interface` (D18 of
        // `interfaces-and-inheritance`).
        if self.is_fun_interface(id) {
            if let [argument] = args {
                if argument.name.is_none() && !argument.is_spread {
                    let source = match &argument.value.kind {
                        prism_ast::ExprKind::Closure {
                            params,
                            arrow,
                            body,
                        } => super::object_expressions::SamSource::Lambda {
                            params,
                            has_header: arrow.is_some(),
                            body,
                        },
                        _ => super::object_expressions::SamSource::Function(&argument.value),
                    };
                    // Its arguments: written (`Comparator<Int> { ... }`), else the expected
                    // type's, else the lambda's parameter types (D7 of `generic-classes`).
                    let count = self.types.nominal_parameters(id).len();
                    let given: Vec<Type> = if !type_arguments.is_empty() {
                        if type_arguments.len() != count {
                            let first = &type_arguments[0];
                            let last = &type_arguments[type_arguments.len() - 1];
                            self.errors.push(TypeError::WrongTypeArgumentCount {
                                owner: format!("type '{}'", id.name),
                                expected: count,
                                found: type_arguments.len(),
                                span: first.span.merge(last.span),
                            });
                            return self.error_node(Vec::new(), span);
                        }
                        type_arguments
                            .iter()
                            .map(|ty| self.lower_type(ty))
                            .collect()
                    } else {
                        match expected.map(super::ownership::peel_indirection) {
                            Some(Type::Interface {
                                id: expected_id,
                                arguments,
                            }) if expected_id == id => arguments.clone(),
                            Some(Type::Nullable(inner)) => match inner.as_ref() {
                                Type::Interface {
                                    id: expected_id,
                                    arguments,
                                } if expected_id == id => arguments.clone(),
                                _ => Vec::new(),
                            },
                            _ => Vec::new(),
                        }
                    };
                    let interface = Type::Interface {
                        id: id.clone(),
                        arguments: given,
                    };
                    return self.infer_sam_conversion(&interface, source, span);
                }
            }
        }
        // An abstract class and an interface have no object of their own (D5 of
        // `interfaces-and-inheritance`).
        let abstract_kind = self.classes.get(id).and_then(|info| {
            if info.object.is_some() {
                Some("an object")
            } else if info.is_sealed && info.is_interface() {
                Some("a sealed interface")
            } else if info.is_interface() {
                Some("an interface")
            } else if info.is_sealed {
                Some("a sealed class")
            } else if info.is_abstract {
                Some("an abstract class")
            } else {
                None
            }
        });
        // The hidden instance of an object constructs it, once (D10 of `data-enum-sealed`).
        let abstract_kind = abstract_kind
            .filter(|kind| *kind != "an object" || !self.constructs_object_instance(id));
        if let Some(kind) = abstract_kind {
            let help = if kind == "an object" {
                format!(
                    "an object has one instance, made on its first use: write '{}' without parentheses",
                    id.name
                )
            } else {
                format!(
                    "construct a class that extends '{}' and implements its abstract members",
                    id.name
                )
            };
            self.errors.push(TypeError::AbstractMemberNotImplemented {
                message: format!("'{}' is {}, so it cannot be constructed", id.name, kind),
                help: Some(help),
                span: callee.span,
            });

            let children = args
                .iter()
                .map(|arg| self.with_origin(Origin::Value, |c| c.infer_expr(&arg.value)))
                .collect();
            return self.error_node(children, span);
        }
        // Several constructors: the arguments choose (D5 of
        // `class-constructors-and-overloads`).
        let visible: Vec<Constructor> =
            self.visible_constructors(id).into_iter().cloned().collect();
        // Several constructors of which one is visible here (a private primary constructor
        // beside a public secondary one) are chosen among too: the visible one, never the
        // first declared.
        let several = !visible.is_empty()
            && self
                .classes
                .get(id)
                .is_some_and(|info| info.constructors.len() > 1);
        let mut overloaded = None;
        let explicit: Vec<Type> = if several && generic && !type_arguments.is_empty() {
            type_arguments
                .iter()
                .map(|ty| self.lower_type(ty))
                .collect()
        } else {
            Vec::new()
        };
        let constructor = if several {
            let source = super::overloads::Source::Constructors {
                class: id,
                name: &id.name,
                arguments: &explicit,
            };
            match self.resolve_overload(&source, &[], args, false, span) {
                super::overloads::Resolution::Chosen(call) => {
                    let chosen = visible[call.index].clone();
                    overloaded = Some(call);
                    Some(chosen)
                }
                super::overloads::Resolution::Failed(children) => {
                    return self.error_node(children, span);
                }
                super::overloads::Resolution::NotOverloaded => visible.first().cloned(),
            }
        } else {
            self.classes
                .get(id)
                .and_then(|info| info.constructors.first())
                .cloned()
        };
        let finish = |checker: &mut Self, node: ExpressionId| {
            if let Some(call) = &overloaded {
                let source = super::overloads::Source::Constructors {
                    class: id,
                    name: &id.name,
                    arguments: &explicit,
                };
                checker.finish_overloaded_call(&source, call, &[], args, false, span);
            }
            node
        };
        let give_up = |checker: &mut Self| {
            let children = args
                .iter()
                .map(|arg| checker.with_origin(Origin::Value, |c| c.infer_expr(&arg.value)))
                .collect();
            checker.error_node(children, span)
        };
        let Some(constructor) = constructor else {
            // A class this file cannot see, or one whose constructors are all hidden from
            // other files.
            let visibility = self
                .classes
                .get(id)
                .map_or(Visibility::Private, |info| info.visibility);
            self.errors.push(TypeError::HiddenMember {
                member: None,
                class: id.name.clone(),
                visibility: if visibility == Visibility::Public {
                    Visibility::Private
                } else {
                    visibility
                },
                span: callee.span,
            });
            return give_up(self);
        };
        if !self.class_member_visible(id, constructor.visibility) {
            self.errors.push(TypeError::HiddenMember {
                member: None,
                class: id.name.clone(),
                visibility: constructor.visibility,
                span: callee.span,
            });
            return give_up(self);
        }
        let SymbolKind::Function {
            fn_type,
            param_names,
            defaults,
            vararg,
            ..
        } = &constructor.symbol.kind
        else {
            return give_up(self);
        };
        let Type::Fn { params, ret, .. } = fn_type else {
            return give_up(self);
        };
        let path = DeclarationPath::new(id.module.clone(), id.name.clone())
            .with_signature(constructor.symbol.signature());
        let callee_node = self.add(
            ExpressionKind::FunctionReference(path),
            fn_type.clone(),
            callee.span,
        );
        if generic {
            let (params, param_names, defaults, vararg) = (
                params.clone(),
                param_names.clone(),
                defaults.clone(),
                *vararg,
            );
            let node = self.infer_generic_construction(
                id,
                callee_node,
                (&params, &param_names, &defaults, vararg),
                type_arguments,
                args,
                expected,
                span,
            );
            return finish(self, node);
        }
        let node =
            match self.check_call_arguments(params, param_names, defaults, *vararg, args, span) {
                Err(CheckedArguments(children)) => {
                    let mut all = vec![callee_node];
                    all.extend(children);
                    self.error_node(all, span)
                }
                Ok(NormalizedArguments {
                    arguments,
                    evaluation_order,
                }) => {
                    let parameters = parameter_list(param_names, params);
                    self.build_call_with_context(
                        callee_node,
                        arguments,
                        parameters,
                        prism_typed_tree::InlineParameters::NONE,
                        Vec::new(),
                        evaluation_order,
                        false,
                        false,
                        (**ret).clone(),
                        span,
                    )
                }
            };
        finish(self, node)
    }
}

impl TypeChecker {
    /// Checks the construction of an object of the generic class `id` (D7 of
    /// `generic-classes`): its type arguments written, or inferred in one pass as a generic
    /// function's are (the expected type, through the supertype map when it names an
    /// ancestor, then the arguments left to right, lambdas last), each with a word form and
    /// within its bound. The call records no type argument for planning: the class has one
    /// constructor whatever its arguments (D3).
    #[allow(clippy::type_complexity, clippy::too_many_arguments)]
    fn infer_generic_construction(
        &mut self,
        id: &NominalId,
        callee_node: ExpressionId,
        constructor: (
            &[Type],
            &[String],
            &[Option<prism_ast::DefaultInputs>],
            Option<usize>,
        ),
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
        expected: Option<&Type>,
        span: Span,
    ) -> ExpressionId {
        let (params, param_names, defaults, vararg) = constructor;
        let parameters = self.types.nominal_parameters(id).to_vec();
        let own: Vec<Type> = parameters.iter().map(TypeParameter::as_type).collect();
        // The expected type, read as the class: through the supertype map when it names an
        // ancestor (`val s: Source<Int> = Cell(1)`).
        let expected_payload = expected.map(|expected| match expected {
            Type::Nullable(inner) => inner.as_ref(),
            other => other,
        });
        let ret = match expected_payload {
            Some(Type::Class { id: wanted, .. } | Type::Interface { id: wanted, .. })
                if wanted != id =>
            {
                match self.types.supertype_arguments(id, wanted) {
                    Some(map) => match self.object_type(wanted) {
                        Type::Interface { id, .. } => Type::Interface {
                            id,
                            arguments: map.as_ref().clone(),
                        },
                        Type::Class { id, .. } => Type::Class {
                            id,
                            arguments: map.as_ref().clone(),
                        },
                        other => other,
                    },
                    None => Type::Class {
                        id: id.clone(),
                        arguments: own.clone(),
                    },
                }
            }
            _ => Type::Class {
                id: id.clone(),
                arguments: own.clone(),
            },
        };
        let signature = super::arguments::GenericSignature {
            owner: format!("'{}'", id.name),
            type_parameters: parameters,
            params: params.to_vec(),
            ret,
            receiver: None,
        };
        let checked = self.check_generic_call_arguments(
            &signature,
            type_arguments,
            expected,
            param_names,
            defaults,
            vararg,
            args,
            span,
        );
        let (normalized, solution) = match checked {
            Err(CheckedArguments(children)) => {
                let mut all = vec![callee_node];
                all.extend(children);
                return self.error_node(all, span);
            }
            Ok(checked) => checked,
        };
        self.check_inferred_object_arguments(id, &solution, &[span]);
        let NormalizedArguments {
            mut arguments,
            evaluation_order,
        } = normalized;
        for (argument, declared) in arguments.iter_mut().zip(params) {
            if let (prism_typed_tree::Argument::Written(node), true) = (
                argument,
                super::generic_members::has_erased_position(declared),
            ) {
                let erased = super::generic_members::erased_member_type(declared, &solution);
                let node_span = self.builder.span_of(*node);
                *node = self.convert_to_form(*node, &erased, node_span);
            }
        }
        let recorded: Vec<Type> = params
            .iter()
            .map(|declared| super::generic_members::recorded_type(declared, &solution))
            .collect();
        let parameters = parameter_list(param_names, &recorded);
        let ty = Type::Class {
            id: id.clone(),
            arguments: solution,
        };
        self.build_call_with_context(
            callee_node,
            arguments,
            parameters,
            prism_typed_tree::InlineParameters::NONE,
            Vec::new(),
            evaluation_order,
            false,
            false,
            ty,
            span,
        )
    }
}

/// Which body of a constructor is checked (D14 of `interfaces-and-inheritance`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConstructorBody {
    /// The one function of a final class: it makes the object and runs every step.
    Whole,
    /// The initializer of an open or abstract class, `<class>#init`: the steps, on the object
    /// it is given last.
    Initializer,
    /// The function named like an open class: it makes the object and calls the initializer.
    Allocating,
}

/// The name of the initializer of the class named `name`.
pub(crate) fn initializer_name(name: &str) -> String {
    format!("{}#init", name)
}

/// The name of the member that stands for the backing field of the property `property` in its
/// accessors, where it is written `field` (D11 of `classes`).
/// Whether `name` is `componentN`, the convention of destructuring (D7 of `data-enum-sealed`).
pub(super) fn is_component_name(name: &str) -> bool {
    name.strip_prefix("component").is_some_and(|number| {
        !number.is_empty()
            && !number.starts_with('0')
            && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

fn backing_field_member(property: &str) -> String {
    format!("{}#field", property)
}

/// The key of the member function `name` in its class's table: a function and a property may
/// share a name, as in Kotlin, so they do not share a key.
pub(super) fn function_key(name: &str) -> String {
    format!("{}()", name)
}
