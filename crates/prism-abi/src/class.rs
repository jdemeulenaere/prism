//! The ABI entry of a class (D17 of `classes`): its constructors, its member functions and its
//! properties that are not private, read from syntax alone.
//!
//! The entry holds no private member, no initializer and no body, and its hash covers nothing
//! of the order or the storage of the class's properties: a property is found by name, and
//! where it lies in an object is known to the class's own unit only (D18). So adding a private
//! property, changing an initializer or reordering members changes no hash.
//!
//! A member whose declaration does not give its type (a property with an initializer that is
//! no literal, a function with an expression body and no return type) is listed by name,
//! without a type: it takes part in resolving names in other files, which may not use it (D14).
//!
//! An interface has the entry of a class (D19 of `interfaces-and-inheritance`), with its kind,
//! no constructor, and members that say whether they have a body. Every entry records its
//! supertypes as written and each member's inheritance modifiers, from which another file
//! builds the class's tables (D10): no position is in an entry, and none is resolved at link.

use crate::abi_type::{AbiType, NameBinder, NominalHeader, NominalKind, PrimKind};
use crate::hasher::DeterministicHasher;
use crate::signature::AbiParameter;
use prism_ast::{
    ClassDecl, ClassKind, ClassMember, Expr, ExprKind, FunctionBody, Literal, Modifiers, Param,
    PropertyDecl, Type, Visibility,
};

/// The inheritance modifiers of a member, and whether it has a body (D19 of
/// `interfaces-and-inheritance`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AbiModifiers {
    pub is_open: bool,
    pub is_abstract: bool,
    pub is_override: bool,
    pub is_final: bool,
    /// Whether the declaration gives a body: a function's, or a property's initializer or
    /// getter. A member without one is abstract.
    pub has_body: bool,
    /// Whether the declaration is annotated `@TrackCaller` (`state-objects` D10): a function
    /// or an accessor that it introduces, and every override of one, receives its call's
    /// location, which every call of it passes, through a class or an interface table too.
    pub tracks_caller: bool,
    /// Whether the member function is annotated `@IterationList` (`state-objects` D11): it
    /// gives the `ArrayList` a `for` loop over an object of its class walks.
    pub gives_iteration_list: bool,
}

impl AbiModifiers {
    fn of(modifiers: &Modifiers, has_body: bool, tracks_caller: bool) -> Self {
        AbiModifiers {
            is_open: modifiers.is_open,
            is_abstract: modifiers.is_abstract,
            is_override: modifiers.is_override,
            is_final: modifiers.is_final,
            has_body,
            tracks_caller,
            gives_iteration_list: false,
        }
    }

    fn bits(&self) -> u8 {
        u8::from(self.is_open)
            | u8::from(self.is_abstract) << 1
            | u8::from(self.is_override) << 2
            | u8::from(self.is_final) << 3
            | u8::from(self.has_body) << 4
            | u8::from(self.tracks_caller) << 6
            | u8::from(self.gives_iteration_list) << 7
    }

    /// The modifiers as written, each followed by a space, for `prism abi`.
    fn text(&self) -> String {
        let mut text = String::new();
        for (set, word) in [
            (self.tracks_caller, "@TrackCaller "),
            (self.gives_iteration_list, "@IterationList "),
            (self.is_open, "open "),
            (self.is_abstract, "abstract "),
            (self.is_final, "final "),
            (self.is_override, "override "),
        ] {
            if set {
                text.push_str(word);
            }
        }
        text
    }
}

/// A constructor or a member function of a class's entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbiMember {
    pub visibility: Visibility,
    /// Its inheritance modifiers, and whether it has a body.
    pub modifiers: AbiModifiers,
    /// The function's name; the class's own name for a constructor.
    pub name: String,
    pub is_compose: bool,
    pub is_inline: bool,
    pub is_operator: bool,
    /// The parameters. A default is recorded by its presence (an empty text) and by the
    /// inputs it reads, never by its syntax.
    pub params: Vec<AbiParameter>,
    /// The result type, when the declaration gives it: a written type, or `Unit` for a block
    /// body. `None` for an expression body without a return type, which is inferred in its
    /// file and usable there only. A constructor's is its class.
    pub return_type: Option<AbiType>,
    /// Whether a data class has the member without writing it (D6 of `data-enum-sealed`).
    pub generated: bool,
}

/// A property of a class's entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbiProperty {
    pub visibility: Visibility,
    /// Its inheritance modifiers, and whether it has a value or a getter.
    pub modifiers: AbiModifiers,
    pub name: String,
    pub is_var: bool,
    /// The type, when the declaration gives it: a written type, or the type of a literal
    /// initializer. `None` for a property whose type is inferred from any other initializer.
    pub ty: Option<AbiType>,
    /// The visibility of assignments: the setter's when it is narrower, else the property's.
    pub setter_visibility: Visibility,
    /// Whether the getter is the default one: a read is then a read of the backing field.
    pub default_getter: bool,
    /// Whether the property is a `var` whose setter is the default one: an assignment is then
    /// a write of the backing field.
    pub default_setter: bool,
    /// Whether the written getter is composable.
    pub compose_getter: bool,
    /// Whether the property is annotated `@Weak` (`weak-references` D2): its backing field holds
    /// a nullable weak cell rather than a direct strong reference.
    pub is_weak: bool,
}

impl AbiProperty {
    /// Whether neither accessor is written: the property is stored and final, which makes a
    /// `val` stable for smart casts (D11 of `classes`).
    pub fn has_default_accessors(&self) -> bool {
        self.default_getter && (!self.is_var || self.default_setter)
    }

    /// Whether another file reaches the property's backing field in place: it has a default
    /// accessor and a written type (D18 of `classes`), and no subclass can replace its
    /// accessors (D9 of `interfaces-and-inheritance`).
    pub fn is_stored_for_importers(&self) -> bool {
        self.ty.is_some() && (self.default_getter || self.default_setter) && !self.is_overridable()
    }

    /// Whether a subclass may replace the property's accessors: it is `open`, `abstract` or an
    /// `override`, or has no value or getter. Its file gives such a property accessors that a
    /// table holds (D9 of `interfaces-and-inheritance`), and another file reads and writes it
    /// through them. An interface's properties are all such; [`AbiClass::properties`] of an
    /// interface are marked by the class's kind.
    pub fn is_overridable(&self) -> bool {
        self.modifiers.is_open
            || self.modifiers.is_abstract
            || self.modifiers.is_override
            || !self.modifiers.has_body
    }
}

/// The entry of a class: what other files may know of it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AbiClass {
    /// A class, or an interface.
    pub kind: ClassKind,
    /// `open` or `abstract` before `class`.
    pub is_open: bool,
    pub is_abstract: bool,
    /// The superclass: the supertype written with constructor arguments.
    pub superclass: Option<AbiType>,
    /// The other supertypes, in written order: the interfaces.
    pub interfaces: Vec<AbiType>,
    /// The constructors that are not private, in declaration order.
    pub constructors: Vec<AbiMember>,
    /// The member functions that are not private, sorted by name.
    pub functions: Vec<AbiMember>,
    /// The properties that are not private, sorted by name.
    pub properties: Vec<AbiProperty>,
    /// The qualified names of the nested classes that are not private, sorted.
    pub nested: Vec<String>,
    /// The type parameters, with their variance and bounds (D17 of `generic-classes`).
    pub type_parameters: Vec<crate::abi_type::AbiTypeParameter>,
    /// Whether the class is a data class, and whether all its primary constructor's
    /// properties, private ones included, are `val`s (D5 and D6 of `data-enum-sealed`).
    pub is_data: bool,
    pub only_val_properties: bool,
    /// Whether the class is an object, or a companion object, with one instance and no
    /// constructor another file may call (D10 of `data-enum-sealed`).
    pub is_object: bool,
    pub is_companion: bool,
    /// Whether the class or interface is sealed (D11 of `data-enum-sealed`), with the
    /// qualified names of its direct subtypes that other files may name, sorted, and how many
    /// others it has: exhaustiveness over it in another file reads this entry alone.
    pub is_sealed: bool,
    pub sealed_subtypes: Vec<String>,
    pub hidden_sealed_subtypes: u32,
}

/// The header every reference to the class or interface `class` carries.
pub fn header_of(class: &ClassDecl) -> NominalHeader {
    NominalHeader {
        kind: if class.kind.is_interface() {
            NominalKind::Interface
        } else {
            NominalKind::Class
        },
        marker: None,
        marker_parameters: Vec::new(),
    }
}

/// The header every reference to a class carries: a class has no marker.
pub fn class_header() -> NominalHeader {
    NominalHeader {
        kind: NominalKind::Class,
        marker: None,
        marker_parameters: Vec::new(),
    }
}

/// The type a literal initializer gives a property without a written type (D14 of `classes`).
fn literal_type(initializer: &Expr) -> Option<AbiType> {
    match &initializer.kind {
        ExprKind::Literal(Literal::Int(value)) if prism_ast::fits_int(*value) => {
            Some(AbiType::Prim(PrimKind::Int))
        }
        ExprKind::Literal(Literal::Int(_) | Literal::Long(_)) => {
            Some(AbiType::Prim(PrimKind::Long))
        }
        ExprKind::Literal(Literal::Double(_)) => Some(AbiType::Prim(PrimKind::Double)),
        ExprKind::Literal(Literal::Float(_)) => Some(AbiType::Prim(PrimKind::Float)),
        ExprKind::Literal(Literal::Bool(_)) => Some(AbiType::Prim(PrimKind::Bool)),
        ExprKind::Literal(Literal::Char(_)) => Some(AbiType::Prim(PrimKind::Char)),
        ExprKind::Literal(Literal::String(_)) => Some(AbiType::Prim(PrimKind::String)),
        _ => None,
    }
}

/// The written type of the literal initializer `initializer`, as source spells it, when a
/// property without a written type has one (D14 of `classes`).
pub fn literal_type_name(initializer: &Expr) -> Option<&'static str> {
    match &initializer.kind {
        ExprKind::Literal(Literal::Int(value)) if prism_ast::fits_int(*value) => Some("Int"),
        ExprKind::Literal(Literal::Int(_) | Literal::Long(_)) => Some("Long"),
        ExprKind::Literal(Literal::Double(_)) => Some("Double"),
        ExprKind::Literal(Literal::Float(_)) => Some("Float"),
        ExprKind::Literal(Literal::Bool(_)) => Some("Boolean"),
        ExprKind::Literal(Literal::Char(_)) => Some("Char"),
        ExprKind::Literal(Literal::String(_)) => Some("String"),
        _ => None,
    }
}

/// The names under which the classes of `file` are declared, with nested ones qualified
/// (`Outer.Inner`), private ones left out when `exported_only`. A nested class is exported
/// when it and every class around it are.
pub fn declared_classes(file: &prism_ast::SourceFile, exported_only: bool) -> Vec<&ClassDecl> {
    fn collect<'f>(class: &'f ClassDecl, exported_only: bool, out: &mut Vec<&'f ClassDecl>) {
        if exported_only && class.visibility == Visibility::Private {
            return;
        }
        out.push(class);
        for member in &class.members {
            if let ClassMember::Class(nested) = member {
                collect(nested, exported_only, out);
            }
        }
    }
    let mut classes = Vec::new();
    for declaration in &file.declarations {
        if let prism_ast::Declaration::Class(class) = declaration {
            collect(class, exported_only, &mut classes);
        }
    }
    classes
}

/// A binder for the signatures of the class `qualified`: a bare name is first a class nested
/// in it or in one of the classes around it (`Inner` in `Outer` is `Outer.Inner`), then
/// whatever `bind` binds it to.
pub(crate) fn class_scope_binder<'a>(
    qualified: &'a str,
    bind: &'a NameBinder<'a>,
) -> impl Fn(&str) -> Option<(NominalHeader, String)> + 'a {
    move |name: &str| {
        let mut scope = Some(qualified);
        while let Some(outer) = scope {
            if let Some(found) = bind(&format!("{}.{}", outer, name)) {
                return Some(found);
            }
            scope = outer.rsplit_once('.').map(|(rest, _)| rest);
        }
        bind(name)
    }
}

/// Writes each name of `ty` that `class_scope_binder` bound in a scope around the class
/// `qualified` as the qualified name it bound to, in the class's module: the scopes are tried
/// innermost first, as the binder tries them.
fn qualify_nested_names(ty: &mut AbiType, qualified: &str, bind: &NameBinder) {
    match ty {
        AbiType::Nominal {
            name, module, args, ..
        } => {
            if !name.contains('.') {
                let mut scope = Some(qualified);
                while let Some(outer) = scope {
                    let candidate = format!("{}.{}", outer, name);
                    if bind(&candidate).is_some_and(|(_, found)| found == *module) {
                        *name = candidate;
                        break;
                    }
                    scope = outer.rsplit_once('.').map(|(rest, _)| rest);
                }
            }
            args.iter_mut()
                .for_each(|arg| qualify_nested_names(arg, qualified, bind));
        }
        AbiType::Unbound { args, .. } => args
            .iter_mut()
            .for_each(|arg| qualify_nested_names(arg, qualified, bind)),
        AbiType::Nullable(inner)
        | AbiType::Ref { inner, .. }
        | AbiType::Heap(inner)
        | AbiType::Rc(inner) => qualify_nested_names(inner, qualified, bind),
        AbiType::Fn { params, ret, .. } => {
            params
                .iter_mut()
                .for_each(|param| qualify_nested_names(param, qualified, bind));
            qualify_nested_names(ret, qualified, bind);
        }
        AbiType::Prim(_)
        | AbiType::Unit
        | AbiType::Range
        | AbiType::Parameter { .. }
        | AbiType::Star => {}
    }
}

fn parameters(
    params: &[&Param],
    type_parameters: &[&str],
    bind: &NameBinder,
    receiver: bool,
) -> Vec<AbiParameter> {
    let names: Vec<String> = params.iter().map(|p| p.name.clone()).collect();
    params
        .iter()
        .enumerate()
        .map(|(index, p)| {
            let lowered = AbiType::from_ast(&p.ty, type_parameters, bind);
            AbiParameter {
                name: p.name.clone(),
                ty: if p.is_vararg {
                    AbiType::list_of(lowered)
                } else {
                    lowered
                },
                inline_modifier: p.inline_modifier,
                // The presence of a default, not its text.
                default: p.default_value.as_ref().map(|_| String::new()),
                default_inputs: p
                    .default_value
                    .as_ref()
                    .map_or(prism_ast::DefaultInputs::ALL, |default| {
                        prism_ast::default_inputs(default, None, receiver, &names[..index])
                    }),
                is_vararg: p.is_vararg,
            }
        })
        .collect()
}

fn property(
    property: &PropertyDecl,
    interface: bool,
    type_parameters: &[&str],
    bind: &NameBinder,
) -> AbiProperty {
    let visibility = property.visibility.unwrap_or(Visibility::Public);
    let ty = match (&property.ty, &property.initializer) {
        (Some(ty), _) => Some(AbiType::from_ast(ty, type_parameters, bind)),
        (None, Some(initializer)) => literal_type(initializer),
        (None, None) => None,
    };
    AbiProperty {
        visibility,
        name: property.name.clone(),
        is_var: property.is_var,
        ty,
        setter_visibility: property.setter_visibility().unwrap_or(visibility),
        default_getter: property.getter.is_none() && property.delegate.is_none(),
        default_setter: property.is_var
            && property.written_setter().is_none()
            && property.delegate.is_none(),
        compose_getter: property
            .getter
            .as_ref()
            .is_some_and(|getter| getter.is_compose),
        is_weak: property.is_weak(),
        // An interface's property without a getter, and an abstract one, has no body.
        modifiers: AbiModifiers::of(
            &property.modifiers,
            if interface {
                property.getter.is_some()
            } else {
                !property.modifiers.is_abstract
            },
            property.tracks_caller(),
        ),
    }
}

/// Splits `class`'s supertypes into its superclass (the first supertype written with constructor
/// arguments, or naming a class when `class` has secondary constructors and no primary
/// constructor) and its interfaces.
fn supertypes_of(
    class: &ClassDecl,
    names: &[&str],
    scoped: &NameBinder,
) -> (Option<AbiType>, Vec<AbiType>) {
    let mut superclass = None;
    let mut interfaces = Vec::new();
    // A class without a primary constructor writes its superclass without arguments, and
    // calls its constructor with `super(...)` (D6 of `class-constructors-and-overloads`):
    // its superclass is the supertype that binds to a class, as the type checker resolves
    // it. Its importers would otherwise take the class for an interface.
    let without_primary =
        class.constructor.is_none() && class.secondary_constructors().next().is_some();
    for supertype in &class.supertypes {
        let ty = AbiType::from_ast(&supertype.ty, names, scoped);
        let names_class = without_primary
            && matches!(
                ty,
                AbiType::Nominal {
                    kind: NominalKind::Class,
                    ..
                }
            );
        if (supertype.arguments.is_some() || names_class) && superclass.is_none() {
            superclass = Some(ty);
        } else {
            interfaces.push(ty);
        }
    }
    (superclass, interfaces)
}

/// The superclass of a private class, which generic instances over the class need to compute its
/// display depth without exposing any private member or interface. `None` for interfaces and for
/// classes without a superclass.
pub(crate) fn private_superclass(class: &ClassDecl, bind: &NameBinder) -> Option<AbiType> {
    if class.supertypes.is_empty() || class.kind.is_interface() {
        return None;
    }
    let scoped = class_scope_binder(&class.qualified_name, bind);
    let names: Vec<&str> = class
        .type_parameters
        .iter()
        .map(|parameter| parameter.name.as_str())
        .collect();
    supertypes_of(class, &names, &scoped).0
}

impl AbiClass {
    /// The entry of `class`, a class of the file whose types `bind` binds, read from its
    /// syntax alone.
    pub fn of(class: &ClassDecl, bind: &NameBinder) -> Self {
        let scoped = class_scope_binder(&class.qualified_name, bind);
        // The class's type parameters, by position (D17 of `generic-classes`).
        let names: Vec<&str> = class
            .type_parameters
            .iter()
            .map(|parameter| parameter.name.as_str())
            .collect();
        let lower = |ty: &Type| AbiType::from_ast(ty, &names, &scoped);
        let own_type = || {
            scoped(&class.qualified_name).map_or_else(
                || AbiType::Unbound {
                    name: class.qualified_name.clone(),
                    args: Vec::new(),
                },
                |(header, module)| AbiType::Nominal {
                    kind: header.kind,
                    marker: header.marker,
                    marker_parameters: header.marker_parameters,
                    module,
                    name: class.qualified_name.clone(),
                    args: names
                        .iter()
                        .enumerate()
                        .map(|(index, name)| AbiType::Parameter {
                            index: index as u32,
                            name: name.to_string(),
                        })
                        .collect(),
                },
            )
        };
        let public = |visibility: Option<Visibility>| visibility.unwrap_or(Visibility::Public);

        let mut constructors = Vec::new();
        let mut properties = Vec::new();
        let (superclass, interfaces) = supertypes_of(class, &names, &scoped);
        match &class.constructor {
            // An interface has no constructor.
            _ if class.kind.is_interface() => {}
            Some(constructor) => {
                let visibility = public(constructor.visibility);
                if visibility != Visibility::Private {
                    let params: Vec<&Param> = constructor.params.iter().map(|p| &p.param).collect();
                    constructors.push(AbiMember {
                        visibility,
                        modifiers: AbiModifiers::default(),
                        name: class.name.clone(),
                        is_compose: false,
                        is_inline: false,
                        is_operator: false,
                        params: parameters(&params, &names, &scoped, false),
                        return_type: Some(own_type()),
                        generated: false,
                    });
                }
                for parameter in &constructor.params {
                    let Some(modifier) = parameter.property else {
                        continue;
                    };
                    let visibility = public(modifier.visibility);
                    if visibility == Visibility::Private {
                        continue;
                    }
                    properties.push(AbiProperty {
                        visibility,
                        modifiers: AbiModifiers::of(&parameter.modifiers, true, false),
                        name: parameter.param.name.clone(),
                        is_var: modifier.is_var,
                        ty: Some(lower(&parameter.param.ty)),
                        setter_visibility: visibility,
                        default_getter: true,
                        default_setter: modifier.is_var,
                        compose_getter: false,
                        is_weak: parameter.is_weak(),
                    });
                }
            }
            // An object has no constructor another file may call (D10 of `data-enum-sealed`).
            None if class.is_object() => {}
            // A class without a parameter list and without a secondary constructor has a
            // constructor without parameters.
            None if class.secondary_constructors().next().is_none() => {
                constructors.push(AbiMember {
                    visibility: Visibility::Public,
                    modifiers: AbiModifiers::default(),
                    name: class.name.clone(),
                    is_compose: false,
                    is_inline: false,
                    is_operator: false,
                    params: Vec::new(),
                    return_type: Some(own_type()),
                    generated: false,
                });
            }
            None => {}
        }
        for constructor in class.secondary_constructors() {
            let visibility = public(constructor.visibility);
            if visibility == Visibility::Private {
                continue;
            }
            let params: Vec<&Param> = constructor.params.iter().collect();
            constructors.push(AbiMember {
                visibility,
                modifiers: AbiModifiers::default(),
                name: class.name.clone(),
                is_compose: false,
                is_inline: false,
                is_operator: false,
                params: parameters(&params, &names, &scoped, false),
                return_type: Some(own_type()),
                generated: false,
            });
        }

        let mut functions = Vec::new();
        let mut nested = Vec::new();
        for member in &class.members {
            match member {
                ClassMember::Property(declared) => {
                    if public(declared.visibility) != Visibility::Private {
                        properties.push(property(
                            declared,
                            class.kind.is_interface(),
                            &names,
                            &scoped,
                        ));
                    }
                }
                ClassMember::Function(member) => {
                    let function = &member.function;
                    if function.visibility == Visibility::Private {
                        continue;
                    }
                    let params: Vec<&Param> = function.params.iter().collect();
                    let return_type = match (&function.return_type, &function.body) {
                        (Some(ty), _) => Some(lower(ty)),
                        (None, Some(FunctionBody::Expr(_))) => None,
                        (None, _) => Some(AbiType::Unit),
                    };
                    // A generated `equals`, `hashCode` or `toString` has glue for its body.
                    functions.push(AbiMember {
                        visibility: function.visibility,
                        modifiers: AbiModifiers {
                            gives_iteration_list: function.gives_iteration_list(),
                            ..AbiModifiers::of(
                                &member.modifiers,
                                function.body.is_some() || member.generated.is_some(),
                                function.tracks_caller(),
                            )
                        },
                        name: function.name.clone(),
                        is_compose: function.is_compose,
                        is_inline: function.is_inline,
                        is_operator: function.is_operator,
                        params: parameters(&params, &names, &scoped, true),
                        return_type,
                        generated: member.generated.is_some(),
                    });
                }
                ClassMember::Class(inner) => {
                    if inner.visibility != Visibility::Private {
                        nested.push(inner.qualified_name.clone());
                    }
                }
                ClassMember::Init(_) | ClassMember::Constructor(_) => {}
            }
        }
        functions.sort_by(|a, b| a.name.cmp(&b.name));
        properties.sort_by(|a, b| a.name.cmp(&b.name));
        nested.sort();
        let mut entry = AbiClass {
            kind: class.kind,
            is_open: class.modifiers.is_open,
            is_abstract: class.modifiers.is_abstract,
            superclass,
            interfaces,
            constructors,
            functions,
            properties,
            nested,
            type_parameters: crate::signature::abi_type_parameters(&class.type_parameters, &scoped),
            is_data: class.is_data(),
            only_val_properties: class.is_data() && class.has_only_val_properties(),
            is_object: class.object == Some(prism_ast::ObjectKind::Object),
            is_companion: class.is_companion(),
            is_sealed: class.modifiers.is_sealed,
            // Filled from the whole file ([`sealed_subtypes`]).
            sealed_subtypes: Vec::new(),
            hidden_sealed_subtypes: 0,
        };
        // A name the class wrote for a class nested around it (`Mid` in `object M1 : Mid()`
        // inside `sealed interface S`) bound through the class's scopes; an importer binds
        // names from the top of the file, so the entry writes the name it bound to (`S.Mid`).
        let mut qualify = |ty: &mut AbiType| qualify_nested_names(ty, &class.qualified_name, bind);
        if let Some(superclass) = &mut entry.superclass {
            qualify(superclass);
        }
        entry.interfaces.iter_mut().for_each(&mut qualify);
        for member in entry.constructors.iter_mut().chain(&mut entry.functions) {
            member.params.iter_mut().for_each(|p| qualify(&mut p.ty));
            member.return_type.iter_mut().for_each(&mut qualify);
        }
        for property in &mut entry.properties {
            property.ty.iter_mut().for_each(&mut qualify);
        }
        for parameter in &mut entry.type_parameters {
            parameter.upper_bound.iter_mut().for_each(&mut qualify);
        }
        entry
    }

    /// Every type the entry shows: parameter, result and property types.
    pub fn types(&self) -> Vec<&AbiType> {
        self.constructors
            .iter()
            .chain(&self.functions)
            .flat_map(|member| {
                member
                    .params
                    .iter()
                    .map(|parameter| &parameter.ty)
                    .chain(member.return_type.iter())
            })
            .chain(self.properties.iter().filter_map(|p| p.ty.as_ref()))
            .chain(
                self.type_parameters
                    .iter()
                    .filter_map(|parameter| parameter.upper_bound.as_ref()),
            )
            // The supertypes, whose entries another file needs for the class's tables (D19
            // of `interfaces-and-inheritance`).
            .chain(self.superclass.iter())
            .chain(self.interfaces.iter())
            .collect()
    }

    /// The supertypes, the superclass first.
    pub fn supertypes(&self) -> impl Iterator<Item = &AbiType> {
        self.superclass.iter().chain(self.interfaces.iter())
    }

    /// Feeds the entry into `hasher`: exactly what an importer may depend on.
    pub fn hash_into(&self, hasher: &mut DeterministicHasher) {
        let member = |member: &AbiMember, hasher: &mut DeterministicHasher| {
            hasher.write_str(member.visibility.as_str());
            hasher.write_str(&member.name);
            hasher.write_u8(
                u8::from(member.is_compose)
                    | u8::from(member.is_operator) << 1
                    | u8::from(member.is_inline) << 2,
            );
            hasher.write_u8(member.modifiers.bits() | u8::from(member.generated) << 5);
            hasher.write_u64(member.params.len() as u64);
            for parameter in &member.params {
                hasher.write_str(&parameter.name);
                parameter.ty.hash_into(hasher);
                hasher.write_u8(if parameter.is_vararg { 3 } else { 0 });
                if let Some(word) = parameter.inline_modifier.as_str() {
                    hasher.write_str(word);
                }
                // Whether it has a default, and what its generator takes: a caller passes
                // exactly those inputs. The default's text is no part of the entry.
                match &parameter.default {
                    Some(_) => {
                        hasher.write_u8(1);
                        hasher.write_u64(parameter.default_inputs.0);
                    }
                    None => hasher.write_u8(0),
                }
            }
            match &member.return_type {
                Some(ty) => {
                    hasher.write_u8(1);
                    ty.hash_into(hasher);
                }
                None => hasher.write_u8(0),
            }
        };
        hasher.write_str("class entry");
        // What a class without a supertype, a modifier or an interface wrote keeps the bytes
        // it always had: an entry's hierarchy adds them.
        if self.kind != ClassKind::Class
            || self.is_open
            || self.is_abstract
            || self.superclass.is_some()
            || !self.interfaces.is_empty()
        {
            hasher.write_str("hierarchy");
            hasher.write_u8(match self.kind {
                ClassKind::Class => 0,
                ClassKind::Interface => 1,
                ClassKind::FunInterface => 2,
            });
            hasher.write_u8(u8::from(self.is_open) | u8::from(self.is_abstract) << 1);
            match &self.superclass {
                Some(superclass) => {
                    hasher.write_u8(1);
                    superclass.hash_into(hasher);
                }
                None => hasher.write_u8(0),
            }
            hasher.write_u64(self.interfaces.len() as u64);
            for interface in &self.interfaces {
                interface.hash_into(hasher);
            }
        }
        hasher.write_u64(self.constructors.len() as u64);
        for constructor in &self.constructors {
            member(constructor, hasher);
        }
        hasher.write_u64(self.functions.len() as u64);
        for function in &self.functions {
            member(function, hasher);
        }
        hasher.write_u64(self.properties.len() as u64);
        for property in &self.properties {
            hasher.write_str(property.visibility.as_str());
            hasher.write_str(&property.name);
            hasher.write_u8(
                u8::from(property.is_var)
                    | u8::from(property.default_getter) << 1
                    | u8::from(property.default_setter) << 2
                    | u8::from(property.compose_getter) << 3
                    | u8::from(property.is_weak) << 4,
            );
            hasher.write_u8(property.modifiers.bits());
            hasher.write_str(property.setter_visibility.as_str());
            match &property.ty {
                Some(ty) => {
                    hasher.write_u8(1);
                    ty.hash_into(hasher);
                }
                None => hasher.write_u8(0),
            }
        }
        hasher.write_u64(self.nested.len() as u64);
        for name in &self.nested {
            hasher.write_str(name);
        }
        // A class without type parameters keeps the bytes it always had.
        if !self.type_parameters.is_empty() {
            hasher.write_str("type parameters");
            crate::abi_type::hash_type_parameters(&self.type_parameters, hasher);
        }
        // So does a class that is not a data class.
        if self.is_data {
            hasher.write_str("data");
            hasher.write_u8(u8::from(self.only_val_properties));
        }
        // And one that is neither an object nor sealed.
        if self.is_object || self.is_companion {
            hasher.write_str("object");
            hasher.write_u8(u8::from(self.is_companion));
        }
        if self.is_sealed {
            hasher.write_str("sealed");
            hasher.write_u64(self.sealed_subtypes.len() as u64);
            for name in &self.sealed_subtypes {
                hasher.write_str(name);
            }
            hasher.write_u64(u64::from(self.hidden_sealed_subtypes));
        }
    }

    /// The entry as `prism abi` prints it: the class header, then one line per constructor,
    /// property and function, indented, and the nested classes' names. No body, initializer
    /// or private member is shown; a member without a written type shows `<inferred>`.
    pub fn render(&self, visibility: Visibility, name: &str) -> Vec<String> {
        let inferred = |ty: &Option<AbiType>| {
            ty.as_ref()
                .map_or_else(|| "<inferred>".to_string(), ToString::to_string)
        };
        let signature = |member: &AbiMember| {
            let params: Vec<String> = member
                .params
                .iter()
                .map(|p| match &p.default {
                    Some(_) => format!("{} = ...", p.signature_text()),
                    None => p.signature_text(),
                })
                .collect();
            format!("({})", params.join(", "))
        };
        let shown = |visibility: Visibility| match visibility {
            Visibility::Public => String::new(),
            other => format!("{} ", other),
        };
        let word = match self.kind {
            _ if self.is_companion => "companion object",
            _ if self.is_object => "object",
            ClassKind::Class => "class",
            ClassKind::Interface => "interface",
            ClassKind::FunInterface => "fun interface",
        };
        let modifiers = match (self.is_open, self.is_abstract, self.is_data) {
            _ if self.is_sealed => "sealed ",
            (true, _, _) => "open ",
            (_, true, _) => "abstract ",
            (_, _, true) => "data ",
            _ => "",
        };

        let supertypes: Vec<String> = self
            .superclass
            .iter()
            .map(|superclass| format!("{}()", superclass))
            .chain(self.interfaces.iter().map(ToString::to_string))
            .collect();
        let supertypes = if supertypes.is_empty() {
            String::new()
        } else {
            format!(" : {}", supertypes.join(", "))
        };
        let type_parameters = if self.type_parameters.is_empty() {
            String::new()
        } else {
            let rendered: Vec<String> = self
                .type_parameters
                .iter()
                .map(ToString::to_string)
                .collect();
            format!("<{}>", rendered.join(", "))
        };
        let mut lines = vec![format!(
            "{} {}{} {}{}{}",
            visibility, modifiers, word, name, type_parameters, supertypes
        )];
        for constructor in &self.constructors {
            lines.push(format!(
                "  {}constructor{}",
                shown(constructor.visibility),
                signature(constructor)
            ));
        }
        for property in &self.properties {
            let mut accessors = Vec::new();
            if !property.default_getter {
                accessors.push(if property.compose_getter {
                    "@Composable get()".to_string()
                } else {
                    "get()".to_string()
                });
            }
            if property.is_var {
                let setter = if property.default_setter {
                    "set"
                } else {
                    "set(value)"
                };
                if property.setter_visibility != property.visibility {
                    accessors.push(format!("{} {}", property.setter_visibility, setter));
                } else if !property.default_setter {
                    accessors.push(setter.to_string());
                }
            }
            lines.push(format!(
                "  {}{}{}{} {}: {}{}",
                if property.is_weak { "@Weak " } else { "" },
                shown(property.visibility),
                property.modifiers.text(),
                if property.is_var { "var" } else { "val" },
                property.name,
                inferred(&property.ty),
                if accessors.is_empty() {
                    String::new()
                } else {
                    format!(" {}", accessors.join(" "))
                }
            ));
        }
        for function in &self.functions {
            lines.push(format!(
                "  {}{}{}{}{}fun {}{}: {}{}",
                shown(function.visibility),
                function.modifiers.text(),
                if function.is_compose {
                    "@Composable "
                } else {
                    ""
                },
                if function.is_inline { "inline " } else { "" },
                if function.is_operator {
                    "operator "
                } else {
                    ""
                },
                function.name,
                signature(function),
                inferred(&function.return_type),
                // An interface's member without a body, and an abstract one, is abstract.
                if !function.modifiers.has_body && !function.modifiers.is_abstract {
                    " (abstract)"
                } else if function.generated {
                    " (generated)"
                } else {
                    ""
                }
            ));
        }
        for nested in &self.nested {
            lines.push(format!("  class {}", nested));
        }
        if self.is_sealed {
            for subtype in &self.sealed_subtypes {
                lines.push(format!("  subtype {}", subtype));
            }
            if self.hidden_sealed_subtypes > 0 {
                lines.push(format!(
                    "  {} subtypes other files cannot name",
                    self.hidden_sealed_subtypes
                ));
            }
        }
        lines
    }
}

/// The direct subtypes of each sealed class or interface of `file` (D11 of
/// `data-enum-sealed`), by the sealed type's qualified name: those other files may name, by
/// qualified name and sorted, and how many others there are. A subtype is a class, interface
/// or object of the file that lists the sealed type among its supertypes, as `bind` binds the
/// supertype's name in its scope; `module` is the file's module.
pub fn sealed_subtypes(
    file: &prism_ast::SourceFile,
    module: &str,
    bind: &NameBinder,
) -> std::collections::HashMap<String, (Vec<String>, u32)> {
    let mut subtypes: std::collections::HashMap<String, (Vec<String>, u32)> =
        std::collections::HashMap::new();
    let sealed: std::collections::HashSet<&str> = declared_classes(file, false)
        .into_iter()
        .filter(|class| class.modifiers.is_sealed)
        .map(|class| class.qualified_name.as_str())
        .collect();
    if sealed.is_empty() {
        return subtypes;
    }
    let exported: std::collections::HashSet<&str> = declared_classes(file, true)
        .into_iter()
        .map(|class| class.qualified_name.as_str())
        .collect();
    for class in declared_classes(file, false) {
        let scoped = class_scope_binder(&class.qualified_name, bind);
        for supertype in &class.supertypes {
            let prism_ast::types::TypeKind::Named { name, .. } = &supertype.ty.kind else {
                continue;
            };
            let Some((_, found_module)) = scoped(name) else {
                continue;
            };
            if found_module != module {
                continue;
            }
            // The qualified name the binder found: the written name in one of the scopes
            // around the class, innermost first.
            let mut scope = Some(class.qualified_name.as_str());
            let mut qualified = None;
            while let Some(outer) = scope {
                let candidate = format!("{}.{}", outer, name);
                if sealed.contains(candidate.as_str()) {
                    qualified = Some(candidate);
                    break;
                }
                scope = outer.rsplit_once('.').map(|(rest, _)| rest);
            }
            let qualified = match qualified {
                Some(qualified) => qualified,
                None if sealed.contains(name.as_str()) => name.clone(),
                None => continue,
            };
            let entry = subtypes.entry(qualified).or_default();
            if exported.contains(class.qualified_name.as_str()) {
                entry.0.push(class.qualified_name.clone());
            } else {
                entry.1 += 1;
            }
        }
    }
    for (names, _) in subtypes.values_mut() {
        names.sort();
    }
    subtypes
}
