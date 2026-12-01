//! Inheritance (`interfaces-and-inheritance`): supertype lists, the records the tables are
//! built from, overriding, abstract members, member lookup through a hierarchy, `protected`
//! and `super`.
//!
//! A class's or an interface's record is its [`ClassInfo`] (members, constructors, kind) and,
//! in the type table, its [`ClassHierarchy`] or [`InterfaceDef`]: the supertypes and the
//! members a table may hold. Both are built here from the declaration, or from the ABI entry
//! of a type another file declares, so that every unit computes the same tables (D10).
//!
//! A member is looked for on the receiver's type, then on its superclasses, nearest first,
//! then on its interfaces (D6). The answer for a type and a name is memoized: a chain of depth
//! `d` costs `d` probes once, then one.

use super::classes::{function_key, rank, ClassInfo, Member};
use super::TypeChecker;
use crate::error::TypeError;
use crate::types::{NominalId, Type, TypeRelations};
use prism_ast::{ClassDecl, ClassMember, Declaration, SourceFile, Span, Visibility};
use prism_typed_tree::hierarchy::{Hierarchy, Implementation, ANY_MEMBERS};
use prism_typed_tree::{ClassHierarchy, InterfaceDef, TableMember};

/// The members of `Any` every class has (D15): its name, its key, and its parameter count.
const ANY_MEMBER_NAMES: [(&str, usize); 3] = [("equals", 1), ("hashCode", 0), ("toString", 0)];

/// The classes and interfaces of `file`, each before the classes nested in it.
fn declared_types(file: &SourceFile) -> Vec<&ClassDecl> {
    file.declarations
        .iter()
        .filter_map(|declaration| match declaration {
            Declaration::Class(class) => Some(class),
            _ => None,
        })
        .flat_map(|class| class.with_nested())
        .collect()
}

/// The keys of the member `name` of `info`'s table, as a table holds it (D10): a function's,
/// or a property's getter and, for a `var`, its setter.
fn table_keys(name: &str, member: &Member) -> Vec<String> {
    match member {
        Member::Function(_) => vec![name.to_string()],
        Member::Property(property) => {
            let mut keys = vec![name.to_string()];
            if property.is_var {
                keys.push(format!("{}{}", name, prism_ast::decl::SETTER_SUFFIX));
            }
            keys
        }
    }
}

/// The member of `info` that has the key `key`, with its name in the record, when it is not
/// private: one probe, by the function's key or the property's name (`name#set` is the setter
/// of the property `name`).
pub(super) fn member_with_key<'a>(info: &'a ClassInfo, key: &str) -> Option<&'a Member> {
    let name = key
        .strip_suffix(prism_ast::decl::SETTER_SUFFIX)
        .unwrap_or(key);
    let member = info.members.get(name)?;
    (member.visibility() != Visibility::Private
        && table_keys(name, member).iter().any(|known| known == key))
    .then_some(member)
}

/// What a member is called in a diagnostic: `f` for `f()`, `name` for a property.
fn member_name(key: &str) -> &str {
    prism_typed_tree::hierarchy::member_symbol(key)
}

impl TypeChecker {
    fn class_id_of(&self, class: &ClassDecl) -> NominalId {
        NominalId::new(self.module_path.clone(), class.qualified_name.clone())
    }

    fn supertype_error(&mut self, message: String, help: Option<String>, span: Span) {
        self.errors.push(TypeError::InvalidSupertype {
            message,
            help,
            span,
        });
    }

    fn override_error(&mut self, message: String, help: Option<String>, span: Span) {
        self.errors.push(TypeError::InvalidOverride {
            message,
            help,
            span,
        });
    }

    // --- Supertype lists (D4).

    /// Resolves the supertype lists of the file's classes and interfaces, reporting `E4045`,
    /// and records them in the type table. A cycle is reported at each supertype on it and
    /// cut, so that nothing after loops.
    pub(super) fn register_supertypes(&mut self, file: &SourceFile) {
        let mut written: Vec<(NominalId, Vec<(NominalId, Span)>)> = Vec::new();
        for class in declared_types(file) {
            let id = self.class_id_of(class);
            if !self.classes.get(&id).is_some_and(|info| info.own) {
                continue;
            }
            let chain = self.class_chain(&id);
            let saved = std::mem::replace(&mut self.class_scope, chain);
            let resolved = self.resolve_supertypes(class, &id);
            self.class_scope = saved;
            written.push((id, resolved));
        }
        // Cycles: a declaration reached again from its own supertypes.
        let mut cut: Vec<(NominalId, NominalId)> = Vec::new();
        for (id, supertypes) in &written {
            for (supertype, span) in supertypes {
                if self.reaches(supertype, id) {
                    self.supertype_error(
                        format!(
                            "'{}' is its own supertype: its supertypes lead back to it",
                            id.name
                        ),
                        Some("remove one supertype of the cycle".to_string()),
                        *span,
                    );
                    cut.push((id.clone(), supertype.clone()));
                }
            }
        }
        for (id, supertype) in cut {
            if let Some(info) = self.classes.get_mut(&id) {
                if info.superclass.as_ref() == Some(&supertype) {
                    info.superclass = None;
                    info.superclass_arguments.clear();
                }
                let mut arguments = std::mem::take(&mut info.interface_arguments).into_iter();
                let interfaces = std::mem::take(&mut info.interfaces);
                for interface in interfaces {
                    let given = arguments.next().unwrap_or_default();
                    if interface != supertype {
                        info.interfaces.push(interface);
                        info.interface_arguments.push(given);
                    }
                }
            }
            self.store_supertypes(&id);
        }
        // One argument list per interface (D6 of `generic-classes`): a class has one table
        // per interface id.
        for (id, supertypes) in &written {
            self.check_one_argument_list(id, supertypes);
        }
    }

    /// Reports `E4045` at the supertype of `id` that brings an interface `id` already reaches
    /// with another list of type arguments, naming both. Each direct supertype's ancestors are
    /// read through the memoized supertype map, so the check costs one lookup per pair of a
    /// supertype and an interface it reaches.
    fn check_one_argument_list(&mut self, id: &NominalId, written: &[(NominalId, Span)]) {
        // One supertype brings lists that were checked where it is declared: a conflict needs
        // two, so a chain of classes costs nothing here.
        if written.len() < 2 {
            return;
        }
        let mut reached: std::collections::HashMap<NominalId, Vec<Type>> =
            std::collections::HashMap::new();
        for (supertype, arguments) in self.types.direct_supertypes(id) {
            let span = written
                .iter()
                .find(|(written, _)| written == &supertype)
                .map(|(_, span)| *span);
            let mut ancestors: Vec<NominalId> = self
                .types
                .implemented_interfaces(&supertype)
                .into_iter()
                .collect();
            if self.types.is_interface(&supertype) {
                ancestors.push(supertype.clone());
            }
            for ancestor in ancestors {
                let Some(map) = self.types.supertype_arguments(&supertype, &ancestor) else {
                    continue;
                };
                if map.is_empty() {
                    continue;
                }
                let given: Vec<Type> = map
                    .iter()
                    .map(|argument| argument.substitute(&arguments))
                    .collect();
                match reached.get(&ancestor) {
                    None => {
                        reached.insert(ancestor, given);
                    }
                    Some(earlier) if *earlier == given || given.contains(&Type::Error) => {}
                    Some(earlier) => {
                        let render = |types: &[Type]| {
                            types
                                .iter()
                                .map(ToString::to_string)
                                .collect::<Vec<_>>()
                                .join(", ")
                        };
                        let message = format!(
                            "'{}' is given {} and {}: a class implements an interface with one list of type arguments",
                            ancestor.name,
                            render(earlier),
                            render(&given)
                        );
                        if let Some(span) = span {
                            self.supertype_error(
                                message,
                                Some(format!(
                                    "give '{}' the same type arguments on every path",
                                    ancestor.name
                                )),
                                span,
                            );
                        }
                        break;
                    }
                }
            }
        }
    }

    /// Whether `target` is reached from `start` through recorded supertypes, `start` included.
    fn reaches(&self, start: &NominalId, target: &NominalId) -> bool {
        let mut pending = vec![start.clone()];
        let mut seen = std::collections::HashSet::new();
        while let Some(id) = pending.pop() {
            if &id == target {
                return true;
            }
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(info) = self.classes.get(&id) {
                pending.extend(info.superclass.iter().cloned());
                pending.extend(info.interfaces.iter().cloned());
            }
        }
        false
    }

    /// The supertypes of `class`, `id`, checked and recorded, with where each is written.
    fn resolve_supertypes(&mut self, class: &ClassDecl, id: &NominalId) -> Vec<(NominalId, Span)> {
        let is_interface = class.kind.is_interface();
        let mut superclass: Option<NominalId> = None;
        let mut superclass_arguments: Vec<Type> = Vec::new();
        let mut interfaces: Vec<NominalId> = Vec::new();
        let mut interface_arguments: Vec<Vec<Type>> = Vec::new();
        let mut resolved = Vec::new();
        for supertype in &class.supertypes {
            self.check_annotation_names(&supertype.ty);
            let ty = self.lower_type(&supertype.ty);
            let span = supertype.span;
            let (found, found_interface, arguments) = match &ty {
                Type::Error => continue,
                Type::Class {
                    id: found,
                    arguments,
                } => (found.clone(), false, arguments.clone()),
                Type::Interface {
                    id: found,
                    arguments,
                } => (found.clone(), true, arguments.clone()),
                other => {
                    self.supertype_error(
                        format!(
                            "'{}' cannot be a supertype: only classes and interfaces are",
                            other
                        ),
                        None,
                        span,
                    );
                    continue;
                }
            };
            if &found == id || superclass.as_ref() == Some(&found) || interfaces.contains(&found) {
                let message = if &found == id {
                    format!("'{}' is its own supertype", id.name)
                } else {
                    format!("'{}' is listed twice as a supertype", found.name)
                };
                self.supertype_error(message, None, span);
                continue;
            }
            let Some(info) = self.classes.get(&found) else {
                continue;
            };
            let (found_sealed, found_own) = (info.is_sealed, info.own);
            // A sealed type's direct subtypes are declared in its file (D11 of
            // `data-enum-sealed`, the owner's answer 5): exhaustiveness in any file then reads
            // its entry alone.
            if found_sealed && !found_own {
                self.supertype_error(
                    format!(
                        "'{}' is sealed: its subtypes are declared in its file, '/{}'",
                        found.name, found.module
                    ),
                    Some(format!(
                        "move '{}' into '/{}', or list a supertype that is not sealed",
                        class.name, found.module
                    )),
                    span,
                );
                continue;
            }
            if found_sealed {
                if let Some(info) = self.classes.get_mut(&found) {
                    // Each class's supertypes are resolved once, together, so a subtype
                    // listed twice (`: S, S`) is the last one recorded: one compare, not a
                    // search of every subtype so far, which made a sealed type of `n`
                    // subtypes cost `n²` compares.
                    if info.sealed_subtypes.last() != Some(id) {
                        info.sealed_subtypes.push(id.clone());
                    }
                }
            }
            // A nested declaration is no more visible than the classes around it.
            let found_visibility = self.effective_visibility(&found);
            let own_visibility = self.effective_visibility(id);
            let Some(info) = self.classes.get(&found) else {
                continue;
            };
            let extensible = info.is_extensible();
            if rank(found_visibility) < rank(own_visibility) {
                let what = if is_interface { "interface" } else { "class" };
                self.supertype_error(
                    format!(
                        "a {} {} cannot extend the {} {} '{}'",
                        own_visibility,
                        what,
                        found_visibility,
                        if found_interface {
                            "interface"
                        } else {
                            "class"
                        },
                        found.name
                    ),
                    Some(format!(
                        "make '{}' at least as visible as '{}'",
                        found.name, class.name
                    )),
                    span,
                );
                continue;
            }
            if found_interface {
                if supertype.arguments.is_some() {
                    self.supertype_error(
                        format!("'{}' is an interface, which has no constructor", found.name),
                        Some(format!("write '{}' without parentheses", found.name)),
                        span,
                    );
                }
                interfaces.push(found.clone());
                interface_arguments.push(arguments);
                resolved.push((found, span));
                continue;
            }
            if is_interface {
                self.supertype_error(
                    format!(
                        "an interface extends interfaces only, and '{}' is a class",
                        found.name
                    ),
                    None,
                    span,
                );
                continue;
            }
            if superclass.is_some() {
                self.supertype_error(
                    format!(
                        "a class has one superclass, and '{}' would be a second one",
                        found.name
                    ),
                    Some("implement interfaces for the other supertypes".to_string()),
                    span,
                );
                continue;
            }
            if !extensible {
                self.supertype_error(
                    format!("'{}' is final, so it cannot be extended", found.name),
                    Some(format!("declare it 'open class {}'", found.name)),
                    span,
                );
                continue;
            }
            // A class without a primary constructor initializes its superclass in its
            // constructors (D6 of `class-constructors-and-overloads`).
            let without_primary =
                class.constructor.is_none() && class.secondary_constructors().next().is_some();
            if supertype.arguments.is_some() && without_primary {
                self.supertype_error(
                    format!(
                        "'{}' has no primary constructor, so it cannot call the constructor of '{}' here",
                        class.name, found.name
                    ),
                    Some(format!(
                        "write '{}' without arguments, and call ': super(...)' in each constructor",
                        found.name
                    )),
                    span,
                );
            }
            if supertype.arguments.is_none() && !without_primary {
                self.supertype_error(
                    format!(
                        "'{}' is a class: its constructor is called where it is extended",
                        found.name
                    ),
                    Some(format!("write '{}()'", found.name)),
                    span,
                );
            }
            superclass = Some(found.clone());
            superclass_arguments = arguments;
            resolved.push((found, span));
        }
        if let Some(info) = self.classes.get_mut(id) {
            info.superclass = superclass;
            info.interfaces = interfaces;
            info.superclass_arguments = superclass_arguments;
            info.interface_arguments = interface_arguments;
        }
        self.store_supertypes(id);
        resolved
    }

    /// Writes the supertypes and openness of `id` into its type-table record.
    fn store_supertypes(&mut self, id: &NominalId) {
        let Some(info) = self.classes.get(id) else {
            return;
        };
        if info.is_interface() {
            let mut record = self.types.interface(id).cloned().unwrap_or_default();
            record.supertypes = info.interfaces.clone();
            record.supertype_arguments = info.interface_arguments.clone();
            self.types.replace_interface(id.clone(), record);
        } else {
            let mut record = self.types.class_hierarchy(id).cloned().unwrap_or_default();
            record.superclass = info.superclass.clone();
            record.interfaces = info.interfaces.clone();
            record.superclass_arguments = info.superclass_arguments.clone();
            record.interface_arguments = info.interface_arguments.clone();
            record.is_open = info.is_open;
            record.is_abstract = info.is_abstract;
            self.types.set_class_hierarchy(id, record);
        }
        self.member_owners.borrow_mut().clear();
        self.member_sets.borrow_mut().clear();
        self.table_positions.borrow_mut().clear();
    }

    // --- The records the tables are built from (D10).

    /// The members of the record of `id` that a table may hold: those that are not private,
    /// by key, each with whether it has a body and whether a subclass may override it.
    pub(super) fn table_members(info: &ClassInfo) -> Vec<TableMember> {
        let mut members = Vec::new();
        for (name, member) in &info.members {
            if name.contains('#') || member.visibility() == Visibility::Private {
                continue;
            }
            let modifiers = member.modifiers();
            let is_open = info.is_interface()
                || modifiers.is_open
                || modifiers.is_abstract
                || (modifiers.is_override && !modifiers.is_final && info.is_extensible());
            let (parameters, signature) = match member {
                Member::Function(function) => (
                    function.parameters.clone(),
                    function.extension.symbol.signature(),
                ),
                Member::Property(_) => (
                    prism_typed_tree::Signature {
                        parameters: Vec::new(),
                        vararg: None,
                    },
                    None,
                ),
            };
            for key in table_keys(name, member) {
                members.push(TableMember {
                    key,
                    has_body: modifiers.has_body,
                    is_open,
                    is_override: modifiers.is_override,
                    parameters: parameters.clone(),
                    signature: signature.clone(),
                });
            }
        }
        members.sort_by(|a, b| a.key.cmp(&b.key));
        members
    }

    /// Gives each override of the class or interface `class` that writes no visibility the
    /// visibility of what it overrides, as Kotlin does: a `protected` member stays protected
    /// below.
    pub(super) fn inherit_override_visibilities(&mut self, class: &ClassDecl, id: &NominalId) {
        let mut unwritten: Vec<(String, Option<(Visibility, Span)>)> = Vec::new();
        for member in &class.members {
            match member {
                ClassMember::Function(function)
                    if function.modifiers.is_override && !function.visibility_written =>
                {
                    if let Some(key) = self.declared_function_key(id, &function.function) {
                        unwritten.push((key, None));
                    }
                }
                ClassMember::Property(property)
                    if property.modifiers.is_override && property.visibility.is_none() =>
                {
                    let explicit_setter = if property.is_var {
                        property.setter_visibility().map(|vis| {
                            let span = property
                                .setter
                                .as_ref()
                                .map_or(property.span, |setter| setter.span);
                            (vis, span)
                        })
                    } else {
                        None
                    };
                    unwritten.push((property.name.clone(), explicit_setter));
                }
                _ => {}
            }
        }
        for parameter in class
            .constructor
            .iter()
            .flat_map(|constructor| &constructor.params)
        {
            if let Some(modifier) = parameter.property {
                if parameter.modifiers.is_override && modifier.visibility.is_none() {
                    unwritten.push((parameter.param.name.clone(), None));
                }
            }
        }
        for (key, explicit_setter) in unwritten {
            let Some((_, overridden)) = self.overridden(id, &key) else {
                continue;
            };
            let visibility = overridden.visibility();
            let mut invalid_setter: Option<(Visibility, Span)> = None;
            if let Some(member) = self
                .classes
                .get_mut(id)
                .and_then(|info| info.members.get_mut(&key))
            {
                match member {
                    Member::Function(function) => {
                        function.visibility = visibility;
                        function.extension.symbol.set_visibility(visibility);
                    }
                    Member::Property(property) => {
                        property.visibility = visibility;
                        match explicit_setter {
                            None => {
                                property.setter_visibility = visibility;
                                if let Some(setter) = &mut property.setter {
                                    setter.symbol.set_visibility(visibility);
                                }
                            }
                            Some((setter_vis, setter_span))
                                if rank(setter_vis) > rank(visibility) =>
                            {
                                invalid_setter = Some((setter_vis, setter_span));
                                property.setter_visibility = visibility;
                                if let Some(setter) = &mut property.setter {
                                    setter.symbol.set_visibility(visibility);
                                }
                            }
                            Some(_) => {}
                        }
                        if let Some(getter) = &mut property.getter {
                            getter.symbol.set_visibility(visibility);
                        }
                    }
                }
            }
            if let Some((setter_vis, setter_span)) = invalid_setter {
                self.invalid_class(
                    format!(
                        "the setter of '{}' is '{}', more visible than the property, which is '{}'",
                        key, setter_vis, visibility
                    ),
                    None,
                    setter_span,
                );
            }
        }
    }

    /// Gives the member functions of the file's classes and interfaces `own`, and once those
    /// of the types its imports give it, their keys (D2 of
    /// `class-constructors-and-overloads`): the records are given theirs by the type table,
    /// each after its supertypes, and each type's own table of members takes them, with the
    /// signature its symbols carry.
    pub(super) fn finish_member_keys(&mut self, own: &[NominalId]) {
        for id in own {
            self.record_hierarchy(id);
        }
        let mut retake: Vec<NominalId> = own.to_vec();
        if !self.imported_keys_given {
            self.imported_keys_given = true;
            self.types.assign_all_member_keys();
            // The shared tables' classes were re-keyed when they were built, after their
            // supertypes, which are theirs (D26 of `kotlin-collections`).
            retake = self
                .classes
                .keys()
                .filter(|id| !self.classes.is_in_base(*id))
                .cloned()
                .collect();
            retake.sort();
        } else {
            let mut done = std::collections::HashSet::new();
            for id in own {
                self.types.assign_keys_after_supertypes(id, &mut done);
            }
        }
        for id in &retake {
            self.take_record_keys(id);
        }
        self.member_owners.borrow_mut().clear();
        self.member_sets.borrow_mut().clear();
        self.table_positions.borrow_mut().clear();
    }

    /// Re-keys the member functions of the class or interface `id` as its record keys them: a
    /// member that is not private by the record entry of its parameter types, a private one by
    /// its name alone unless the type sees another member function of its name.
    fn take_record_keys(&mut self, id: &NominalId) {
        let Some(info) = self.classes.get(id) else {
            return;
        };
        let has_functions = info.members.keys().any(|key| key.ends_with(')'));
        // Nothing to re-key, the common case: every function keyed by its name here and in the
        // record, and none private, whose key would depend on the supertypes'.
        let untyped = |key: &String| !key.ends_with(')') || key.ends_with("()");
        let unchanged = info.members.iter().all(|(key, member)| {
            untyped(key)
                && !matches!(member, Member::Function(function)
                    if function.visibility == Visibility::Private)
        }) && self.types.interface(id).map_or_else(
            || {
                self.types
                    .class_hierarchy(id)
                    .is_none_or(|hierarchy| hierarchy.members.iter().all(|m| untyped(&m.key)))
            },
            |interface| interface.members.iter().all(|m| untyped(&m.key)),
        );
        if has_functions && !unchanged {
            let ancestors = self.types.ancestors(id);
            let old = std::mem::take(&mut self.classes.get_mut(id).expect("known").members);
            let mut renamed: std::collections::HashMap<String, Member> =
                std::collections::HashMap::with_capacity(old.len());
            let mut names: std::collections::HashMap<String, usize> =
                std::collections::HashMap::new();
            for key in old.keys() {
                if let Some(name) = prism_typed_tree::hierarchy::function_name(key) {
                    *names.entry(name.to_string()).or_default() += 1;
                }
            }
            for (key, member) in old {
                let Member::Function(mut function) = member else {
                    renamed.insert(key, member);
                    continue;
                };
                let name = prism_typed_tree::hierarchy::member_symbol(&key).to_string();
                let (new_key, signature) = if function.visibility != Visibility::Private {
                    match self
                        .types
                        .declared_functions(id, &name)
                        .iter()
                        .find(|entry| entry.parameters == function.parameters)
                    {
                        Some(entry) => (entry.key.clone(), entry.signature.clone()),
                        None => (key.clone(), function.extension.symbol.signature()),
                    }
                } else {
                    let several = names.get(&name).is_some_and(|count| *count > 1)
                        || ancestors.iter().any(|ancestor| {
                            !self.types.declared_functions(ancestor, &name).is_empty()
                        });
                    if several {
                        let signature = function.parameters.clone();
                        (
                            prism_typed_tree::hierarchy::function_key_of(&name, Some(&signature)),
                            Some(signature),
                        )
                    } else {
                        (function_key(&name), None)
                    }
                };
                function.extension.symbol.set_path_signature(signature);
                renamed.insert(new_key, Member::Function(function));
            }
            // The names some of whose functions are keyed by their parameter types.
            let mut overloads: std::collections::HashMap<String, Vec<String>> =
                std::collections::HashMap::new();
            for key in renamed.keys() {
                if key.ends_with(')') && !key.ends_with("()") {
                    let name = prism_typed_tree::hierarchy::member_symbol(key).to_string();
                    overloads.entry(name).or_default();
                }
            }
            for (name, keys) in overloads.iter_mut() {
                let single = function_key(name);
                keys.extend(
                    renamed
                        .keys()
                        .filter(|key| {
                            **key == single
                                || (key.ends_with(')')
                                    && prism_typed_tree::hierarchy::member_symbol(key) == name)
                        })
                        .cloned(),
                );
                keys.sort();
                self.overloaded_member_names.insert(name.clone());
            }
            let info = self.classes.get_mut(id).expect("known");
            info.members = renamed;
            info.overloads = overloads;
        }
        // A type known for its contents alone keeps the signatures of its functions by key.
        if let Some(signatures) = self.hidden_member_signatures.remove(id) {
            let mut renamed = std::collections::HashMap::with_capacity(signatures.len());
            for (key, (ty, is_override)) in signatures {
                let name = prism_typed_tree::hierarchy::member_symbol(&key).to_string();
                let parameters = match &ty {
                    Type::Fn { params, .. } => params.clone(),
                    _ => Vec::new(),
                };
                let new_key = self
                    .types
                    .declared_functions(id, &name)
                    .iter()
                    .find(|entry| entry.parameters.parameters == parameters)
                    .map_or(key.clone(), |entry| entry.key.clone());
                if self
                    .hidden_operator_members
                    .remove(&(id.clone(), key.clone()))
                {
                    self.hidden_operator_members
                        .insert((id.clone(), new_key.clone()));
                }
                renamed.insert(new_key, (ty, is_override));
            }
            self.hidden_member_signatures.insert(id.clone(), renamed);
        }
    }

    /// The member functions named `name` that the class or interface `id` inherits, written
    /// with their parameter types as `id` sees them (`'f(Int)'`).
    /// The ancestor of `id` that declares a member keyed `key` and whose file this one does
    /// not import, so that its declaration is not read.
    fn unimported_declarer(&self, id: &NominalId, key: &str) -> Option<NominalId> {
        let name = member_name(key);
        // A type this file knows only by name holds no members of its own here.
        self.types.ancestors(id).into_iter().find(|ancestor| {
            !self
                .classes
                .get(ancestor)
                .is_some_and(|info| member_with_key(info, key).is_some())
                && self
                    .types
                    .declared_functions(ancestor, name)
                    .iter()
                    .any(|function| function.key == key)
        })
    }

    fn inherited_overload_texts(&self, id: &NominalId, name: &str) -> Vec<String> {
        let mut texts = Vec::new();
        for ancestor in self.types.ancestors(id) {
            for function in self.types.declared_functions(&ancestor, name) {
                let parameters: Vec<String> = self
                    .types
                    .inherited_parameters(id, &ancestor, function)
                    .iter()
                    .map(|ty| ty.to_string())
                    .collect();
                let text = format!("'{}({})'", name, parameters.join(", "));
                if !texts.contains(&text) {
                    texts.push(text);
                }
            }
        }
        texts
    }

    /// Reports `E4046` at the class or interface `id`, declared at `span`, for each key that
    /// two of its supertypes give members of different parameter types: two supertypes that
    /// each declare a function of one name once, differently (D4 of
    /// `class-constructors-and-overloads`, not supported yet). One pass over the supertypes'
    /// member functions.
    pub(super) fn check_member_joins(&mut self, id: &NominalId, span: Span) -> bool {
        // Two supertypes meet only in a type that lists two: below one, the set is its
        // supertype's, already checked (a chain stays linear).
        let direct = self.types.direct_supertypes(id).len();
        if direct < 2 {
            return true;
        }
        let mut seen: std::collections::HashMap<String, (NominalId, Vec<Type>)> =
            std::collections::HashMap::new();
        let mut reported: Vec<String> = Vec::new();
        let mut errors = Vec::new();
        // The other way round: one signature under two keys, from a supertype where its name
        // is overloaded and one where it is not, which no table position joins either.
        let mut keyed: std::collections::HashMap<(String, Vec<Type>), (NominalId, String)> =
            std::collections::HashMap::new();
        for ancestor in self.types.ancestors(id) {
            let members: &[TableMember] = match self.types.interface(&ancestor) {
                Some(interface) => &interface.members,
                None => match self.types.class_hierarchy(&ancestor) {
                    Some(hierarchy) => &hierarchy.members,
                    None => continue,
                },
            };
            for function in members.iter().filter(|member| member.is_function()) {
                let parameters = self.types.inherited_parameters(id, &ancestor, function);
                let name = member_name(&function.key).to_string();
                match keyed.get(&(name.clone(), parameters.clone())) {
                    Some((first, key))
                        if *key != function.key && !reported.contains(&function.key) =>
                    {
                        reported.push(function.key.clone());
                        reported.push(key.clone());
                        errors.push((
                            format!(
                                "joining the members '{}' of '{}' and '{}', overloaded in one and not in the other, is not supported yet",
                                name, first.name, ancestor.name
                            ),
                            format!(
                                "declare the same overloads of '{}' in both supertypes, or give one of them another name",
                                name
                            ),
                        ));
                    }
                    Some(_) => {}
                    None => {
                        keyed.insert(
                            (name, parameters.clone()),
                            (ancestor.clone(), function.key.clone()),
                        );
                    }
                }
                match seen.get(&function.key) {
                    Some((first, known))
                        if *known != parameters && !reported.contains(&function.key) =>
                    {
                        reported.push(function.key.clone());
                        errors.push((
                            format!(
                                "joining the members '{}' of '{}' and '{}', which take different parameter types, is not supported yet",
                                member_name(&function.key),
                                first.name,
                                ancestor.name
                            ),
                            "declare both members in one supertype, or give one of them another name"
                                .to_string(),
                        ));
                    }
                    Some(_) => {}
                    None => {
                        seen.insert(function.key.clone(), (ancestor.clone(), parameters));
                    }
                }
            }
        }
        let joined = errors.is_empty();
        for (message, help) in errors {
            self.override_error(message, Some(help), span);
        }
        joined
    }

    /// The key under which the class or interface `id` keeps the member function `function`
    /// it declares.
    pub(super) fn declared_function_key(
        &self,
        id: &NominalId,
        function: &prism_ast::FunctionDecl,
    ) -> Option<String> {
        // One probe for a name declared once, else the keys of its overloads.
        let info = self.classes.get(id)?;
        let single = function_key(&function.name);
        std::iter::once(&single)
            .chain(info.overloads.get(&function.name).into_iter().flatten())
            .find(|key| {
                matches!(info.members.get(*key),
                    Some(Member::Function(registered)) if registered.span == function.span)
            })
            .cloned()
    }

    /// Records the members of the class or interface `id` in its type-table record.
    pub(super) fn record_hierarchy(&mut self, id: &NominalId) {
        let Some(info) = self.classes.get(id) else {
            return;
        };
        let members = Self::table_members(info);
        if info.is_interface() {
            let mut record: InterfaceDef = self.types.interface(id).cloned().unwrap_or_default();
            record.members = members;
            record.supertypes = info.interfaces.clone();
            record.supertype_arguments = info.interface_arguments.clone();
            self.types.replace_interface(id.clone(), record);
        } else {
            let mut record: ClassHierarchy =
                self.types.class_hierarchy(id).cloned().unwrap_or_default();
            record.members = members;
            record.superclass = info.superclass.clone();
            record.interfaces = info.interfaces.clone();
            record.superclass_arguments = info.superclass_arguments.clone();
            record.interface_arguments = info.interface_arguments.clone();
            record.is_open = info.is_open;
            record.is_abstract = info.is_abstract;
            self.types.set_class_hierarchy(id, record);
        }
        self.member_owners.borrow_mut().clear();
        self.member_sets.borrow_mut().clear();
        self.table_positions.borrow_mut().clear();
    }

    // --- Abstract members (D5).

    /// Reports `E4047` for each concrete class of the file that leaves a member it inherits
    /// abstract, or inherits two bodies of one member and overrides neither.
    pub(super) fn check_implementations(&mut self, file: &SourceFile) {
        for class in declared_types(file) {
            let id = self.class_id_of(class);
            let Some(info) = self.classes.get(&id) else {
                continue;
            };
            if !info.own || info.is_interface() || info.is_abstract {
                continue;
            }
            self.check_implemented(&id, &class.name, class.name_span);
        }
    }

    /// Reports `E4047` at `span` when the class `id`, named `name`, has a member without an
    /// implementation or with two.
    pub(super) fn check_implemented(&mut self, id: &NominalId, name: &str, span: Span) {
        // Below a concrete superclass, which implements every member it has, a class that
        // lists no interface and declares no abstract member implements them too: a chain of
        // depth `d` is checked in `d` steps, not `d^2 / 2` positions.
        if let Some(hierarchy) = self.types.class_hierarchy(id) {
            let complete_above = hierarchy.superclass.as_ref().is_some_and(|superclass| {
                self.types
                    .class_hierarchy(superclass)
                    .is_some_and(|above| !above.is_abstract)
            });
            if complete_above
                && hierarchy.interfaces.is_empty()
                && hierarchy.members.iter().all(|member| member.has_body)
            {
                return;
            }
        }
        let mut keys: Vec<String> = self
            .types
            .class_table(id)
            .into_iter()
            .map(|position| position.key)
            .collect();
        let mut seen: std::collections::HashSet<String> = keys.iter().cloned().collect();
        for interface in self.types.implemented_interfaces(id) {
            for key in self.types.interface_table(&interface) {
                if seen.insert(key.clone()) {
                    keys.push(key);
                }
            }
        }
        let mut missing = Vec::new();
        for key in keys {
            match self.types.implementation(id, &key) {
                Implementation::Abstract => {
                    let declaring = self
                        .declaring_types(id, &key)
                        .first()
                        .map_or_else(String::new, |owner| owner.name.clone());
                    missing.push(format!("'{}' of '{}'", member_name(&key), declaring));
                }
                Implementation::Ambiguous(owners) => {
                    let owners: Vec<String> = owners
                        .iter()
                        .map(|owner| format!("'{}' of '{}'", member_name(&key), owner.name))
                        .collect();
                    missing.push(format!("one of {}", owners.join(" and ")));
                }
                Implementation::Declared(_) | Implementation::Any => {}
            }
        }
        if missing.is_empty() {
            return;
        }
        self.errors.push(TypeError::AbstractMemberNotImplemented {
            message: format!("'{}' does not implement {}", name, missing.join(", ")),
            help: Some(
                "override each of them in the class, or declare the class 'abstract'".to_string(),
            ),
            span,
        });
    }

    /// The types in the hierarchy of `id` that declare the member keyed `key`: its superclass
    /// chain, nearest first, then its interfaces.
    fn declaring_types(&self, id: &NominalId, key: &str) -> Vec<NominalId> {
        let declares = |owner: &NominalId| {
            self.classes
                .get(owner)
                .is_some_and(|info| member_with_key(info, key).is_some())
        };
        let mut found: Vec<NominalId> = self
            .types
            .superclass_chain(id)
            .into_iter()
            .filter(|owner| declares(owner))
            .collect();
        found.extend(
            self.types
                .implemented_interfaces(id)
                .into_iter()
                .filter(|owner| declares(owner)),
        );
        found
    }

    // --- Lookup (D6).

    /// The supertype of `id` that declares a member `name` visible here, nearest first: the
    /// superclass chain, then the interfaces. `None` when `id` itself has one, or nothing has.
    /// Memoized per type and name.
    pub(super) fn inherited_owner(&self, id: &NominalId, name: &str) -> Option<NominalId> {
        let key = (id.clone(), name.to_string());
        if let Some(found) = self.member_owners.borrow().get(&key) {
            return found.clone();
        }
        let found = self.find_inherited_owner(id, name);
        self.member_owners.borrow_mut().insert(key, found.clone());
        found
    }

    fn find_inherited_owner(&self, id: &NominalId, name: &str) -> Option<NominalId> {
        if self.class_member(id, name).is_some() {
            return None;
        }
        let has = |owner: &NominalId| self.class_member(owner, name).is_some();
        let chain = self.types.superclass_chain(id);
        if let Some(owner) = chain.iter().skip(1).find(|owner| has(owner)) {
            return Some(owner.clone());
        }
        // The interfaces, those listed nearest first.
        let mut pending: std::collections::VecDeque<NominalId> = chain
            .iter()
            .filter_map(|class| self.classes.get(class))
            .flat_map(|info| info.interfaces.iter().cloned())
            .collect();
        if self.classes.get(id).is_some_and(ClassInfo::is_interface) {
            pending.extend(
                self.classes
                    .get(id)
                    .expect("a known class")
                    .interfaces
                    .iter()
                    .cloned(),
            );
        }
        let mut seen = std::collections::HashSet::new();
        while let Some(interface) = pending.pop_front() {
            if !seen.insert(interface.clone()) {
                continue;
            }
            if has(&interface) {
                return Some(interface);
            }
            if let Some(info) = self.classes.get(&interface) {
                pending.extend(info.interfaces.iter().cloned());
            }
        }
        None
    }

    /// Whether the class or interface `id` has a member `name` visible here, its own or
    /// inherited.
    pub(super) fn has_object_member(&self, id: &NominalId, name: &str) -> bool {
        self.class_member(id, name).is_some() || self.inherited_owner(id, name).is_some()
    }

    /// Whether a `protected` member of `id` is visible where the checker is: in the body of
    /// `id` or of one of its subclasses, lambdas and nested classes included (D5).
    pub(super) fn protected_visible(&self, id: &NominalId) -> bool {
        self.class_scope
            .iter()
            .any(|scope| self.types.is_nominal_subtype(scope, id))
    }

    /// When the member `name` of the object `receiver` (a class or interface value, its
    /// nullable, or behind references) is one its type inherits, the receiver as a value of
    /// the supertype that declares it (D6): consumed, and upcast. `None` for a member of the
    /// type itself, and for any other receiver.
    pub(super) fn receiver_for_inherited(
        &mut self,
        receiver: prism_typed_tree::ExpressionId,
        name: &str,
    ) -> Option<prism_typed_tree::ExpressionId> {
        let ty = self.ty(receiver);
        let id = match super::ownership::peel_indirection(&ty) {
            Type::Class { id, .. } | Type::Interface { id, .. } => id.clone(),
            Type::Nullable(inner) => match inner.as_ref() {
                Type::Class { id, .. } | Type::Interface { id, .. } => id.clone(),
                _ => return None,
            },
            _ => return None,
        };
        let owner = self.inherited_owner(&id, name)?;
        Some(self.receiver_upcast_to(receiver, &owner))
    }

    /// The object `receiver` (a class or interface value, its nullable, or behind references)
    /// as a value of its supertype `owner`, with the arguments it gives `owner`: consumed, and
    /// upcast.
    pub(super) fn receiver_upcast_to(
        &mut self,
        receiver: prism_typed_tree::ExpressionId,
        owner: &NominalId,
    ) -> prism_typed_tree::ExpressionId {
        let ty = self.ty(receiver);
        let nullable = matches!(super::ownership::peel_indirection(&ty), Type::Nullable(_));
        let object = self.peel_indirection_nodes(receiver);
        let object = self.consume(object);
        // With the arguments the receiver gives the supertype (D6 of `generic-classes`).
        let target = match (self.object_type(owner), self.arguments_toward(&ty, owner)) {
            (Type::Class { id, .. }, Some(arguments)) => Type::Class { id, arguments },
            (Type::Interface { id, .. }, Some(arguments)) => Type::Interface { id, arguments },
            (target, _) => target,
        };
        let target = if nullable { target.nullable() } else { target };
        let upcast = self.coerce_to(object, &target);
        self.inherited_receivers.insert(upcast);
        upcast
    }

    /// The supertype `owner` instantiated with the type arguments `reached` gives it, or `None`
    /// when `reached` is already `owner` or cannot convert to it.
    pub(super) fn owner_target(&self, reached: &Type, owner: &Type) -> Option<Type> {
        let (Type::Class { id: owner, .. } | Type::Interface { id: owner, .. }) = owner else {
            return None;
        };
        if reached.is_comparable_builtin() && owner.is_comparable() {
            return Some(Type::Interface {
                id: owner.clone(),
                arguments: vec![reached.clone()],
            });
        }
        let (Type::Class { id, .. } | Type::Interface { id, .. }) = reached else {
            return None;
        };
        if id == owner {
            return None;
        }
        Some(
            match (
                self.object_type(owner),
                self.arguments_toward(reached, owner),
            ) {
                (Type::Class { id, .. }, Some(arguments)) => Type::Class { id, arguments },
                (Type::Interface { id, .. }, Some(arguments)) => Type::Interface { id, arguments },
                (target, _) => target,
            },
        )
    }

    /// The receiver `receiver` of type `reached` upcast to `owner`, the class or interface type
    /// that declares a member chosen among overloads, with the arguments `reached` gives it;
    /// `None` when `reached` is that type already.
    pub(super) fn upcast_to_owner(
        &mut self,
        receiver: prism_typed_tree::ExpressionId,
        reached: &Type,
        owner: &Type,
    ) -> Option<(prism_typed_tree::ExpressionId, Type)> {
        let target = self.owner_target(reached, owner)?;
        let object = self.peel_indirection_nodes(receiver);
        let object = self.consume(object);
        let upcast = self.coerce_to(object, &target);
        self.inherited_receivers.insert(upcast);
        Some((upcast, target))
    }

    /// `this`, as a value of the supertype `target`, for a `super` call or read.
    pub(super) fn super_receiver(
        &mut self,
        target: &NominalId,
        span: Span,
    ) -> Option<prism_typed_tree::ExpressionId> {
        let symbol = self.env.lookup(super::THIS)?.clone();
        let this = self.symbol_node(&symbol, super::THIS, span);
        let this_type = self.ty(this);
        let object = self.peel_indirection_nodes(this);
        let object = self.consume(object);
        // With the arguments the class gives the supertype (D6 of `generic-classes`): a
        // `super.pick(x)` in `class C : G<Double>` takes and gives a `Double`.
        let target = match (
            self.object_type(target),
            self.arguments_toward(&this_type, target),
        ) {
            (Type::Class { id, .. }, Some(arguments)) => Type::Class { id, arguments },
            (Type::Interface { id, .. }, Some(arguments)) => Type::Interface { id, arguments },
            (target, _) => target,
        };
        Some(self.coerce_to(object, &target))
    }

    /// `super` or `super<T>` before a property: `this` as the superclass, or as `T`, or as the
    /// one interface the class lists when it has no superclass. A node of
    /// [`TypeChecker::super_receivers`], whose members never dispatch.
    pub(super) fn infer_super_value(
        &mut self,
        qualifier: Option<&(String, Span)>,
        span: Span,
    ) -> prism_typed_tree::ExpressionId {
        let Some(class) = self.super_class(span) else {
            return self.error_node(Vec::new(), span);
        };
        let info = self.classes.get(&class).cloned();
        let direct: Vec<NominalId> = info
            .iter()
            .flat_map(|info| info.superclass.iter().chain(info.interfaces.iter()))
            .cloned()
            .collect();
        let owner = match qualifier {
            Some((written, written_span)) => {
                match direct.iter().find(|owner| owner.name == *written) {
                    Some(owner) => owner.clone(),
                    None => {
                        self.override_error(
                            format!(
                                "'super<{}>' names no supertype that '{}' lists",
                                written, class.name
                            ),
                            None,
                            *written_span,
                        );
                        return self.error_node(Vec::new(), span);
                    }
                }
            }
            None => match (
                info.as_ref().and_then(|info| info.superclass.clone()),
                direct.as_slice(),
            ) {
                (Some(superclass), _) => superclass,
                (None, [only]) => only.clone(),
                _ => {
                    self.override_error(
                        format!(
                            "'super' in '{}' names no one supertype: write 'super<T>.name'",
                            class.name
                        ),
                        None,
                        span,
                    );
                    return self.error_node(Vec::new(), span);
                }
            },
        };
        match self.super_receiver(&owner, span) {
            Some(receiver) => {
                self.builder.super_receivers.insert(receiver);
                receiver
            }
            None => self.error_node(Vec::new(), span),
        }
    }

    /// The class whose body encloses the checker, for `super`: reports `E4046` outside one.
    pub(super) fn super_class(&mut self, span: Span) -> Option<NominalId> {
        let class = self.class_scope.last().cloned();
        if class.is_none() {
            self.override_error(
                "'super' names what a class inherits: it is written in a class's body".to_string(),
                None,
                span,
            );
        }
        class
    }

    // --- Members that track their caller (`state-objects` D10).

    /// Whether the member keyed `key` of the class or interface `id` (a function key, a
    /// property's name for its getter, `name#set` for its setter) receives its call's location:
    /// whether the declaration that introduces it, the first in the hierarchy above `id` to
    /// declare that function or accessor, is annotated `@TrackCaller`. An override is bound
    /// by its introducer, so a call through any table and the code it reaches agree on the
    /// hidden argument; a mark on an override changes nothing.
    pub(super) fn member_tracks_caller(&self, id: &NominalId, key: &str) -> bool {
        let (table_key, setter) = match key.strip_suffix(prism_ast::decl::SETTER_SUFFIX) {
            Some(property) => (property, true),
            None => (key, false),
        };
        self.introducer_tracks_caller(id, table_key, setter, 0)
    }

    fn introducer_tracks_caller(
        &self,
        id: &NominalId,
        table_key: &str,
        setter: bool,
        depth: usize,
    ) -> bool {
        // A hierarchy is acyclic once checked; the bound only guards one that is not yet.
        if depth > 64 {
            return false;
        }
        let Some(info) = self.classes.get(id) else {
            return false;
        };
        let supertypes = info.superclass.iter().chain(info.interfaces.iter());
        for supertype in supertypes {
            if self.declares_accessor(supertype, table_key, setter, depth + 1) {
                return self.introducer_tracks_caller(supertype, table_key, setter, depth + 1);
            }
        }
        match info.members.get(table_key) {
            Some(Member::Function(function)) => !setter && function.modifiers.tracks_caller,
            Some(Member::Property(property)) => {
                property.modifiers.tracks_caller && (!setter || property.is_var)
            }
            None => false,
        }
    }

    /// Whether the class or interface `id`, or a type above it, declares the function or the
    /// accessor `table_key` names: a setter only on a `var`.
    fn declares_accessor(
        &self,
        id: &NominalId,
        table_key: &str,
        setter: bool,
        depth: usize,
    ) -> bool {
        if depth > 64 {
            return false;
        }
        let Some(info) = self.classes.get(id) else {
            return false;
        };
        match info.members.get(table_key) {
            Some(Member::Function(_)) if !setter => return true,
            Some(Member::Property(property)) if !setter || property.is_var => return true,
            _ => {}
        }
        info.superclass
            .iter()
            .chain(info.interfaces.iter())
            .any(|supertype| self.declares_accessor(supertype, table_key, setter, depth + 1))
    }

    /// The table key of the member `member` (`name#set` for a setter) a call of `extension`
    /// names, as [`Self::member_callee`] keys it, with the class or interface it is a member
    /// of.
    pub(super) fn member_key(
        extension: &super::extensions::Extension,
        member: &str,
    ) -> Option<(NominalId, String)> {
        let id = match &extension.receiver {
            Type::Class { id, .. } | Type::Interface { id, .. } => id.clone(),
            _ => return None,
        };
        let key = if extension.property || member.ends_with(prism_ast::decl::SETTER_SUFFIX) {
            member.to_string()
        } else {
            prism_typed_tree::hierarchy::function_key_of(
                member,
                extension.symbol.signature().as_ref(),
            )
        };
        Some((id, key))
    }

    // --- Calls (D9).

    /// The callee of a call of the member `extension` named `member` (`name#set` for a
    /// setter) on `receiver`, its first argument: a dispatched call when the member is open on
    /// a class type, or any member of an interface on an interface type, else the direct call
    /// of `path`. A `super` call, a final member, a final class and a member of a class private
    /// to the file that no class of the file overrides are called directly.
    pub(super) fn member_callee(
        &self,
        extension: &super::extensions::Extension,
        member: &str,
        path: prism_typed_tree::DeclarationPath,
        receiver: prism_typed_tree::ExpressionId,
    ) -> prism_typed_tree::Callee {
        use prism_typed_tree::{Callee, Dispatch, DispatchKind};
        let direct = Callee::Function(path.clone());
        let (id, interface) = match &extension.receiver {
            Type::Class { id, .. } => (id.clone(), false),
            Type::Interface { id, .. } => (id.clone(), true),
            _ => return direct,
        };
        if self.builder.super_receivers.contains(&receiver) {
            return direct;
        }
        // An overload's key carries the parameter types its symbol carries (D2 of
        // `class-constructors-and-overloads`).
        let Some((_, key)) = Self::member_key(extension, member) else {
            return direct;
        };
        let Some(info) = self.classes.get(&id) else {
            return direct;
        };
        let table_key = match key.strip_suffix(prism_ast::decl::SETTER_SUFFIX) {
            Some(property) => property.to_string(),
            None => key.clone(),
        };
        // The member the type keeps under the key must be the function called: an extension
        // of the type whose key, its name alone where its file does not overload it, is a
        // member's, is called directly, never through the member's position (review of
        // `class-constructors-and-overloads`).
        let is_member = |member: &Member| match member {
            Member::Function(function) => {
                function.extension.module == extension.module
                    && function.extension.symbol.span == extension.symbol.span
            }
            Member::Property(_) => true,
        };
        if !extension.property
            && !member.ends_with(prism_ast::decl::SETTER_SUFFIX)
            && !info.members.get(&table_key).is_some_and(is_member)
        {
            return direct;
        }
        if interface {
            return match self.table_position(&id, &key) {
                Some(position) => Callee::Dispatched(Box::new(Dispatch {
                    member: path,
                    kind: DispatchKind::Interface { interface: id },
                    position: position as u32,
                })),
                // A private member of the interface, called in its own body.
                None => direct,
            };
        }
        // Rule 1: a final class, or a final member.
        if !info.is_extensible() {
            return direct;
        }
        let open = info
            .members
            .get(&table_key)
            .is_some_and(|member| self.is_overridable(&id, member));
        if !open {
            return direct;
        }
        // Rule 4: a class private to the file that no class of the file overrides below.
        if info.own
            && info.visibility == Visibility::Private
            && !self.overridden_below.contains(&(id.clone(), key.clone()))
            && !self.objects_extend_unknown
            && !self.extended_by_objects.contains(&id)
        {
            return direct;
        }
        match self.table_position(&id, &key) {
            Some(position) => Callee::Dispatched(Box::new(Dispatch {
                member: path,
                kind: DispatchKind::Virtual { class: id },
                position: position as u32,
            })),
            None => direct,
        }
    }

    /// The position of the member keyed `key` in the table of the class or interface `id`,
    /// from the table ordered once per type and kept until a hierarchy record changes.
    fn table_position(&self, id: &NominalId, key: &str) -> Option<usize> {
        let positions = self.table_positions.borrow().get(id).cloned();
        let positions = match positions {
            Some(positions) => positions,
            None => {
                let keys: Vec<String> = if self.types.is_interface(id) {
                    self.types.interface_table(id)
                } else {
                    self.types
                        .class_table(id)
                        .into_iter()
                        .map(|position| position.key)
                        .collect()
                };
                let positions: std::collections::HashMap<String, usize> = keys
                    .into_iter()
                    .enumerate()
                    .map(|(index, key)| (key, index))
                    .collect();
                let positions = std::rc::Rc::new(positions);
                self.table_positions
                    .borrow_mut()
                    .insert(id.clone(), positions.clone());
                positions
            }
        };
        positions.get(key).copied()
    }

    /// Records, for each override of the file's class `id`, that each of its ancestors has the
    /// member overridden below it (D9's rule 4): one walk of the superclass chain per override.
    pub(super) fn record_overrides_below(&mut self, id: &NominalId) {
        let Some(info) = self.classes.get(id) else {
            return;
        };
        let keys: Vec<String> = info
            .members
            .iter()
            .filter(|(name, member)| !name.contains('#') && member.modifiers().is_override)
            .flat_map(|(name, member)| table_keys(name, member))
            .collect();
        if keys.is_empty() {
            return;
        }
        for ancestor in self.types.superclass_chain(id).into_iter().skip(1) {
            for key in &keys {
                self.overridden_below
                    .insert((ancestor.clone(), key.clone()));
            }
        }
    }

    // --- Overriding (D5).

    /// Whether a member of `owner` is visible to a subclass declared in the current file:
    /// `private` members are never inherited, cross-root `internal` members are hidden across the
    /// library/workspace boundary, and `package` members are hidden from other packages.
    fn member_visible_to_subclass(&self, owner: &ClassInfo, member: &Member) -> bool {
        match member.visibility() {
            Visibility::Public | Visibility::Protected => true,
            Visibility::Private => false,
            Visibility::Internal => owner.in_library == self.in_library,
            Visibility::Package => owner.package == self.current_package.as_deref().unwrap_or(""),
        }
    }

    /// The member keyed `key` that the class or interface `id` would override: the nearest
    /// declaration visible to `id` in its supertypes, with its owner, or one of `Any`'s.
    pub(super) fn overridden(&self, id: &NominalId, key: &str) -> Option<(NominalId, Member)> {
        // The superclass chain first, walked only as far as the nearest declaration: an
        // override of its superclass's member costs one step, not a walk of the chain.
        let mut seen: std::collections::HashSet<&NominalId> = std::collections::HashSet::new();
        let mut current = self.classes.get(id)?.superclass.as_ref();
        while let Some(class) = current {
            if !seen.insert(class) {
                break;
            }
            if let Some(member) = self.classes.get(class).and_then(|info| {
                member_with_key(info, key)
                    .filter(|member| self.member_visible_to_subclass(info, member))
            }) {
                return Some((class.clone(), member.clone()));
            }
            current = self.types.superclass(class);
        }
        self.override_candidates(id).into_iter().find_map(|owner| {
            let owner_info = self.classes.get(&owner)?;
            member_with_key(owner_info, key)
                .filter(|member| self.member_visible_to_subclass(owner_info, member))
                .map(|member| (owner.clone(), member.clone()))
        })
    }

    /// The supertypes of the class or interface `id` in the order an override looks for the
    /// member it overrides: the superclass chain, nearest first, then the interfaces of the
    /// class and of each superclass, each followed by those it extends.
    pub(super) fn override_candidates(&self, id: &NominalId) -> Vec<NominalId> {
        let Some(info) = self.classes.get(id) else {
            return Vec::new();
        };
        let mut candidates: Vec<NominalId> = Vec::new();
        if let Some(superclass) = &info.superclass {
            candidates.extend(self.types.superclass_chain(superclass));
        }
        let mut interfaces: Vec<NominalId> = info.interfaces.clone();
        for class in &candidates {
            if let Some(class_info) = self.classes.get(class) {
                interfaces.extend(class_info.interfaces.iter().cloned());
            }
        }
        let mut all = Vec::new();
        for interface in interfaces {
            if !all.contains(&interface) {
                all.push(interface.clone());
            }
            for inherited in self.types.implemented_interfaces(&interface) {
                if !all.contains(&inherited) {
                    all.push(inherited);
                }
            }
        }
        candidates.extend(all);
        candidates
    }

    /// Whether the member `member` of `owner` may be overridden: open, abstract, an open
    /// override, or a member of an interface.
    fn is_overridable(&self, owner: &NominalId, member: &Member) -> bool {
        let Some(info) = self.classes.get(owner) else {
            return false;
        };
        let modifiers = member.modifiers();
        info.is_interface()
            || modifiers.is_open
            || modifiers.is_abstract
            || (modifiers.is_override && !modifiers.is_final && info.is_extensible())
    }

    /// Checks every member the class or interface `class` declares against what it
    /// overrides, reporting `E4046`.
    pub(super) fn check_overrides(&mut self, class: &ClassDecl, id: &NominalId) {
        let Some(info) = self.classes.get(id).cloned() else {
            return;
        };
        let interface = info.is_interface();
        let declared: Vec<(String, Span, prism_ast::Modifiers, bool, bool)> = class
            .members
            .iter()
            .filter_map(|member| match member {
                ClassMember::Function(function) => Some((
                    self.declared_function_key(id, &function.function)
                        .unwrap_or_else(|| function_key(&function.function.name)),
                    function.function.span,
                    function.modifiers,
                    // A data class's generated `equals`, `hashCode` and `toString` have glue
                    // for a body (D2 of `data-enum-sealed`).
                    function.function.body.is_some() || function.generated.is_some(),
                    function.generated.is_some(),
                )),
                ClassMember::Property(property) => Some((
                    property.name.clone(),
                    property.name_span,
                    property.modifiers,
                    if interface {
                        property.getter.is_some()
                    } else {
                        !property.modifiers.is_abstract
                    },
                    false,
                )),
                _ => None,
            })
            .chain(
                class
                    .constructor
                    .iter()
                    .flat_map(|constructor| &constructor.params)
                    .filter(|parameter| parameter.property.is_some())
                    .map(|parameter| {
                        (
                            parameter.param.name.clone(),
                            parameter.span,
                            parameter.modifiers,
                            true,
                            false,
                        )
                    }),
            )
            .collect();
        for (key, span, modifiers, has_body, generated) in declared {
            // Only the declaration the class's table keeps: a duplicate was reported.
            let Some(member) = info.members.get(&key).cloned() else {
                continue;
            };
            let name = member_name(&key).to_string();
            if modifiers.is_abstract && has_body {
                self.override_error(
                    format!("the abstract member '{}' has a body", name),
                    Some("remove 'abstract', or the body".to_string()),
                    span,
                );
            }
            if !has_body
                && !interface
                && !modifiers.is_abstract
                && matches!(member, Member::Function(_))
            {
                self.override_error(
                    format!(
                        "the member function '{}' has no body: only an abstract member has none",
                        name
                    ),
                    Some(format!(
                        "give it a body, or declare it 'abstract fun {}'",
                        name
                    )),
                    span,
                );
            }
            if modifiers.is_abstract && !interface && !info.is_abstract {
                self.override_error(
                    format!(
                        "'{}' is abstract, and the class '{}' is not: only an abstract class or an interface has abstract members",
                        name, class.name
                    ),
                    Some(format!("declare it 'abstract class {}'", class.name)),
                    span,
                );
            }
            if member.visibility() == Visibility::Private
                && (modifiers.is_open || modifiers.is_abstract)
            {
                self.override_error(
                    format!("the private member '{}' cannot be open or abstract: nothing outside the class sees it", name),
                    None,
                    span,
                );
            }
            if interface && member.visibility() == Visibility::Protected {
                self.invalid_interface_member(
                    format!("the member '{}' of an interface cannot be protected", name),
                    span,
                );
            }
            if interface && member.visibility() == Visibility::Private && !has_body {
                self.invalid_interface_member(
                    format!("the private member '{}' of an interface needs a body", name),
                    span,
                );
            }
            let any_member = ANY_MEMBER_NAMES.iter().find(|(any, parameters)| {
                key == function_key(any)
                    && matches!(&member, Member::Function(function)
                        if matches!(function.extension.symbol.ty(),
                            Type::Fn { params, .. } if params.len() == *parameters))
            });
            let overridden = self.overridden(id, &key);
            // A data class does not generate a member its superclass declares final: its
            // glue calls the superclass's (D3 of `data-enum-sealed`).
            if generated {
                if let Some((owner, overridden_member)) = &overridden {
                    if !self.is_overridable(owner, overridden_member) {
                        self.inherit_final_data_member(id, &key);
                        continue;
                    }
                }
            }
            match (modifiers.is_override, overridden, any_member) {
                (false, None, Some(_)) => self.override_error(
                    format!("'{}' hides a member of 'Any'", name),
                    Some(format!("mark it 'override fun {}'", name)),
                    span,
                ),
                (false, Some((owner, _)), _) => self.override_error(
                    format!("'{}' hides the member '{}' of '{}'", name, name, owner.name),
                    Some(format!(
                        "mark it 'override {} {}'",
                        if matches!(member, Member::Function(_)) {
                            "fun"
                        } else {
                            "val"
                        },
                        name
                    )),
                    span,
                ),
                // The member it overrides is declared by a supertype whose file is not imported
                // here: its declaration is not read (`type-system`, E4014).
                (true, None, None) if self.unimported_declarer(id, &key).is_some() => {
                    let owner = self.unimported_declarer(id, &key).expect("checked above");
                    self.errors.push(TypeError::MemberOfUnimportedType {
                        type_name: owner.name,
                        module: owner.module,
                        span,
                    });
                }
                (true, None, None) => self.override_error(
                    match self.inherited_overload_texts(id, &name) {
                        texts if texts.is_empty() => format!(
                            "'{}' overrides nothing: no supertype of '{}' declares it",
                            name, class.name
                        ),
                        texts => format!(
                            "'{}' overrides nothing: no member '{}' that '{}' inherits has its parameter types; the inherited ones are {}",
                            name,
                            name,
                            class.name,
                            texts.join(" and ")
                        ),
                    },
                    Some(
                        "remove 'override', or check the member's name and parameters".to_string(),
                    ),
                    span,
                ),
                (true, None, Some(_)) => {
                    self.check_any_override(&member, &key, span);
                }
                (true, Some((owner, overridden)), _) => {
                    // The overridden member's types as `id` sees them: its supertype's
                    // arguments substituted (D6 of `generic-classes`).
                    let arguments = self
                        .types
                        .supertype_arguments(id, &owner)
                        .map(|arguments| arguments.as_ref().clone())
                        .unwrap_or_default();
                    self.check_override_of(&member, &owner, &overridden, &arguments, &name, span);
                }
                (false, None, None) => {}
            }
        }
    }

    fn invalid_interface_member(&mut self, message: String, span: Span) {
        self.errors.push(TypeError::InvalidClassDeclaration {
            message,
            help: None,
            span,
        });
    }

    /// Checks an override of one of `Any`'s members: its signature is the member's.
    fn check_any_override(&mut self, member: &Member, key: &str, span: Span) {
        let Member::Function(function) = member else {
            return;
        };
        let (expected_parameters, expected_result) = match key {
            "equals()" => (vec![Type::Any.nullable()], Type::Bool),
            "hashCode()" => (Vec::new(), Type::Int),
            _ => (Vec::new(), Type::String),
        };
        let Type::Fn { params, ret, .. } = function.extension.symbol.ty() else {
            return;
        };
        if params != expected_parameters
            || !(*ret == Type::Error || ret.is_assignable_in(&expected_result, &self.types))
        {
            let shown: Vec<String> = expected_parameters
                .iter()
                .map(ToString::to_string)
                .collect();
            self.override_error(
                format!(
                    "'{}' overrides the member of 'Any' declared '{}({}): {}'",
                    member_name(key),
                    member_name(key),
                    shown.join(", "),
                    expected_result
                ),
                None,
                span,
            );
        }
    }

    /// Checks the override `member` of the member `overridden` of `owner` (D5).
    fn check_override_of(
        &mut self,
        member: &Member,
        owner: &NominalId,
        overridden: &Member,
        arguments: &[Type],
        name: &str,
        span: Span,
    ) {
        if !self.is_overridable(owner, overridden) {
            self.override_error(
                format!(
                    "'{}' of '{}' is final, so it cannot be overridden",
                    name, owner.name
                ),
                Some(format!("declare it 'open' in '{}'", owner.name)),
                span,
            );
            return;
        }
        if rank(member.visibility()) < rank(overridden.visibility()) {
            self.override_error(
                format!(
                    "'{}' is {}, which is narrower than the {} member it overrides in '{}'",
                    name,
                    member.visibility(),
                    overridden.visibility(),
                    owner.name
                ),
                Some(format!("make it {}", overridden.visibility())),
                span,
            );
        }
        // An interface with type parameters is rejected where it is declared until
        // `generic-classes` (`E4044`): its overrides are not checked against it.
        if self.rejected_generic_interfaces.contains(owner) {
            return;
        }
        match (member, overridden) {
            (Member::Function(function), Member::Function(base)) => {
                let (
                    Type::Fn { params, ret, .. },
                    Type::Fn {
                        params: base_params,
                        ret: base_ret,
                        ..
                    },
                ) = (
                    self.written_views
                        .get(&function.extension.path(name))
                        .cloned()
                        .unwrap_or_else(|| function.extension.symbol.ty()),
                    self.written_views
                        .get(&base.extension.path(name))
                        .cloned()
                        .unwrap_or_else(|| base.extension.symbol.ty())
                        .substitute(arguments),
                )
                else {
                    return;
                };
                if params != base_params {
                    let shown = |types: &[Type]| {
                        types
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    self.override_error(
                        format!(
                            "'{}' takes ({}), and the member it overrides in '{}' takes ({})",
                            name,
                            shown(&params),
                            owner.name,
                            shown(&base_params)
                        ),
                        None,
                        span,
                    );
                }
                self.check_override_result(&ret, &base_ret, name, owner, span);
            }
            (Member::Property(property), Member::Property(base)) => {
                self.ensure_property_inferred(owner, name, span);
                let base_declared_ty = self
                    .class_property(owner, name)
                    .and_then(|prop| prop.ty.clone())
                    .or_else(|| base.ty.clone());
                if base_declared_ty.is_none()
                    && !self.classes.get(owner).is_some_and(|info| info.own)
                {
                    self.report_unwritten_member(owner, name, span);
                    return;
                }
                if base.is_var && !property.is_var {
                    self.override_error(
                        format!(
                            "a 'val' cannot override a 'var': '{}' of '{}' is assigned through it",
                            name, owner.name
                        ),
                        Some(format!("declare it 'override var {}'", name)),
                        span,
                    );
                } else if base.is_var
                    && property.is_var
                    && rank(property.setter_visibility) < rank(base.setter_visibility)
                    && (rank(property.visibility) >= rank(base.visibility)
                        || property.setter_visibility != property.visibility)
                {
                    self.override_error(
                        format!(
                            "the setter of '{}' is {}, which is narrower than the {} setter it overrides in '{}'",
                            name, property.setter_visibility, base.setter_visibility, owner.name
                        ),
                        Some(format!("make the setter at least {}", base.setter_visibility)),
                        span,
                    );
                }
                // A property declared with a type parameter is a word in its accessors' form;
                // an override that stores another form waits for its thunks (D9 of
                // `generic-classes`).
                if let (Some(declared), Some(ty)) = (&base_declared_ty, &property.ty) {
                    if super::generic_members::is_word_position(declared)
                        && !super::generic_members::is_word_position(ty)
                        && !ty.is_word()
                        && *ty != Type::Error
                    {
                        self.override_error(
                            format!(
                                "'{}' overrides a property of a type parameter of '{}' with the type '{}', which is not supported yet",
                                name, owner.name, ty
                            ),
                            Some(format!(
                                "a property of a type parameter is not overridden at a concrete type yet: give '{owner}' the value through its constructor instead of overriding '{name}', or read it through an open function of '{owner}' ('open fun {getter}(): T = {name}') and override that with 'override fun {getter}(): {ty}'",
                                owner = owner.name,
                                name = name,
                                getter = getter_name(name),
                                ty = ty
                            )),
                            span,
                        );
                        return;
                    }
                }
                let base_ty = base_declared_ty.as_ref().map(|ty| ty.substitute(arguments));
                if let (Some(ty), Some(base_ty)) = (&property.ty, &base_ty) {
                    if base.is_var {
                        if ty != base_ty {
                            self.override_error(
                                format!(
                                    "the 'var' '{}' has the type '{}', and the one it overrides in '{}' has '{}'",
                                    name, ty, owner.name, base_ty
                                ),
                                None,
                                span,
                            );
                        }
                    } else {
                        let (ty, base_ty) = (ty.clone(), base_ty.clone());
                        self.check_override_result(&ty, &base_ty, name, owner, span);
                    }
                }
            }
            _ => self.override_error(
                format!(
                    "'{}' overrides a {} with a {}",
                    name,
                    if matches!(overridden, Member::Function(_)) {
                        "function"
                    } else {
                        "property"
                    },
                    if matches!(member, Member::Function(_)) {
                        "function"
                    } else {
                        "property"
                    }
                ),
                None,
                span,
            ),
        }
    }

    /// Checks that an override's result `found` is the overridden member's `expected` or a
    /// type with the same form that is assignable to it: a class or interface for a class or
    /// interface. A covariant result of another form waits for conventions (D11).
    fn check_override_result(
        &mut self,
        found: &Type,
        expected: &Type,
        name: &str,
        owner: &NominalId,
        span: Span,
    ) {
        // An interface with type parameters is rejected where it is declared until
        // `generic-classes` (`E4044`): nothing more is reported for its overrides.
        if found == expected
            || *found == Type::Error
            || *expected == Type::Error
            || self.rejected_generic_interfaces.contains(owner)
        {
            return;
        }
        let payload = |ty: &Type| match ty {
            Type::Nullable(inner) => inner.as_ref().clone(),
            other => other.clone(),
        };
        let same_form = (payload(found).is_object_type()
            && (payload(expected).is_object_type() || payload(expected) == Type::Any))
            || matches!(found, Type::Nothing);
        if !found.is_assignable_in(expected, &self.types) || !same_form {
            self.override_error(
                format!(
                    "'{}' returns '{}', which is not a '{}' as the member it overrides in '{}' returns",
                    name, found, expected, owner.name
                ),
                Some(format!("return a '{}'", expected)),
                span,
            );
        }
    }

    // --- `super` (D5).

    /// The type whose declaration implements the member keyed `key` in the supertype `owner`
    /// that a `super` call names: `owner`, or the supertype of it that gives the body `owner`
    /// inherits, which may be a more specific interface than the one member lookup finds
    /// first. A `super` call does not dispatch, so it must name the implementation itself.
    pub(super) fn super_implementer(&self, owner: &NominalId, key: &str) -> NominalId {
        match self.types.implementation(owner, key) {
            Implementation::Declared(implementer) => implementer,
            _ => owner.clone(),
        }
    }

    /// Makes the call `id`, a `super` call, the direct call of the member it resolved to.
    pub(super) fn make_direct(&mut self, id: prism_typed_tree::ExpressionId) {
        if let prism_typed_tree::ExpressionKind::Call(call) =
            &mut self.builder.body_mut().expressions[id].kind
        {
            if let prism_typed_tree::Callee::Dispatched(dispatch) = &call.callee {
                call.callee = prism_typed_tree::Callee::Function(dispatch.member.clone());
            }
        }
    }

    /// Makes the call `id` of a member of `Any` through `super`, where no supertype overrides
    /// the member, a call of its inherited body, which does not dispatch (D15): `Any.toString`
    /// would reach the object's own override again.
    pub(super) fn redirect_to_any_default(
        &mut self,
        id: prism_typed_tree::ExpressionId,
        member: &str,
    ) {
        let Some(default) = prism_typed_tree::hierarchy::any_default(&function_key(member)) else {
            return;
        };
        if let prism_typed_tree::ExpressionKind::Call(call) =
            &mut self.builder.body_mut().expressions[id].kind
        {
            if let prism_typed_tree::Callee::Function(path) = &mut call.callee {
                if path.module == default.module
                    && path.receiver == Some(Type::Any)
                    && path.name == member
                {
                    *path = default;
                }
            }
        }
    }

    /// The supertype a `super` or `super<T>` in the body of the class `id` names for the
    /// member `name`: the superclass or the one interface that implements it, or `T`. Reports
    /// `E4046` for a `super<T>` that names no direct supertype, an ambiguous `super`, and a
    /// member left abstract there.
    pub(super) fn super_target(
        &mut self,
        id: &NominalId,
        qualifier: Option<&(String, Span)>,
        name: &str,
        span: Span,
    ) -> Option<NominalId> {
        let info = self.classes.get(id)?.clone();
        let direct: Vec<NominalId> = info
            .superclass
            .iter()
            .cloned()
            .chain(info.interfaces.iter().cloned())
            .collect();
        let implemented = |checker: &Self, owner: &NominalId| -> Option<bool> {
            if !checker.has_object_member(owner, name)
                && !ANY_MEMBERS.contains(&function_key(name).as_str())
            {
                return None;
            }
            // An overloaded name: one of its functions implemented, the call choosing among
            // them (D3 of `class-constructors-and-overloads`).
            if checker.overloaded_member_names.contains(name) {
                let set = checker.member_functions(owner, name);
                if !set.is_empty() {
                    return Some(set.iter().any(|(_, key)| {
                        matches!(
                            checker.types.implementation(owner, key),
                            Implementation::Declared(_) | Implementation::Any
                        )
                    }));
                }
            }
            // The key the member has: a function's, else a property's.
            let function = function_key(name);
            let declared = |key: &str| !checker.declaring_types(owner, key).is_empty();
            let key = if declared(&function) || ANY_MEMBERS.contains(&function.as_str()) {
                function
            } else {
                name.to_string()
            };
            Some(matches!(
                checker.types.implementation(owner, &key),
                Implementation::Declared(_) | Implementation::Any
            ))
        };
        let target = match qualifier {
            Some((written, written_span)) => {
                let found = direct.iter().find(|owner| owner.name == *written).cloned();
                match found {
                    Some(owner) => owner,
                    None => {
                        self.override_error(
                            format!(
                                "'super<{}>' names no supertype that '{}' lists",
                                written, id.name
                            ),
                            Some(format!(
                                "name one of {}",
                                direct
                                    .iter()
                                    .map(|owner| format!("'{}'", owner.name))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )),
                            *written_span,
                        );
                        return None;
                    }
                }
            }
            None => {
                let mut candidates: Vec<NominalId> = Vec::new();
                for owner in &direct {
                    let is_class = self
                        .classes
                        .get(owner)
                        .is_some_and(|owner_info| !owner_info.is_interface());
                    // An interface implements a member of `Any` only by declaring it: the
                    // inherited body of `Any` is the superclass's to give.
                    if !is_class
                        && ANY_MEMBERS.contains(&function_key(name).as_str())
                        && !matches!(
                            self.types.implementation(owner, &function_key(name)),
                            Implementation::Declared(_)
                        )
                    {
                        continue;
                    }
                    match implemented(self, owner) {
                        Some(true) => candidates.push(owner.clone()),
                        Some(false) if is_class => candidates.push(owner.clone()),
                        _ => {}
                    }
                }
                // `Any`'s members, through a class without a superclass.
                if candidates.is_empty() && ANY_MEMBERS.contains(&function_key(name).as_str()) {
                    return None;
                }
                match candidates.len() {
                    0 => direct.first().cloned()?,
                    1 => candidates.remove(0),
                    _ => {
                        self.override_error(
                            format!(
                                "'super.{}' is ambiguous: {} each implement it",
                                name,
                                candidates
                                    .iter()
                                    .map(|owner| format!("'{}'", owner.name))
                                    .collect::<Vec<_>>()
                                    .join(" and ")
                            ),
                            Some(format!(
                                "name the one to call: {}",
                                candidates
                                    .iter()
                                    .map(|owner| format!("'super<{}>.{}'", owner.name, name))
                                    .collect::<Vec<_>>()
                                    .join(" or ")
                            )),
                            span,
                        );
                        return None;
                    }
                }
            }
        };
        if implemented(self, &target) == Some(false) {
            self.override_error(
                format!(
                    "'super.{}' calls an abstract member: '{}' of '{}' has no body",
                    name, name, target.name
                ),
                None,
                span,
            );
            return None;
        }
        Some(target)
    }
}

/// Kotlin's name for the getter of the property `name`: `getValue` for `value`.
fn getter_name(name: &str) -> String {
    let mut characters = name.chars();
    match characters.next() {
        Some(first) => format!("get{}{}", first.to_uppercase(), characters.as_str()),
        None => "get".to_string(),
    }
}
