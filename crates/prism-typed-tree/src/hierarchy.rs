//! Hierarchies of classes and interfaces (D2, D8 and D10 of `interfaces-and-inheritance`).
//!
//! A class's record ([`ClassHierarchy`]) holds its superclass, the interfaces it lists and the
//! members it declares that a table can hold; an interface's ([`InterfaceDef`]) its
//! super-interfaces and members. Both come from a declaration of the file or from an ABI entry,
//! so every query here is a function of what any file that mentions the type already has.
//!
//! The subtype relation walks the records, and so do the tables: [`TypeTable::class_table`]
//! is the one function that orders a class's table, which the type checker, the code of a
//! dispatched call and the code that lays the table out all read, so that two units never
//! disagree about a position (D10).

use crate::types::{NominalId, Type, TypeParameter, TypeTable};
use std::collections::BTreeSet;

/// The suffix of a member function's key: `area()`. A property's getter is keyed by its name,
/// its setter by its name and `#set`.
pub const FUNCTION_KEY_SUFFIX: &str = "()";

/// The three members of `Any` every class table starts with (D15), at positions 0, 1 and 2.
pub const ANY_MEMBERS: [&str; 3] = ["equals()", "hashCode()", "toString()"];

/// The module of `Any`'s members and of their inherited bodies (D15).
pub const ANY_MEMBER_MODULE: &str = "prism/core/primitives";

/// The extension of [`ANY_MEMBER_MODULE`] that is the inherited body of the member of `Any`
/// keyed `key`, which never dispatches: what positions 0 to 2 of a class that does not
/// override the member hold, and what `super` reaches at the root (D15).
pub fn any_default(key: &str) -> Option<crate::DeclarationPath> {
    let name = match key {
        "equals()" => "identityEquals",
        "hashCode()" => "identityHashCode",
        "toString()" => "defaultToString",
        _ => return None,
    };
    Some(crate::DeclarationPath::extension(
        ANY_MEMBER_MODULE,
        crate::Type::Any,
        name,
    ))
}

/// A member a class or an interface declares, as its tables see it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TableMember {
    /// `area()` for a function, `name` for a getter, `name#set` for a setter (D10).
    pub key: String,
    /// Whether the declaration gives it a body: it implements the member.
    pub has_body: bool,
    /// Whether a subclass may override it: `open`, `abstract`, an `override` not marked
    /// `final` in an open or abstract class, or any member of an interface.
    pub is_open: bool,
    /// Whether it is marked `override`.
    pub is_override: bool,
    /// A member function's parameter types as its declaration writes them, in the declaring
    /// type's own type parameters; empty for a property. An override is matched to what it
    /// overrides by them (D2 and D4 of `class-constructors-and-overloads`).
    pub parameters: crate::Signature,
    /// The parameter types its key carries when its name is overloaded where it is introduced
    /// (`add(Int, E)`), in the introducing type's terms; `None` for a key that is the name
    /// alone. A member's symbol carries them too.
    pub signature: Option<crate::Signature>,
}

impl TableMember {
    /// The member's name in symbols: its key without its parameter list (`area`, `name`,
    /// `name#set`).
    pub fn symbol(&self) -> &str {
        member_symbol(&self.key)
    }

    /// Whether it is a member function.
    pub fn is_function(&self) -> bool {
        self.key.ends_with(')')
    }
}

/// The name in symbols of the member keyed `key`: a function's key without its parameter list,
/// whose types a signature carries.
pub fn member_symbol(key: &str) -> &str {
    if let Some(stripped) = key.strip_suffix(FUNCTION_KEY_SUFFIX) {
        return stripped;
    }
    match key.find('(') {
        Some(open) if key.ends_with(')') => &key[..open],
        _ => key,
    }
}

/// The member part of the name of a thunk of the member keyed `key`: its symbol name, with
/// the parameter types a key of an overload carries (`add(Int, E)#as(Line)`).
pub fn thunk_member_name(key: &str) -> &str {
    key.strip_suffix(FUNCTION_KEY_SUFFIX).unwrap_or(key)
}

/// The member functions named `name` among `members`, sorted by key: `name#set` and
/// `name(...)` follow `name`, and `(` sorts before every character a longer name can go on
/// with, so the functions of `name` are contiguous.
fn functions_named<'a>(members: &'a [TableMember], name: &str) -> &'a [TableMember] {
    let is_function = |key: &str| {
        key.len() > name.len() && key.starts_with(name) && key.as_bytes()[name.len()] == b'('
    };
    let mut start = members.partition_point(|member| member.key.as_str() < name);
    while start < members.len()
        && members[start].key.starts_with(name)
        && !is_function(&members[start].key)
    {
        start += 1;
    }
    let end = start
        + members[start..]
            .iter()
            .take_while(|member| is_function(&member.key))
            .count();
    &members[start..end]
}

/// The name of the member function keyed `key`, `None` for a property's key.
pub fn function_name(key: &str) -> Option<&str> {
    key.ends_with(')').then(|| member_symbol(key))
}

/// The key of the member function `name` whose key carries `signature`, or the name alone.
pub fn function_key_of(name: &str, signature: Option<&crate::Signature>) -> String {
    match signature {
        Some(signature) => format!("{}{}", name, signature.text(|ty| ty.to_string())),
        None => format!("{}{}", name, FUNCTION_KEY_SUFFIX),
    }
}

/// Where a class sits in its hierarchy.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClassHierarchy {
    /// The superclass, `None` for a class whose only supertype class is `Any`.
    pub superclass: Option<NominalId>,
    /// The interfaces the class lists, in written order.
    pub interfaces: Vec<NominalId>,
    /// The type arguments the superclass is given, in the class's own type parameters (D6 of
    /// `generic-classes`); empty for a superclass without type parameters.
    pub superclass_arguments: Vec<Type>,
    /// The type arguments each interface of [`Self::interfaces`] is given, in the same order.
    pub interface_arguments: Vec<Vec<Type>>,
    /// The members this class joins in two forms (D9 of `generic-classes`): each key with the
    /// interface that introduces it in the other form, whose tables this class and its
    /// subclasses fill with the thunk `<class>.<member>#as(<interface>)`.
    pub thunks: Vec<(String, NominalId)>,
    pub is_open: bool,
    pub is_abstract: bool,
    /// The members the class declares that are not private, sorted by key.
    pub members: Vec<TableMember>,
}

/// An interface's record.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InterfaceDef {
    pub parameters: Vec<TypeParameter>,
    /// The super-interfaces it lists, in written order.
    pub supertypes: Vec<NominalId>,
    /// The type arguments each of [`Self::supertypes`] is given, in the interface's own type
    /// parameters (D6 of `generic-classes`).
    pub supertype_arguments: Vec<Vec<Type>>,
    /// Whether it is a `fun interface`.
    pub is_fun: bool,
    /// Whether another file declares it.
    pub imported: bool,
    /// The members it declares that are not private, sorted by key.
    pub members: Vec<TableMember>,
    /// Whether the file knows the interface by name alone, as a field no code of the file
    /// reads holds it ([`crate::ClassDef::opaque`]): its values are words, compared, hashed,
    /// dropped and traced through their objects' descriptors. The entry another import gives
    /// replaces the record.
    pub opaque: bool,
}

impl InterfaceDef {
    /// The record of another file's interface known by name alone ([`Self::opaque`]).
    pub fn opaque() -> Self {
        InterfaceDef {
            imported: true,
            opaque: true,
            ..Default::default()
        }
    }
}

/// One position of a class table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Position {
    pub key: String,
    /// The type whose declaration of the member gives its convention (D11): the class or
    /// interface that introduced it, `None` for the members of `Any`.
    pub introducer: Option<NominalId>,
    /// The type whose declaration fills the position, `None` while it is abstract.
    pub implementation: Implementation,
}

/// What implements a member in a class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Implementation {
    /// The member declared by this class or interface.
    Declared(NominalId),
    /// The inherited body of a member of `Any` (D15).
    Any,
    /// No body: the member is abstract.
    Abstract,
    /// Bodies from several interfaces, none of which overrides the others (`E4047`).
    Ambiguous(Vec<NominalId>),
}

impl Implementation {
    /// The declaring type, when one declaration implements the member.
    pub fn declared(&self) -> Option<&NominalId> {
        match self {
            Implementation::Declared(id) => Some(id),
            _ => None,
        }
    }
}

/// What a [`TypeTable`] has computed from its hierarchy records: the class tables, by class,
/// and the supertype map, by pair of a class or interface and an ancestor (D6 of
/// `generic-classes`). A cache, which compares equal to any other and clones empty, so that it
/// changes nothing a table is compared or copied for.
#[derive(Default)]
pub struct TableCache(std::sync::Mutex<CachedTables>);

/// The contents of a [`TableCache`].
#[derive(Default)]
struct CachedTables {
    tables: std::collections::HashMap<NominalId, std::sync::Arc<Vec<Position>>>,
    supertype_arguments:
        std::collections::HashMap<(NominalId, NominalId), Option<std::sync::Arc<Vec<Type>>>>,
}

impl TableCache {
    fn get(&self, id: &NominalId) -> Option<std::sync::Arc<Vec<Position>>> {
        self.lock().tables.get(id).cloned()
    }

    fn insert(&self, id: NominalId, table: std::sync::Arc<Vec<Position>>) {
        self.lock().tables.insert(id, table);
    }

    #[allow(clippy::type_complexity)]
    fn supertype_arguments(
        &self,
        pair: &(NominalId, NominalId),
    ) -> Option<Option<std::sync::Arc<Vec<Type>>>> {
        self.lock().supertype_arguments.get(pair).cloned()
    }

    fn insert_supertype_arguments(
        &self,
        pair: (NominalId, NominalId),
        arguments: Option<std::sync::Arc<Vec<Type>>>,
    ) {
        self.lock().supertype_arguments.insert(pair, arguments);
    }

    pub(crate) fn clear(&self) {
        let mut cached = self.lock();
        cached.tables.clear();
        cached.supertype_arguments.clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, CachedTables> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Clone for TableCache {
    fn clone(&self) -> Self {
        TableCache::default()
    }
}

impl PartialEq for TableCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for TableCache {}

impl std::fmt::Debug for TableCache {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("TableCache")
    }
}

/// The subtype relation between classes and interfaces, as the type checker asks it.
pub trait Hierarchy {
    /// Whether the class or interface `sub` is `sup` or a subtype of it.
    fn is_nominal_subtype(&self, sub: &NominalId, sup: &NominalId) -> bool;
    /// The nearest class both `a` and `b` are subclasses of, itself included, if any.
    fn common_superclass(&self, a: &NominalId, b: &NominalId) -> Option<NominalId>;
    /// The type arguments `sub` gives its supertype `sup`, in `sub`'s own type parameters (D6
    /// of `generic-classes`); `None` when unknown.
    fn supertype_arguments_of(&self, _sub: &NominalId, _sup: &NominalId) -> Option<Vec<Type>> {
        None
    }
    /// The variance of each type parameter of the class or interface `id`; empty when unknown,
    /// every parameter then invariant.
    fn variances_of(&self, _id: &NominalId) -> Vec<prism_ast::Variance> {
        Vec::new()
    }
}

/// The relation of a context that knows no hierarchy: every class is only itself.
pub struct NoHierarchy;

impl Hierarchy for NoHierarchy {
    fn is_nominal_subtype(&self, sub: &NominalId, sup: &NominalId) -> bool {
        sub == sup
    }
    fn common_superclass(&self, a: &NominalId, b: &NominalId) -> Option<NominalId> {
        (a == b).then(|| a.clone())
    }
}

impl Hierarchy for TypeTable {
    fn is_nominal_subtype(&self, sub: &NominalId, sup: &NominalId) -> bool {
        if sub == sup {
            return true;
        }
        if self.is_interface(sup) {
            return self.implemented_interfaces(sub).contains(sup);
        }
        self.superclass_chain(sub)
            .iter()
            .any(|ancestor| ancestor == sup)
    }

    fn common_superclass(&self, a: &NominalId, b: &NominalId) -> Option<NominalId> {
        let above_b = self.superclass_chain(b);
        self.superclass_chain(a)
            .into_iter()
            .find(|ancestor| above_b.contains(ancestor))
    }

    fn supertype_arguments_of(&self, sub: &NominalId, sup: &NominalId) -> Option<Vec<Type>> {
        self.supertype_arguments(sub, sup)
            .map(|arguments| arguments.as_ref().clone())
    }

    fn variances_of(&self, id: &NominalId) -> Vec<prism_ast::Variance> {
        self.parameter_variances(id)
    }
}

impl TypeTable {
    /// The type parameters of the class or interface `id` (D6 of `generic-classes`): a class's
    /// are its contents', an interface's its record's.
    pub fn nominal_parameters(&self, id: &NominalId) -> &[TypeParameter] {
        match self.interfaces.get(id) {
            Some(interface) => &interface.parameters,
            None => self.parameters(id),
        }
    }

    /// The direct supertypes of the class or interface `id`, each with the type arguments it is
    /// given, in `id`'s own type parameters: the superclass first, then the interfaces in
    /// written order.
    pub fn direct_supertypes(&self, id: &NominalId) -> Vec<(NominalId, Vec<Type>)> {
        if let Some(interface) = self.interfaces.get(id) {
            return interface
                .supertypes
                .iter()
                .enumerate()
                .map(|(index, supertype)| {
                    let arguments = interface
                        .supertype_arguments
                        .get(index)
                        .cloned()
                        .unwrap_or_default();
                    (supertype.clone(), arguments)
                })
                .collect();
        }
        let Some(hierarchy) = self.class_hierarchy(id) else {
            return Vec::new();
        };
        let mut supertypes = Vec::with_capacity(hierarchy.interfaces.len() + 1);
        if let Some(superclass) = &hierarchy.superclass {
            supertypes.push((superclass.clone(), hierarchy.superclass_arguments.clone()));
        }
        for (index, interface) in hierarchy.interfaces.iter().enumerate() {
            let arguments = hierarchy
                .interface_arguments
                .get(index)
                .cloned()
                .unwrap_or_default();
            supertypes.push((interface.clone(), arguments));
        }
        supertypes
    }

    /// The supertype map (D6 of `generic-classes`): the type arguments the class or interface
    /// `id` gives its ancestor `ancestor`, in `id`'s own type parameters (`Y<B, A>`'s for
    /// `class X<A, B> : Y<B, A>`). `id`'s own parameters for `id` itself; `None` when
    /// `ancestor` is no supertype of `id`. Memoized per pair beside the class tables and built
    /// from the parents' answers, so a chain of depth `d` costs `d` substitutions once per pair.
    /// Where a type reaches one interface through two paths, the first path in declaration
    /// order answers (the type checker reports two different lists, `E4045`).
    pub fn supertype_arguments(
        &self,
        id: &NominalId,
        ancestor: &NominalId,
    ) -> Option<std::sync::Arc<Vec<Type>>> {
        self.supertype_arguments_within(id, ancestor, 0)
    }

    fn supertype_arguments_within(
        &self,
        id: &NominalId,
        ancestor: &NominalId,
        depth: usize,
    ) -> Option<std::sync::Arc<Vec<Type>>> {
        if id == ancestor {
            return Some(std::sync::Arc::new(
                self.nominal_parameters(id)
                    .iter()
                    .map(TypeParameter::as_type)
                    .collect(),
            ));
        }
        let pair = (id.clone(), ancestor.clone());
        if let Some(cached) = self.class_tables.supertype_arguments(&pair) {
            return cached;
        }
        // A cycle, which the type checker reports, ends the walk.
        if depth > 1024 {
            return None;
        }
        let mut found = None;
        for (supertype, arguments) in self.direct_supertypes(id) {
            if let Some(through) = self.supertype_arguments_within(&supertype, ancestor, depth + 1)
            {
                found = Some(std::sync::Arc::new(
                    through
                        .iter()
                        .map(|argument| argument.substitute(&arguments))
                        .collect(),
                ));
                break;
            }
        }
        self.class_tables
            .insert_supertype_arguments(pair, found.clone());
        found
    }

    /// The variance of each type parameter of the class or interface `id`.
    pub fn parameter_variances(&self, id: &NominalId) -> Vec<prism_ast::Variance> {
        self.nominal_parameters(id)
            .iter()
            .map(|parameter| parameter.variance)
            .collect()
    }

    /// Sets the type parameters of the class or interface `id`, once their bounds are lowered.
    pub fn set_nominal_parameters(&mut self, id: &NominalId, parameters: Vec<TypeParameter>) {
        if let Some(interface) = self.interfaces.get_mut(id) {
            interface.parameters = parameters;
        } else {
            self.set_struct_parameters(id, parameters);
        }
        self.class_tables.clear();
    }

    /// Records the interface `id`, unless the table records it already from its own file.
    pub fn insert_interface(&mut self, id: NominalId, interface: InterfaceDef) {
        match self.interfaces.get(&id) {
            Some(existing) if !existing.opaque && (!existing.imported || interface.imported) => {}
            _ => {
                self.interfaces.insert(id, interface);
                self.class_tables.clear();
            }
        }
    }

    /// Replaces the record of the interface `id`.
    pub fn replace_interface(&mut self, id: NominalId, interface: InterfaceDef) {
        self.interfaces.insert(id, interface);
        self.class_tables.clear();
    }

    /// The record of the interface `id`.
    pub fn interface(&self, id: &NominalId) -> Option<&InterfaceDef> {
        self.interfaces.get(id)
    }

    /// Whether `id` is an interface.
    pub fn is_interface(&self, id: &NominalId) -> bool {
        self.interfaces.contains_key(id)
    }

    /// The interfaces the table records, in [`NominalId`] order.
    pub fn interface_ids(&self) -> impl Iterator<Item = &NominalId> {
        self.interfaces.keys()
    }

    /// Sets where the class `id` sits in its hierarchy.
    pub fn set_class_hierarchy(&mut self, id: &NominalId, hierarchy: ClassHierarchy) {
        if let Some(class) = self.classes.get_mut(id) {
            class.hierarchy = hierarchy;
        }
        self.class_tables.clear();
    }

    /// The hierarchy record of the class `id`.
    pub fn class_hierarchy(&self, id: &NominalId) -> Option<&ClassHierarchy> {
        self.class(id).map(|class| &class.hierarchy)
    }

    /// The superclass of the class `id`.
    pub fn superclass(&self, id: &NominalId) -> Option<&NominalId> {
        self.class_hierarchy(id)?.superclass.as_ref()
    }

    /// The class `id` and its superclasses, nearest first. A cycle, which the type checker
    /// reports, ends the walk.
    pub fn superclass_chain(&self, id: &NominalId) -> Vec<NominalId> {
        let mut chain = vec![id.clone()];
        // The classes met, for a test of a cycle in constant time: a chain of depth `d` is
        // walked in `d` steps, not `d^2 / 2` comparisons.
        let mut seen: std::collections::HashSet<&NominalId> = std::collections::HashSet::new();
        seen.insert(id);
        let mut current = id;
        while let Some(superclass) = self.superclass(current) {
            if !seen.insert(superclass) {
                break;
            }
            chain.push(superclass.clone());
            current = superclass;
        }
        chain
    }

    /// Whether the class `id` is `/prism/core/exceptions::Throwable` or any subclass of it
    /// (`exceptions-surface`, D1 and D2). Walks superclasses without allocating.
    pub fn is_throwable_class(&self, id: &NominalId) -> bool {
        let mut current = id;
        for _ in 0..1024 {
            if current.module == "prism/core/exceptions" && current.name == "Throwable" {
                return true;
            }
            let Some(superclass) = self.superclass(current) else {
                return false;
            };
            current = superclass;
        }
        false
    }

    /// Whether `ty` is a non-null subtype of `/prism/core/exceptions::Throwable`: either a class
    /// whose superclass chain reaches `Throwable`, or a type parameter whose upper bound chain
    /// reaches such a class (`exceptions-surface`, D2).
    pub fn is_throwable_type(&self, ty: &Type) -> bool {
        match ty {
            Type::Class { id, .. } => self.is_throwable_class(id),
            Type::Parameter(param) => param
                .upper_bound
                .as_deref()
                .is_some_and(|bound| self.is_throwable_type(bound)),
            _ => false,
        }
    }

    /// Whether the class `id` is declared by another file than the one the table is of.
    pub fn is_imported_class(&self, id: &NominalId) -> bool {
        self.class(id).is_some_and(|class| class.imported)
    }

    /// The nearest superclass of the class `id` that another file declares, when every class
    /// between them is this file's (D13): the class whose contents' size this file's code
    /// cannot know, so that the own parts below it are reached from a base cell the linker
    /// fills. `None` for a class whose ancestors are all this file's, and for another file's
    /// class.
    pub fn foreign_base(&self, id: &NominalId) -> Option<NominalId> {
        if self.is_imported_class(id) {
            return None;
        }
        let mut current = id.clone();
        let mut steps = 0;
        while let Some(superclass) = self.superclass(&current) {
            if self.is_imported_class(superclass) {
                return Some(superclass.clone());
            }
            steps += 1;
            if steps > 1024 {
                return None;
            }
            current = superclass.clone();
        }
        None
    }

    /// The depth of the class `id`: 0 for a class without a superclass.
    pub fn class_depth(&self, id: &NominalId) -> usize {
        self.superclass_chain(id).len() - 1
    }

    /// Every interface the class or interface `id` implements or extends, inherited ones
    /// included, `id` excluded. A cycle ends the walk.
    pub fn implemented_interfaces(&self, id: &NominalId) -> BTreeSet<NominalId> {
        let mut found = BTreeSet::new();
        let mut pending: Vec<NominalId> = Vec::new();
        if self.is_interface(id) {
            pending.extend(self.interfaces[id].supertypes.iter().cloned());
        } else {
            for class in self.superclass_chain(id) {
                if let Some(hierarchy) = self.class_hierarchy(&class) {
                    pending.extend(hierarchy.interfaces.iter().cloned());
                }
            }
        }
        while let Some(interface) = pending.pop() {
            if interface == *id || !found.insert(interface.clone()) {
                continue;
            }
            if let Some(record) = self.interfaces.get(&interface) {
                pending.extend(record.supertypes.iter().cloned());
            }
        }
        found
    }

    /// The members of the interface `id` and of its super-interfaces, each key once, sorted
    /// by key: the interface's table (D10). Each comes with the interfaces that declare it.
    pub fn interface_table(&self, id: &NominalId) -> Vec<String> {
        let mut keys = BTreeSet::new();
        let mut interfaces = self.implemented_interfaces(id);
        interfaces.insert(id.clone());
        for interface in &interfaces {
            if let Some(record) = self.interfaces.get(interface) {
                keys.extend(record.members.iter().map(|member| member.key.clone()));
            }
        }
        keys.into_iter().collect()
    }

    /// The member functions named `name` that the type `id` itself declares, from its record.
    pub fn declared_functions(&self, id: &NominalId, name: &str) -> &[TableMember] {
        let members = match self.interfaces.get(id) {
            Some(interface) => &interface.members,
            None => match self.class_hierarchy(id) {
                Some(hierarchy) => &hierarchy.members,
                None => return &[],
            },
        };
        functions_named(members, name)
    }

    /// The ancestors of the class or interface `id`: its superclasses, nearest first, then the
    /// interfaces it implements.
    pub fn ancestors(&self, id: &NominalId) -> Vec<NominalId> {
        self.ancestor_references(id).into_iter().cloned().collect()
    }

    /// [`Self::ancestors`], borrowed from the records: one walk of the chain, a set guarding a
    /// cycle, linear in the ancestors and copying no name.
    pub fn ancestor_references<'a>(&'a self, id: &'a NominalId) -> Vec<&'a NominalId> {
        let mut seen: std::collections::HashSet<&NominalId> = std::collections::HashSet::new();
        seen.insert(id);
        let mut ancestors: Vec<&NominalId> = Vec::new();
        let mut pending: Vec<&NominalId> = Vec::new();
        match self.interfaces.get(id) {
            Some(interface) => pending.extend(interface.supertypes.iter()),
            None => {
                let mut current = self.class_hierarchy(id);
                while let Some(hierarchy) = current {
                    pending.extend(hierarchy.interfaces.iter());
                    let Some(superclass) = hierarchy.superclass.as_ref() else {
                        break;
                    };
                    if !seen.insert(superclass) {
                        break;
                    }
                    ancestors.push(superclass);
                    current = self.class_hierarchy(superclass);
                }
            }
        }
        let mut interfaces: BTreeSet<&NominalId> = BTreeSet::new();
        while let Some(interface) = pending.pop() {
            if interface == id || !interfaces.insert(interface) {
                continue;
            }
            if let Some(record) = self.interfaces.get(interface) {
                pending.extend(record.supertypes.iter());
            }
        }
        ancestors.extend(interfaces);
        ancestors
    }

    /// Gives the members `members` of the class or interface `id`, as its declaration lists
    /// them, their keys (D2 of `class-constructors-and-overloads`), its ancestors' records
    /// holding theirs already: a member function with the parameter types of an inherited one
    /// takes its key, so an override (or a member that should be one) shares its position; an
    /// override of a name inherited under one key takes that key; any other member function
    /// is keyed by its name alone unless `id` sees several member functions of its name, in
    /// which case its key carries its parameter types. Sorted by key on return. Each member
    /// costs a lookup of its name in each ancestor's record, and a substitution of the
    /// inherited parameter types only for a name some ancestor declares.
    pub fn assign_member_keys(&self, id: &NominalId, members: &mut [TableMember]) {
        if !members.iter().any(TableMember::is_function) {
            members.sort_by(|a, b| a.key.cmp(&b.key));
            return;
        }
        let ancestors = self.ancestor_references(id);
        let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for member in members.iter() {
            if let Some(name) = function_name(&member.key) {
                *counts.entry(name.to_string()).or_default() += 1;
            }
        }
        // The ancestors' member functions of the names `id` declares, by name: a search of each
        // ancestor's record per name, which allocates nothing.
        let mut by_name: std::collections::HashMap<&str, Vec<(&NominalId, &TableMember)>> =
            std::collections::HashMap::new();
        // Each ancestor's record looked up once.
        let records: Vec<(&NominalId, &[TableMember])> = ancestors
            .iter()
            .copied()
            .filter_map(|ancestor| {
                let members: &[TableMember] = match self.interfaces.get(ancestor) {
                    Some(interface) => &interface.members,
                    None => &self.class_hierarchy(ancestor)?.members,
                };
                (!members.is_empty()).then_some((ancestor, members))
            })
            .collect();
        for name in counts.keys() {
            let mut found = Vec::new();
            for (ancestor, members) in &records {
                for function in functions_named(members, name) {
                    found.push((*ancestor, function));
                }
            }
            if !found.is_empty() {
                by_name.insert(name.as_str(), found);
            }
        }
        for member in members.iter_mut() {
            let Some(name) = function_name(&member.key).map(str::to_string) else {
                continue;
            };
            // The inherited member functions of the name.
            let inherited: &[(&NominalId, &TableMember)] =
                by_name.get(name.as_str()).map_or(&[], Vec::as_slice);
            let one_key = inherited
                .first()
                .filter(|(_, first)| inherited.iter().all(|(_, other)| other.key == first.key));
            let found = match one_key {
                Some((_, function)) if member.is_override => {
                    Some((function.key.clone(), function.signature.clone()))
                }
                _ => inherited
                    .iter()
                    .find(|(ancestor, function)| {
                        self.inherited_parameters(id, ancestor, function)
                            == member.parameters.parameters
                    })
                    .map(|(_, function)| (function.key.clone(), function.signature.clone())),
            };
            let (key, signature) = match found {
                Some(found) => found,
                None if member.is_override || (inherited.is_empty() && counts[&name] < 2) => {
                    (function_key_of(&name, None), None)
                }
                None => {
                    let signature = member.parameters.clone();
                    (function_key_of(&name, Some(&signature)), Some(signature))
                }
            };
            member.key = key;
            member.signature = signature;
        }
        members.sort_by(|a, b| a.key.cmp(&b.key));
    }

    /// The parameter types of `function`, a member function of `ancestor`, in the terms of its
    /// subtype `id`.
    pub fn inherited_parameters(
        &self,
        id: &NominalId,
        ancestor: &NominalId,
        function: &TableMember,
    ) -> Vec<Type> {
        match self.supertype_arguments(id, ancestor) {
            Some(arguments) if !arguments.is_empty() => function
                .parameters
                .parameters
                .iter()
                .map(|ty| ty.substitute(&arguments))
                .collect(),
            _ => function.parameters.parameters.clone(),
        }
    }

    /// Gives every record of the table its members' keys ([`Self::assign_member_keys`]),
    /// each after its supertypes: what an importer does once the records of its imports are
    /// in, so that a record made from an ABI entry has the keys its own file gave it.
    ///
    /// The records of a shared base (D26 of `kotlin-collections`) were given theirs when it
    /// was frozen ([`TypeTable::frozen`]), and their supertypes are among them, so they are
    /// skipped: a file pays for the records it adds.
    pub fn assign_all_member_keys(&mut self) {
        let shared = |table: &TypeTable, id: &NominalId| {
            table.classes.is_in_base(id) || table.interfaces.is_in_base(id)
        };
        let mut ids: Vec<NominalId> = self
            .classes
            .keys()
            .filter(|id| !shared(self, id))
            .cloned()
            .collect();
        ids.extend(
            self.interfaces
                .keys()
                .filter(|id| !shared(self, id))
                .cloned(),
        );
        let mut done = std::collections::HashSet::new();
        for id in &ids {
            self.assign_keys_after_supertypes(id, &mut done);
        }
    }

    /// Gives the record of `id` its keys after those of its supertypes, each record once.
    pub fn assign_keys_after_supertypes(
        &mut self,
        id: &NominalId,
        done: &mut std::collections::HashSet<NominalId>,
    ) {
        // A shared base's record has its keys (D26 of `kotlin-collections`).
        if self.classes.is_in_base(id) || self.interfaces.is_in_base(id) || !done.insert(id.clone())
        {
            return;
        }
        let supertypes: Vec<NominalId> = match self.interfaces.get(id) {
            Some(interface) => interface.supertypes.clone(),
            None => match self.class_hierarchy(id) {
                Some(hierarchy) => hierarchy
                    .superclass
                    .iter()
                    .chain(hierarchy.interfaces.iter())
                    .cloned()
                    .collect(),
                None => return,
            },
        };
        for supertype in &supertypes {
            self.assign_keys_after_supertypes(supertype, done);
        }
        let mut members = match self.interfaces.get(id) {
            Some(interface) => interface.members.clone(),
            None => self
                .class_hierarchy(id)
                .map(|h| h.members.clone())
                .unwrap_or_default(),
        };
        let before = members.clone();
        self.assign_member_keys(id, &mut members);
        if members == before {
            return;
        }
        if let Some(interface) = self.interfaces.get_mut(id) {
            interface.members = members;
        } else if let Some(class) = self.classes.get_mut(id) {
            class.hierarchy.members = members;
        }
        self.class_tables.clear();
    }

    /// The member keyed `key` that the type `id` itself declares.
    fn declared_member(&self, id: &NominalId, key: &str) -> Option<&TableMember> {
        let members = match self.interfaces.get(id) {
            Some(interface) => &interface.members,
            None => &self.class_hierarchy(id)?.members,
        };
        members
            .binary_search_by(|member| member.key.as_str().cmp(key))
            .ok()
            .map(|index| &members[index])
    }

    /// What implements the member keyed `key` in the class or interface `id`: the nearest
    /// declaration with a body in its superclass chain, `id` first; else the one body the
    /// interfaces it implements give, a body that overrides another counting alone; else the
    /// inherited body of a member of `Any`.
    /// Whether an object that a value of the class `id` refers to may override `equals`
    /// (D15): its class or a superclass does, or a subclass, which may be another file's, may.
    /// A class known by name alone may (its descriptor answers).
    pub fn may_override_equals(&self, id: &NominalId) -> bool {
        let Some(class) = self.class(id) else {
            return false;
        };
        let hierarchy = &class.hierarchy;
        class.opaque
            || hierarchy.is_open
            || hierarchy.is_abstract
            || matches!(
                self.implementation(id, ANY_MEMBERS[0]),
                Implementation::Declared(_)
            )
    }

    pub fn implementation(&self, id: &NominalId, key: &str) -> Implementation {
        let chain = if self.is_interface(id) {
            vec![id.clone()]
        } else {
            self.superclass_chain(id)
        };
        for class in &chain {
            if let Some(member) = self.declared_member(class, key) {
                if member.has_body {
                    return Implementation::Declared(class.clone());
                }
                // An abstract redeclaration in a class hides what lies above it.
                if !self.is_interface(class) {
                    return Implementation::Abstract;
                }
            }
        }
        let interfaces = self.implemented_interfaces(id);
        let bodies: Vec<&NominalId> = interfaces
            .iter()
            .filter(|interface| {
                self.declared_member(interface, key)
                    .is_some_and(|member| member.has_body)
            })
            .collect();
        // A body that a sub-interface overrides, with or without one of its own, no longer
        // counts.
        let declaring: Vec<&NominalId> = interfaces
            .iter()
            .chain(std::iter::once(id).filter(|id| self.is_interface(id)))
            .filter(|interface| self.declared_member(interface, key).is_some())
            .collect();
        let most_specific: Vec<NominalId> = bodies
            .into_iter()
            .filter(|body| {
                !declaring.iter().any(|other| {
                    other != body && self.implemented_interfaces(other).contains(*body)
                })
            })
            .cloned()
            .collect();
        match most_specific.len() {
            0 if ANY_MEMBERS.contains(&key) => Implementation::Any,
            0 => Implementation::Abstract,
            1 => Implementation::Declared(most_specific[0].clone()),
            _ => Implementation::Ambiguous(most_specific),
        }
    }

    /// The table of the class `id` (D10): the members of `Any` at 0 to 2, then the positions
    /// of its superclass's table, then the members the class introduces, sorted by key. A
    /// class introduces the open and abstract members it declares that override nothing with
    /// a position, and, when it is open or abstract, the members of its interfaces that have
    /// none. Each position names what fills it in this class.
    pub fn class_table(&self, id: &NominalId) -> Vec<Position> {
        self.shared_class_table(id).as_ref().clone()
    }

    /// [`Self::class_table`], computed once per class from its superclass's: the inherited
    /// positions keep the superclass's implementation unless the class declares the member or
    /// the superclass's is not a class's body, so that a chain of depth `d` costs its `d^2 / 2`
    /// positions and no walk of the chain per position.
    fn shared_class_table(&self, id: &NominalId) -> std::sync::Arc<Vec<Position>> {
        if let Some(table) = self.class_tables.get(id) {
            return table;
        }
        let chain = self.superclass_chain(id);
        let parent = chain.get(1).cloned();
        // A cycle, which the type checker reports, or a class without a record: the full walk.
        let acyclic = self
            .superclass(chain.last().expect("the chain holds the class"))
            .is_none();
        let table = match (&parent, acyclic, self.class_hierarchy(id)) {
            (Some(parent), true, Some(hierarchy)) => {
                let inherited = self.shared_class_table(parent);
                let mut positions: Vec<Position> = Vec::with_capacity(inherited.len() + 4);
                let mut positioned: std::collections::HashSet<String> =
                    std::collections::HashSet::with_capacity(inherited.len());
                for position in inherited.iter() {
                    positioned.insert(position.key.clone());
                    let implementation = match self.declared_member(id, &position.key) {
                        Some(member) if member.has_body => Implementation::Declared(id.clone()),
                        Some(_) => Implementation::Abstract,
                        None => match &position.implementation {
                            Implementation::Declared(owner) if !self.is_interface(owner) => {
                                position.implementation.clone()
                            }
                            _ => self.implementation(id, &position.key),
                        },
                    };
                    positions.push(Position {
                        key: position.key.clone(),
                        introducer: position.introducer.clone(),
                        implementation,
                    });
                }
                let introduced = self.introduced_keys(id, hierarchy, &positioned);
                for (key, introducer) in introduced {
                    positions.push(Position {
                        implementation: self.implementation(id, &key),
                        key,
                        introducer,
                    });
                }
                positions
            }
            _ => self.walked_class_table(id),
        };
        let table = std::sync::Arc::new(table);
        self.class_tables.insert(id.clone(), table.clone());
        table
    }

    /// The members the class `id` introduces into its table, sorted by key, each with its
    /// introducer: the open members it declares that override nothing with a position, and,
    /// when it is open or abstract, the members of its interfaces that have none.
    fn introduced_keys(
        &self,
        class: &NominalId,
        hierarchy: &ClassHierarchy,
        positioned: &std::collections::HashSet<String>,
    ) -> Vec<(String, Option<NominalId>)> {
        let mut introduced: Vec<(String, Option<NominalId>)> = Vec::new();
        let mut introducing: std::collections::HashSet<String> = std::collections::HashSet::new();
        for member in &hierarchy.members {
            if !member.is_open || positioned.contains(&member.key) {
                continue;
            }
            // An override of an interface's member is introduced by that interface, whose
            // declaration gives the convention.
            let introducer = if member.is_override {
                hierarchy
                    .interfaces
                    .iter()
                    .flat_map(|interface| {
                        let mut all = self.implemented_interfaces(interface);
                        all.insert(interface.clone());
                        all
                    })
                    .find(|interface| self.declared_member(interface, &member.key).is_some())
                    .unwrap_or_else(|| class.clone())
            } else {
                class.clone()
            };
            introducing.insert(member.key.clone());
            introduced.push((member.key.clone(), Some(introducer)));
        }
        if hierarchy.is_open || hierarchy.is_abstract {
            for interface in &hierarchy.interfaces {
                let mut all = self.implemented_interfaces(interface);
                all.insert(interface.clone());
                for key in self.interface_table(interface) {
                    if positioned.contains(&key) || !introducing.insert(key.clone()) {
                        continue;
                    }
                    let introducer = all
                        .iter()
                        .find(|candidate| self.declared_member(candidate, &key).is_some())
                        .cloned();
                    introduced.push((key, introducer));
                }
            }
        }
        introduced.sort_by(|a, b| a.0.cmp(&b.0));
        introduced
    }

    /// [`Self::class_table`] by a walk of the whole chain: for a root class, and for a chain
    /// that a cycle ends.
    fn walked_class_table(&self, id: &NominalId) -> Vec<Position> {
        let mut keys: Vec<(String, Option<NominalId>)> = Vec::new();
        // The keys with a position so far, for a constant-time test per member.
        let mut positioned: std::collections::HashSet<String> = std::collections::HashSet::new();
        for class in self.superclass_chain(id).iter().rev() {
            let Some(hierarchy) = self.class_hierarchy(class) else {
                continue;
            };
            if keys.is_empty() {
                keys.extend(ANY_MEMBERS.iter().map(|key| (key.to_string(), None)));
                positioned.extend(ANY_MEMBERS.iter().map(|key| key.to_string()));
            }
            let mut introduced: Vec<(String, Option<NominalId>)> = Vec::new();
            let mut introducing: std::collections::HashSet<String> =
                std::collections::HashSet::new();
            for member in &hierarchy.members {
                if !member.is_open || positioned.contains(&member.key) {
                    continue;
                }
                // An override of an interface's member is introduced by that interface,
                // whose declaration gives the convention.
                let introducer = if member.is_override {
                    hierarchy
                        .interfaces
                        .iter()
                        .flat_map(|interface| {
                            let mut all = self.implemented_interfaces(interface);
                            all.insert(interface.clone());
                            all
                        })
                        .find(|interface| self.declared_member(interface, &member.key).is_some())
                        .unwrap_or_else(|| class.clone())
                } else {
                    class.clone()
                };
                introducing.insert(member.key.clone());
                introduced.push((member.key.clone(), Some(introducer)));
            }
            if hierarchy.is_open || hierarchy.is_abstract {
                for interface in &hierarchy.interfaces {
                    let mut all = self.implemented_interfaces(interface);
                    all.insert(interface.clone());
                    for key in self.interface_table(interface) {
                        if positioned.contains(&key) || !introducing.insert(key.clone()) {
                            continue;
                        }
                        let introducer = all
                            .iter()
                            .find(|candidate| self.declared_member(candidate, &key).is_some())
                            .cloned();
                        introduced.push((key, introducer));
                    }
                }
            }
            introduced.sort_by(|a, b| a.0.cmp(&b.0));
            positioned.extend(introduced.iter().map(|(key, _)| key.clone()));
            keys.extend(introduced);
        }
        if keys.is_empty() {
            keys.extend(ANY_MEMBERS.iter().map(|key| (key.to_string(), None)));
        }
        keys.into_iter()
            .map(|(key, introducer)| Position {
                implementation: self.implementation(id, &key),
                key,
                introducer,
            })
            .collect()
    }

    /// The position of the member keyed `key` in the table of the class `id`.
    pub fn class_position(&self, id: &NominalId, key: &str) -> Option<usize> {
        self.class_table(id)
            .iter()
            .position(|position| position.key == key)
    }

    /// The position of the member keyed `key` in the table of the interface `id`.
    pub fn interface_position(&self, id: &NominalId, key: &str) -> Option<usize> {
        self.interface_table(id)
            .iter()
            .position(|known| known == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ParameterOwner, TypeDef};
    use crate::ClassDef;

    fn parameter(index: u32, name: &str) -> TypeParameter {
        TypeParameter {
            index,
            name: name.to_string(),
            owner: ParameterOwner::Class,
            is_word: true,
            ..Default::default()
        }
    }

    fn class(table: &mut TypeTable, name: &str, parameters: Vec<TypeParameter>) -> NominalId {
        let id = NominalId::new("main", name);
        table.insert_definition(
            id.clone(),
            TypeDef::Struct {
                parameters,
                fields: Vec::new(),
            },
        );
        table.insert_class(id.clone(), ClassDef::default());
        id
    }

    /// The supertype map (D6 of `generic-classes`): `class X<A, B> : Y<B, A>` and
    /// `open class Y<C, D> : Z<D?>` give `Z` the argument `A?` in `X`'s parameters.
    #[test]
    fn a_two_level_map_with_permuted_parameters() {
        let mut table = TypeTable::new();
        let z = class(&mut table, "Z", vec![parameter(0, "E")]);
        let y = class(&mut table, "Y", vec![parameter(0, "C"), parameter(1, "D")]);
        let x = class(&mut table, "X", vec![parameter(0, "A"), parameter(1, "B")]);
        table.set_class_hierarchy(
            &y,
            ClassHierarchy {
                superclass: Some(z.clone()),
                superclass_arguments: vec![parameter(1, "D").as_type().nullable()],
                is_open: true,
                ..Default::default()
            },
        );
        table.set_class_hierarchy(
            &x,
            ClassHierarchy {
                superclass: Some(y.clone()),
                superclass_arguments: vec![
                    parameter(1, "B").as_type(),
                    parameter(0, "A").as_type(),
                ],
                ..Default::default()
            },
        );
        let to_y = table.supertype_arguments(&x, &y).expect("Y is a supertype");
        assert_eq!(
            to_y.as_ref(),
            &vec![parameter(1, "B").as_type(), parameter(0, "A").as_type()]
        );
        let to_z = table.supertype_arguments(&x, &z).expect("Z is a supertype");
        assert_eq!(to_z.as_ref(), &vec![parameter(0, "A").as_type().nullable()]);
        // Memoized, and the same answer again.
        assert_eq!(table.supertype_arguments(&x, &z), Some(to_z));
        assert_eq!(table.supertype_arguments(&z, &x), None);
        // A record write empties the cache.
        table.set_class_hierarchy(&x, ClassHierarchy::default());
        assert_eq!(table.supertype_arguments(&x, &z), None);
    }
}
