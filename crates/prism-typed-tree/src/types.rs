//! The semantic type representation shared by the type checker and the typed tree.
//!
//! The rules over these types (lowering from annotations and ABIs, assignability, joins) live in
//! the type checker; this module holds only the representation and its rendering.

use crate::layered::{LayeredBTreeMap, LayeredBTreeSet};
use prism_ast::TypeMarker;
use std::collections::HashMap;
use std::fmt;

/// Module path of the compiler's built-in nominal types (such as `Range`).
pub const BUILTIN_MODULE: &str = "<builtin>";

/// The library's member files whose exported names, Kotlin's twelve collection interfaces, are
/// in scope in every workspace file without an import (D-021, the user's decision of
/// 2026-11-16). `prism_library::NAME_MODULES` lists the same files, which `library_tests.rs`
/// checks. A typed tree's dump leaves their types out of its imported types, as it leaves out
/// the compiler's own.
pub const BUILT_IN_NAME_MODULES: &[&str] = &[
    "prism/collections/iterator",
    "prism/collections/iterable",
    "prism/collections/collection",
    "prism/collections/list",
    "prism/collections/set",
    "prism/collections/maps",
];

/// Canonical identity of a struct or enum: its defining module (the root-relative file path
/// without extension, such as `a/lib`) and its name. Two nominal types are equal exactly when
/// their identities are equal.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NominalId {
    pub module: String,
    pub name: String,
}

impl NominalId {
    pub fn new(module: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            module: module.into(),
            name: name.into(),
        }
    }

    /// The built-in `Range` type produced by `a..b`.
    pub fn builtin_range() -> Self {
        Self::new(BUILTIN_MODULE, "Range")
    }

    /// Kotlin's `List` interface of `/prism/collections/list`, the type of a vararg parameter
    /// and of an enum class's `entries` (D11 and D12 of `kotlin-collections`).
    pub fn list_interface() -> Self {
        Self::new(LIST_MODULE, "List")
    }

    /// Kotlin's `Comparable` interface of `/prism/core/comparable` (D17 of `kotlin-collections`).
    pub fn comparable() -> Self {
        Self::new(COMPARABLE_MODULE, "Comparable")
    }

    /// Whether this nominal id names `/prism/core/comparable::Comparable`.
    pub fn is_comparable(&self) -> bool {
        self.module == COMPARABLE_MODULE && self.name == "Comparable"
    }

    /// `/prism/core/k_property::KProperty` (D4 of `property-delegation`).
    pub fn k_property_interface() -> NominalId {
        NominalId::new(KPROPERTY_MODULE, "KProperty")
    }

    /// Whether this nominal id names `/prism/core/k_property::KProperty`.
    pub fn is_k_property(&self) -> bool {
        self.module == KPROPERTY_MODULE && self.name == "KProperty"
    }
}

/// The member file that declares `List` and `MutableList` (D-021).
pub const LIST_MODULE: &str = "prism/collections/list";

/// The library file that declares `Comparable<in T>` (D17 of `kotlin-collections`).
pub const COMPARABLE_MODULE: &str = "prism/core/comparable";

/// The library file that declares `KProperty<out V>` (D4 of `property-delegation`).
pub const KPROPERTY_MODULE: &str = "prism/core/k_property";

impl Type {
    /// Whether this type is one of the built-in scalars or `String` that implement
    /// `/prism/core/comparable::Comparable<Self>` (D17 of `kotlin-collections`).
    pub fn is_comparable_builtin(&self) -> bool {
        matches!(
            self,
            Type::Byte
                | Type::Short
                | Type::Int
                | Type::Long
                | Type::Float
                | Type::Double
                | Type::Bool
                | Type::Char
                | Type::String
        )
    }

    /// `List<element>`, Kotlin's read-only list interface (D11 of `kotlin-collections`).
    pub fn list_of(element: Type) -> Type {
        Type::Interface {
            id: NominalId::list_interface(),
            arguments: vec![element],
        }
    }

    /// The element type of a `List<E>` of the interface, if this is one.
    pub fn list_element(&self) -> Option<&Type> {
        match self {
            Type::Interface { id, arguments } if *id == NominalId::list_interface() => {
                arguments.first()
            }
            _ => None,
        }
    }

    /// `KProperty<*>` (D4 of `property-delegation`): the type of the static property descriptor
    /// passed as the `property` argument of `getValue` and `setValue`.
    pub fn k_property_star() -> Type {
        Type::Interface {
            id: NominalId::k_property_interface(),
            arguments: vec![TypeParameter::star().as_type()],
        }
    }
}

/// A type parameter of a generic function, struct, enum, class or interface: its position in its
/// declaration's list, its name, the kind of declaration that owns it and its bound. A type only
/// ever mentions the parameters of one declaration, so the index identifies the parameter; the
/// name is for rendering.
///
/// Two type parameters are the same parameter when their index, name and owner are: what the
/// declaration says of it (its marker, variance, bound and whether it is a word) is the same
/// wherever the parameter occurs, and a bound that mentions the parameter itself
/// (`T : Comparable<T>`) holds a copy of it without that bound.
#[derive(Debug, Clone, Default)]
pub struct TypeParameter {
    pub index: u32,
    pub name: String,
    /// The marker bounding a function's type parameter (`Copy` or `Clone`).
    pub bound: Option<TypeMarker>,
    /// What declares the parameter (D11 of `generic-classes`): a class's or an interface's is a
    /// word in the bodies compiled once, a function's is instantiated.
    pub owner: ParameterOwner,
    /// `out` or `in`, on a class's or an interface's parameter (D8 of `generic-classes`).
    pub variance: prism_ast::Variance,
    /// The type bounding the parameter (`T : Entity`, `T : Comparable<T>`): a class, an
    /// interface, `Any` or `Any?` (D6 of `generic-classes`). Never set with [`Self::bound`].
    pub upper_bound: Option<Box<Type>>,
    /// Whether every argument of the parameter has a word form, so that it may be given to a
    /// class or interface: a class's or an interface's always; a function's when it is bounded
    /// by a type or its signature gives it to a class or interface (D4 of `generic-classes`).
    pub is_word: bool,
}

impl PartialEq for TypeParameter {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index && self.owner == other.owner && self.name == other.name
    }
}

impl Eq for TypeParameter {}

impl std::hash::Hash for TypeParameter {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.index.hash(state);
        self.name.hash(state);
        self.owner.hash(state);
    }
}

/// The kind of declaration a type parameter belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ParameterOwner {
    /// A function's, a struct's or an enum's: instantiated per list of arguments.
    #[default]
    Function,
    /// A class's or an interface's: erased, a word in the bodies compiled once (D2 of
    /// `generic-classes`).
    Class,
    /// A star projection, `*`, as a type argument of a class or an interface (D8 of
    /// `generic-classes`): an unknown argument, read as its parameter's bound and written as
    /// `Nothing`, a word wherever it stands.
    Star,
}

impl TypeParameter {
    /// The parameter as a type, [`Type::Parameter`].
    pub fn as_type(&self) -> Type {
        Type::Parameter(self.clone())
    }

    /// Whether it is a class's or an interface's type parameter.
    pub fn is_class_parameter(&self) -> bool {
        self.owner == ParameterOwner::Class
    }

    /// The star projection `*` (D8 of `generic-classes`).
    pub fn star() -> TypeParameter {
        TypeParameter {
            index: 0,
            name: "*".to_string(),
            owner: ParameterOwner::Star,
            is_word: true,
            ..TypeParameter::default()
        }
    }

    /// Whether it is the star projection `*`.
    pub fn is_star(&self) -> bool {
        self.owner == ParameterOwner::Star
    }

    /// The upper bound a value of the parameter may be used as: its bound, or `Any?`.
    pub fn bound_type(&self) -> Type {
        match &self.upper_bound {
            Some(bound) => (**bound).clone(),
            None => Type::Nullable(Box::new(Type::Any)),
        }
    }

    /// Renders a declaration's type parameter list as written (`<T, U : Copy>`), or nothing for
    /// a declaration without type parameters.
    pub fn render_list(parameters: &[TypeParameter]) -> String {
        if parameters.is_empty() {
            return String::new();
        }
        let rendered: Vec<String> = parameters.iter().map(TypeParameter::to_string).collect();
        format!("<{}>", rendered.join(", "))
    }
}

impl fmt::Display for TypeParameter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(keyword) = self.variance.keyword() {
            write!(f, "{} ", keyword)?;
        }
        match (self.bound, &self.upper_bound) {
            (Some(bound), _) => write!(f, "{} : {}", self.name, bound.as_str()),
            (None, Some(bound)) => write!(f, "{} : {}", self.name, bound.qualified()),
            (None, None) => write!(f, "{}", self.name),
        }
    }
}

/// The definition behind a [`NominalId`], kept in a [`TypeTable`]. Field and payload types are
/// the declared ones, which mention the declaration's own type `parameters`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeDef {
    /// Struct fields as `(name, is_var, type)`.
    Struct {
        parameters: Vec<TypeParameter>,
        fields: Vec<(String, bool, Type)>,
    },
    /// Enum variants as `(name, payload types)`.
    Enum {
        parameters: Vec<TypeParameter>,
        variants: Vec<(String, Vec<Type>)>,
    },
}

impl TypeDef {
    /// The declaration's type parameters.
    pub fn parameters(&self) -> &[TypeParameter] {
        match self {
            TypeDef::Struct { parameters, .. } | TypeDef::Enum { parameters, .. } => parameters,
        }
    }
}

/// What makes the struct definition of an id the contents of a class (D2 of `classes`): the
/// struct, never written in source, that an object of the class holds. Its fields are the
/// class's stored properties in storage order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClassDef {
    /// For each stored property, whether it is stored in checked form (D13 of `classes`): its
    /// field is then the nullable of its declared type, `null` until it is initialized.
    pub checked: Vec<bool>,
    /// For each stored property, whether it is annotated `@Weak` (`weak-references` D2): its
    /// field stores a nullable weak cell pointer, skipped by tracing and cycle reports.
    pub weak: Vec<bool>,
    /// Whether another file declares the class. Its contents then list only the stored
    /// properties its ABI entry gives, in the entry's order: their positions are not the
    /// object's, which no other file's code knows (D18 of `classes`).
    pub imported: bool,
    /// Where the class sits in its hierarchy (D2 of `interfaces-and-inheritance`).
    pub hierarchy: crate::hierarchy::ClassHierarchy,
    /// What a data class adds (D2 of `data-enum-sealed`); `None` for any other class.
    pub data: Option<DataClassDef>,
    /// Whether the file knows the class by name alone: another file's class that only a field
    /// no code of this file reads holds (a private field of an imported struct, or a field of a
    /// type it knows for layout alone), whose entry its import's ABI does not carry. Its values
    /// are words; nothing is known of its members or its hierarchy, so its objects may
    /// override `equals`, which their descriptors answer.
    pub opaque: bool,
    /// The key of the member function annotated `@IterationList` (`state-objects` D11), which
    /// gives the `ArrayList` a `for` loop over an object of the class walks: its descriptor
    /// names the member's slot. `None` for every other class.
    pub iteration_list: Option<String>,
    /// For each stored property of a class declared in this file, whether its declared type
    /// before class/interface lowering is a nullable class or interface (excluding checked
    /// non-null properties, synthetic delegate/capture fields, and val-only data classes), for
    /// D3/D4 of `cycle-reports`. Empty when no property qualifies.
    pub weak_candidates: Vec<bool>,
}

impl ClassDef {
    /// The record of another file's class known by name alone ([`Self::opaque`]).
    pub fn opaque() -> Self {
        ClassDef {
            imported: true,
            opaque: true,
            ..Default::default()
        }
    }
}

/// The record of a data class (D2 and D5 of `data-enum-sealed`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DataClassDef {
    /// Its simple name, which its text starts with.
    pub name: String,
    /// Its primary constructor's properties, in order: the names of their fields in the
    /// class's contents. Empty for another file's data class, whose unit has its glue.
    pub properties: Vec<String>,
    /// Whether every one of them is a `val`: `===` is then rejected on it, and a composable
    /// compares it by `==` (D5 and D8).
    pub only_val_properties: bool,
    /// Which of `equals`, `hashCode` and `toString` its unit generates as glue of its layout:
    /// bits 0, 1 and 2.
    pub glue: u8,
    /// Which of them a superclass declares `final`, by the same bits: the glue calls the
    /// superclass's member (D3).
    pub inherited: u8,
}

impl DataClassDef {
    /// The bit of [`Self::glue`] of `equals`, `hashCode` and `toString`.
    pub const EQUALS: u8 = 1;
    pub const HASH_CODE: u8 = 2;
    pub const TO_STRING: u8 = 4;
}

/// The marker of a struct or enum and its marker parameters: the indices of the type parameters
/// that occur in its field or payload types, which condition the marker (D6 of `generics`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NominalMarker {
    pub marker: Option<TypeMarker>,
    pub parameters: Vec<u32>,
}

/// Every struct and enum known to one file (D4 of `mir-lowering`): its own declarations, those its
/// direct imports export, the types an imported signature mentions, and the built-in `Range`.
///
/// A type may have a marker without a definition: a type that reached the file through an
/// imported signature, from a module the file does not import, has a known marker but unknown
/// fields. The first definition and the first marker recorded for an id are kept.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TypeTable {
    definitions: LayeredBTreeMap<NominalId, TypeDef>,
    markers: LayeredBTreeMap<NominalId, NominalMarker>,
    /// The position of each field of a struct, or variant of an enum, by name (the first of a
    /// repeated name), so that a member is found in constant time however many there are.
    member_indices: LayeredBTreeMap<NominalId, HashMap<String, usize>>,
    /// The structs and enums with an `equals` operator, which `==` calls wherever their values
    /// are compared (D6 of `operator-conventions`), from their declarations and ABI records.
    equality_operators: LayeredBTreeSet<NominalId>,
    /// The structs and enums with a drop hook, which their drop glue calls first, and with a
    /// clone hook, which their clone glue calls (D10 of `drop-and-clone-hooks`), from their
    /// declarations and ABI records.
    drop_hooks: LayeredBTreeSet<NominalId>,
    clone_hooks: LayeredBTreeSet<NominalId>,
    /// The structs annotated `@Keeper` (D6 of `compose-library-in-prism`), from their
    /// declarations and ABI records: their values returned by a call hold the borrows of the
    /// call's arguments (D12 of `composable-arguments-outlive`).
    keepers: LayeredBTreeSet<NominalId>,
    /// The index of each struct's field annotated `@Embedded` (D7 of `library-state`), from its
    /// declaration and ABI records: a borrow of the struct converts to a borrow of that field,
    /// and lookups that miss on the struct continue on the field's type. Only the type checker
    /// reads it.
    embedded: LayeredBTreeMap<NominalId, usize>,
    /// The classes (D2 of `classes`): each has a struct definition under its id, its contents,
    /// and its record here.
    pub(crate) classes: LayeredBTreeMap<NominalId, ClassDef>,
    /// The interfaces (D2 of `interfaces-and-inheritance`): a type without contents, whose
    /// record is all the table knows of it.
    pub(crate) interfaces: LayeredBTreeMap<NominalId, crate::hierarchy::InterfaceDef>,
    /// The class tables computed so far, each from its superclass's (D10 of
    /// `interfaces-and-inheritance`); emptied whenever a hierarchy record changes.
    pub(crate) class_tables: crate::hierarchy::TableCache,
    /// The enum classes (D9 of `data-enum-sealed`): each has an enum definition under its id,
    /// whose variants are its entries, and its record here.
    enum_classes: LayeredBTreeMap<NominalId, EnumClassDef>,
}

/// The record of an enum class (D9 of `data-enum-sealed`): what its static table needs beside
/// the names of its entries, which its enum definition lists in order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EnumClassDef {
    /// Its name qualified by its file's package and its enclosing classes, as Kotlin's
    /// messages print it (`probe.Plain`): the prefix of the text each entry's hash is the hash
    /// of, and of `valueOf`'s error.
    pub qualified_name: String,
}

/// The position of each member of `definition` by name, the first of a repeated name.
fn member_indices(definition: &TypeDef) -> HashMap<String, usize> {
    let names: Vec<&String> = match definition {
        TypeDef::Struct { fields, .. } => fields.iter().map(|(name, _, _)| name).collect(),
        TypeDef::Enum { variants, .. } => variants.iter().map(|(name, _)| name).collect(),
    };
    let mut indices = HashMap::with_capacity(names.len());
    for (index, name) in names.into_iter().enumerate() {
        indices.entry(name.clone()).or_insert(index);
    }
    indices
}

impl TypeTable {
    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// The table of a file that knows only the built-in types: the `Copy` struct `Range` with
    /// fields `start` and `end`.
    pub fn with_builtins() -> Self {
        let mut table = Self::new();
        let range = NominalId::builtin_range();
        table.insert_definition(
            range.clone(),
            TypeDef::Struct {
                parameters: Vec::new(),
                fields: vec![
                    ("start".to_string(), false, Type::Int),
                    ("end".to_string(), false, Type::Int),
                ],
            },
        );
        table.insert_marker(range, Some(TypeMarker::Copy), Vec::new());
        table
    }

    /// The table with every record moved into the shared base of its layered tables (D26 of
    /// `kotlin-collections`): a clone of it copies a pointer per table, reads what it holds
    /// through the base, and records its own entries above it.
    ///
    /// A table layered over it does not key the records it shares
    /// ([`Self::assign_all_member_keys`]), so the caller gives them their keys first.
    pub fn frozen(self) -> Self {
        Self {
            definitions: self.definitions.frozen(),
            markers: self.markers.frozen(),
            member_indices: self.member_indices.frozen(),
            equality_operators: self.equality_operators.frozen(),
            drop_hooks: self.drop_hooks.frozen(),
            clone_hooks: self.clone_hooks.frozen(),
            keepers: self.keepers.frozen(),
            embedded: self.embedded.frozen(),
            classes: self.classes.frozen(),
            interfaces: self.interfaces.frozen(),
            class_tables: Default::default(),
            enum_classes: self.enum_classes.frozen(),
        }
    }

    /// Records that the struct definition of `id` is the contents of a class.
    pub fn insert_class(&mut self, id: NominalId, class: ClassDef) {
        self.classes.insert(id, class);
        self.class_tables.clear();
    }

    /// The class record of `id`, when `id` is a class.
    pub fn class(&self, id: &NominalId) -> Option<&ClassDef> {
        self.classes.get(id)
    }

    /// Records that the enum definition of `id` is an enum class.
    pub fn insert_enum_class(&mut self, id: NominalId, record: EnumClassDef) {
        self.enum_classes.insert(id, record);
    }

    /// The record of the enum class `id`, when `id` is one.
    pub fn enum_class(&self, id: &NominalId) -> Option<&EnumClassDef> {
        self.enum_classes.get(id)
    }

    /// The enum classes, in order.
    pub fn enum_class_ids(&self) -> impl Iterator<Item = &NominalId> {
        self.enum_classes.keys()
    }

    /// The names of the entries of the enum class `id`, in order.
    pub fn enum_entries(&self, id: &NominalId) -> Vec<&str> {
        match self.definitions.get(id) {
            Some(TypeDef::Enum { variants, .. }) => {
                variants.iter().map(|(name, _)| name.as_str()).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Whether `id` is a class.
    pub fn is_class(&self, id: &NominalId) -> bool {
        self.classes.contains_key(id)
    }

    /// Whether a value of type `ty` is a reference to an object of a class, or `null`, in
    /// the form classes have from MIR on: the share of a class's contents or its nullable (D2
    /// of `classes`).
    pub fn is_object_reference(&self, ty: &Type) -> bool {
        let shared = match ty {
            Type::Nullable(inner) => inner.as_ref(),
            other => other,
        };
        match shared {
            Type::Rc(contents) => self.is_class_contents(contents),
            _ => false,
        }
    }

    /// Whether `ty` is the contents of a class: the struct of its stored properties.
    pub fn is_class_contents(&self, ty: &Type) -> bool {
        matches!(ty, Type::Struct { id, .. } if self.is_class(id))
    }

    /// Whether the table records any class.
    pub fn has_classes(&self) -> bool {
        // An interface type lowers to a word as a class type lowers to a share (D2 of
        // `interfaces-and-inheritance`).
        !self.classes.is_empty() || !self.interfaces.is_empty()
    }

    /// The classes the table records, in [`NominalId`] order.
    pub fn class_ids(&self) -> impl Iterator<Item = &NominalId> {
        self.classes.keys()
    }

    /// The declared type of the stored property `index` of class `id`, with `arguments` for
    /// the class's type parameters: its field's type, or the payload of it for a checked
    /// property.
    pub fn property_type(&self, id: &NominalId, arguments: &[Type], index: usize) -> Option<Type> {
        let storage = self.instantiated_field(id, arguments, index)?;
        let checked = self
            .class(id)
            .is_some_and(|class| class.checked.get(index).copied().unwrap_or(false));
        Some(match storage {
            Type::Nullable(inner) if checked => *inner,
            other => other,
        })
    }

    /// Whether the stored property `index` of class `id` is stored in checked form.
    pub fn is_checked_property(&self, id: &NominalId, index: usize) -> bool {
        self.class(id)
            .is_some_and(|class| class.checked.get(index).copied().unwrap_or(false))
    }

    /// Whether the stored property `index` of class `id` is annotated `@Weak`
    /// (`weak-references` D2).
    pub fn is_weak_property(&self, id: &NominalId, index: usize) -> bool {
        self.class(id)
            .is_some_and(|class| class.weak.get(index).copied().unwrap_or(false))
    }

    /// Sets the storage of the stored property `index` of class `id`, whose type the checker
    /// inferred after it recorded the class: the field's type and whether it is checked.
    pub fn set_class_property(
        &mut self,
        id: &NominalId,
        index: usize,
        storage: Type,
        checked: bool,
    ) {
        if let Some(TypeDef::Struct { fields, .. }) = self.definitions.get_mut(id) {
            if let Some(field) = fields.get_mut(index) {
                field.2 = storage;
            }
        }
        if let Some(class) = self.classes.get_mut(id) {
            if let Some(flag) = class.checked.get_mut(index) {
                *flag = checked;
            }
        }
    }

    /// The table with every class type in a field or payload type replaced by the share of
    /// its contents ([`Type::lowered_classes`]): what the stages after the type checker read
    /// (D2 of `classes`). The table itself when it records no class.
    pub fn lowered_classes(&self) -> std::borrow::Cow<'_, TypeTable> {
        if !self.has_classes() {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut lowered = self.clone();
        let classes = &self.classes;
        for (id, definition) in lowered.definitions.iter_mut() {
            match definition {
                TypeDef::Struct { fields, parameters } => {
                    // A generic class's contents are laid out once, each field of a type
                    // parameter a word (D11 of `generic-classes`). Record which properties are
                    // nullable class or interface references before erasing interfaces to `Any`
                    // (D3/D4 of `cycle-reports`).
                    if let Some(class) = classes.get(id) {
                        parameters.clear();
                        if !class.imported && class.weak_candidates.is_empty() {
                            let mut flags = Vec::new();
                            let mut any = false;
                            for (index, (name, _, ty)) in fields.iter().enumerate() {
                                let is_checked = class.checked.get(index).copied().unwrap_or(false);
                                let is_weak = class.weak.get(index).copied().unwrap_or(false);
                                let is_synthetic =
                                    name.ends_with("#delegate") || name.contains('@');
                                let candidate = !is_checked
                                    && !is_weak
                                    && !is_synthetic
                                    && match ty {
                                        Type::Nullable(inner) => match inner.as_ref() {
                                            Type::Interface { .. } => true,
                                            Type::Class { id: target, .. } => !classes
                                                .get(target)
                                                .and_then(|c| c.data.as_ref())
                                                .is_some_and(|d| d.only_val_properties),
                                            _ => false,
                                        },
                                        _ => false,
                                    };
                                if candidate {
                                    any = true;
                                }
                                flags.push(candidate);
                            }
                            if any {
                                if let Some(dest) = lowered.classes.get_mut(id) {
                                    dest.weak_candidates = flags;
                                }
                            }
                        }
                    }
                    for (_, _, ty) in fields {
                        *ty = ty.lowered_classes();
                    }
                }
                TypeDef::Enum { variants, .. } => {
                    for (_, payloads) in variants {
                        for ty in payloads {
                            *ty = ty.lowered_classes();
                        }
                    }
                }
            }
        }
        std::borrow::Cow::Owned(lowered)
    }

    /// `ty` as the program wrote it: the share of a class's contents is the class again, at
    /// any depth. The stages after the type checker see a class value as `Rc<Struct { id }>`
    /// (D2 of `classes`); a diagnostic of theirs prints this type, so that no message shows
    /// a share the program never wrote.
    pub fn written_classes(&self, ty: &Type) -> Type {
        if !self.has_classes() {
            return ty.clone();
        }
        let written = |types: &[Type]| types.iter().map(|ty| self.written_classes(ty)).collect();
        match ty {
            Type::Rc(contents) => match contents.as_ref() {
                Type::Struct { id, arguments } if self.is_class(id) => Type::Class {
                    id: id.clone(),
                    arguments: written(arguments),
                },
                contents => Type::Rc(Box::new(self.written_classes(contents))),
            },
            Type::Reference { mutable, inner } => Type::Reference {
                mutable: *mutable,
                inner: Box::new(self.written_classes(inner)),
            },
            Type::Nullable(inner) => Type::Nullable(Box::new(self.written_classes(inner))),
            Type::Heap(inner) => Type::Heap(Box::new(self.written_classes(inner))),
            Type::Struct { id, arguments } => Type::Struct {
                id: id.clone(),
                arguments: written(arguments),
            },
            Type::Enum { id, arguments } => Type::Enum {
                id: id.clone(),
                arguments: written(arguments),
            },
            Type::Fn {
                is_compose,
                receiver,
                params,
                ret,
            } => Type::Fn {
                is_compose: *is_compose,
                receiver: *receiver,
                params: written(params),
                ret: Box::new(self.written_classes(ret)),
            },
            other => other.clone(),
        }
    }

    /// Records the definition of `id`, unless one is already recorded.
    pub fn insert_definition(&mut self, id: NominalId, definition: TypeDef) {
        if !self.definitions.contains_key(&id) {
            self.member_indices
                .insert(id.clone(), member_indices(&definition));
            self.definitions.insert(id, definition);
        }
    }

    /// Replaces the definition of `id`.
    pub fn replace_definition(&mut self, id: NominalId, definition: TypeDef) {
        self.member_indices
            .insert(id.clone(), member_indices(&definition));
        self.definitions.insert(id, definition);
    }

    /// Records the marker of `id` and its marker parameters, unless a marker is already
    /// recorded.
    pub fn insert_marker(
        &mut self,
        id: NominalId,
        marker: Option<TypeMarker>,
        marker_parameters: Vec<u32>,
    ) {
        self.markers.insert_if_absent(id, || NominalMarker {
            marker,
            parameters: marker_parameters,
        });
    }

    /// The definition of `id`, if the file knows it.
    pub fn definition(&self, id: &NominalId) -> Option<&TypeDef> {
        self.definitions.get(id)
    }

    /// The marker of `id`, or `None` when it has none or is unknown.
    pub fn marker(&self, id: &NominalId) -> Option<TypeMarker> {
        self.markers.get(id).and_then(|marker| marker.marker)
    }

    /// The marker parameters of `id`: the type parameters that condition its marker.
    pub fn marker_parameters(&self, id: &NominalId) -> &[u32] {
        self.markers
            .get(id)
            .map_or(&[][..], |marker| &marker.parameters[..])
    }

    /// The marker entry recorded for `id`, which may hold no marker: what the record codec
    /// of `instance-cache` stores beside the definitions.
    pub fn marker_entry(&self, id: &NominalId) -> Option<&NominalMarker> {
        self.markers.get(id)
    }

    /// Whether the table records `id`, with a definition or a marker.
    pub fn knows(&self, id: &NominalId) -> bool {
        self.definitions.contains_key(id) || self.markers.contains_key(id)
    }

    /// Every recorded id, in [`NominalId`] order.
    pub fn ids(&self) -> impl Iterator<Item = &NominalId> {
        let mut ids: Vec<&NominalId> = self.definitions.keys().chain(self.markers.keys()).collect();
        ids.sort();
        ids.dedup();
        ids.into_iter()
    }

    /// The fields of struct `id`, if its definition is known.
    pub fn struct_fields(&self, id: &NominalId) -> Option<&[(String, bool, Type)]> {
        match self.definitions.get(id) {
            Some(TypeDef::Struct { fields, .. }) => Some(fields),
            _ => None,
        }
    }

    /// Whether field `index` of struct `id` is guarded (D2 of
    /// `mutable-fields-through-references`): a `var` field whose declared type is not `Copy`,
    /// a type parameter counting as `Copy` only through its bound. Replacing a guarded field may
    /// free what a borrow into it reaches, so borrows and writes of it take run-time accesses;
    /// a `var` field of a `Copy` type is simple, and costs nothing.
    ///
    /// A `var` field of string type, `String` or `String?`, is not guarded (D11 of
    /// `strings-as-objects`): a string is an immutable object that every holder counts, so a
    /// write replaces a reference and frees nothing a borrow reaches. Nor is a `var` field of
    /// word type, `Any`, `Any?` or a type parameter of the class (D10 of `generic-classes`):
    /// a word's object is reached only through a share.
    pub fn is_guarded_field(&self, id: &NominalId, index: usize) -> bool {
        self.struct_fields(id)
            .and_then(|fields| fields.get(index))
            .is_some_and(|(_, is_var, ty)| {
                *is_var && !self.is_copy(ty) && !ty.is_counted_reference()
            })
    }

    /// Whether field `index` of struct `id` is a `var` field of string or word type, whose
    /// shared borrows lend a share taken where they are made (D11 of `strings-as-objects`, D10
    /// of `generic-classes`).
    pub fn is_var_counted_field(&self, id: &NominalId, index: usize) -> bool {
        self.struct_fields(id)
            .and_then(|fields| fields.get(index))
            .is_some_and(|(_, is_var, ty)| *is_var && ty.is_counted_reference())
    }

    /// The variants of enum `id`, if its definition is known.
    pub fn enum_variants(&self, id: &NominalId) -> Option<&[(String, Vec<Type>)]> {
        match self.definitions.get(id) {
            Some(TypeDef::Enum { variants, .. }) => Some(variants),
            _ => None,
        }
    }

    /// The position of the field `name` of struct `id`, if its definition is known and has one.
    pub fn field_index(&self, id: &NominalId, name: &str) -> Option<usize> {
        self.struct_fields(id)?;
        self.member_indices.get(id)?.get(name).copied()
    }

    /// The position of the variant `name` of enum `id`, if its definition is known and has one.
    pub fn variant_index(&self, id: &NominalId, name: &str) -> Option<usize> {
        self.enum_variants(id)?;
        self.member_indices.get(id)?.get(name).copied()
    }

    /// The type parameters of `id`, empty when it is not generic or unknown.
    pub fn parameters(&self, id: &NominalId) -> &[TypeParameter] {
        self.definitions.get(id).map_or(&[], TypeDef::parameters)
    }

    /// Replaces the type parameters of the struct definition of `id`: what its declaration says
    /// of them once every type it names is known (D4 of `generic-classes`).
    pub fn set_struct_type_parameters(&mut self, id: &NominalId, new: Vec<TypeParameter>) {
        self.set_struct_parameters(id, new);
    }

    /// Replaces the type parameters of the struct definition of `id`, a class's contents.
    pub(crate) fn set_struct_parameters(&mut self, id: &NominalId, new: Vec<TypeParameter>) {
        if let Some(TypeDef::Struct { parameters, .. }) = self.definitions.get_mut(id) {
            *parameters = new;
        }
    }

    /// The fields of struct `id` with `arguments` substituted for its type parameters, if its
    /// definition is known.
    pub fn instantiated_fields(
        &self,
        id: &NominalId,
        arguments: &[Type],
    ) -> Option<Vec<(String, bool, Type)>> {
        self.struct_fields(id).map(|fields| {
            fields
                .iter()
                .map(|(name, is_var, ty)| (name.clone(), *is_var, ty.substitute(arguments)))
                .collect()
        })
    }

    /// The variants of enum `id` with `arguments` substituted for its type parameters, if its
    /// definition is known.
    pub fn instantiated_variants(
        &self,
        id: &NominalId,
        arguments: &[Type],
    ) -> Option<Vec<(String, Vec<Type>)>> {
        self.enum_variants(id).map(|variants| {
            variants
                .iter()
                .map(|(name, payloads)| {
                    let payloads = payloads.iter().map(|ty| ty.substitute(arguments)).collect();
                    (name.clone(), payloads)
                })
                .collect()
        })
    }

    /// The payload types of variant `index` of enum `id` with `arguments` substituted for its
    /// type parameters, if its definition is known and has that variant. Only that variant is
    /// instantiated, so a lookup costs its payloads, not the enum's variants.
    pub fn instantiated_variant(
        &self,
        id: &NominalId,
        arguments: &[Type],
        index: usize,
    ) -> Option<Vec<Type>> {
        let (_, payloads) = self.enum_variants(id)?.get(index)?;
        Some(payloads.iter().map(|ty| ty.substitute(arguments)).collect())
    }

    /// The type of field `index` of struct `id` with `arguments` substituted for its type
    /// parameters, if its definition is known and has that field.
    pub fn instantiated_field(
        &self,
        id: &NominalId,
        arguments: &[Type],
        index: usize,
    ) -> Option<Type> {
        let (_, _, ty) = self.struct_fields(id)?.get(index)?;
        Some(ty.substitute(arguments))
    }

    /// Whether every marker parameter of `id` has an argument satisfying `satisfies`. A missing
    /// argument, which only an earlier arity error leaves, satisfies it.
    fn marker_arguments_satisfy(
        &self,
        id: &NominalId,
        arguments: &[Type],
        satisfies: impl Fn(&Type) -> bool,
    ) -> bool {
        self.marker_parameters(id)
            .iter()
            .all(|index| arguments.get(*index as usize).is_none_or(&satisfies))
    }

    /// The table of the structs and enums that `types` mention, with their definitions and
    /// markers, closed over the field and payload types of those definitions, and the built-in
    /// `Range` as this table defines it (D2 of `monomorphization`). An id this table knows only
    /// by its marker keeps only its marker. Linear in the definitions reached.
    pub fn restricted_to(&self, types: &[Type]) -> TypeTable {
        let mut ids = Vec::new();
        for ty in types {
            ty.collect_nominal_ids(&mut ids);
        }
        self.restricted_to_ids(ids)
    }

    /// [`TypeTable::restricted_to`] the structs and enums `ids`.
    pub fn restricted_to_ids(&self, ids: Vec<NominalId>) -> TypeTable {
        let mut restricted = TypeTable::new();
        let mut pending = ids;
        pending.push(NominalId::builtin_range());
        let mut seen = std::collections::HashSet::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(definition) = self.definitions.get(&id) {
                match definition {
                    TypeDef::Struct { fields, .. } => {
                        for (_, _, ty) in fields {
                            ty.collect_nominal_ids(&mut pending);
                        }
                    }
                    TypeDef::Enum { variants, .. } => {
                        for (_, payloads) in variants {
                            for ty in payloads {
                                ty.collect_nominal_ids(&mut pending);
                            }
                        }
                    }
                }
                restricted.insert_definition(id.clone(), definition.clone());
            }
            if self.equality_operators.contains(&id) {
                restricted.equality_operators.insert(id.clone());
            }
            if let Some(record) = self.enum_classes.get(&id) {
                restricted.enum_classes.insert(id.clone(), record.clone());
            }
            if self.drop_hooks.contains(&id) {
                restricted.drop_hooks.insert(id.clone());
            }
            if self.clone_hooks.contains(&id) {
                restricted.clone_hooks.insert(id.clone());
            }
            if self.keepers.contains(&id) {
                restricted.keepers.insert(id.clone());
            }
            if let Some(class) = self.classes.get(&id) {
                // A class's supertypes come with it: its tables are built from their records.
                pending.extend(class.hierarchy.superclass.iter().cloned());
                pending.extend(class.hierarchy.interfaces.iter().cloned());
                restricted.classes.insert(id.clone(), class.clone());
            }
            if let Some(interface) = self.interfaces.get(&id) {
                pending.extend(interface.supertypes.iter().cloned());
                restricted.interfaces.insert(id.clone(), interface.clone());
            }
            if let Some(marker) = self.markers.get(&id) {
                restricted.markers.insert(id, marker.clone());
            }
        }
        restricted
    }

    /// Records that the struct or enum `id` has an `equals` operator (D6 of
    /// `operator-conventions`).
    pub fn insert_equality_operator(&mut self, id: NominalId) {
        self.equality_operators.insert(id);
    }

    /// Whether `==` on values of `ty` calls an `equals` operator: a struct or enum declared
    /// with one. A set lookup.
    pub fn has_equality_operator(&self, ty: &Type) -> bool {
        match ty {
            Type::Struct { id, .. } | Type::Enum { id, .. } => self.equality_operators.contains(id),
            _ => false,
        }
    }

    /// The types with an `equals` operator, in order.
    pub fn equality_operator_types(&self) -> impl Iterator<Item = &NominalId> {
        self.equality_operators.iter()
    }

    /// Records that the struct or enum `id` has a drop hook (D10 of `drop-and-clone-hooks`).
    pub fn insert_drop_hook(&mut self, id: NominalId) {
        self.drop_hooks.insert(id);
    }

    /// Records that the struct or enum `id` has a clone hook (D10 of `drop-and-clone-hooks`).
    pub fn insert_clone_hook(&mut self, id: NominalId) {
        self.clone_hooks.insert(id);
    }

    /// Records that the struct `id` is a keeper, annotated `@Keeper` (D6 of
    /// `compose-library-in-prism`).
    pub fn insert_keeper(&mut self, id: NominalId) {
        self.keepers.insert(id);
    }

    /// Whether the struct `id` is a keeper. A set lookup.
    pub fn is_keeper(&self, id: &NominalId) -> bool {
        self.keepers.contains(id)
    }

    /// Records that field `index` of the struct `id` is annotated `@Embedded` (D7 of
    /// `library-state`).
    pub fn insert_embedded(&mut self, id: NominalId, index: usize) {
        self.embedded.insert(id, index);
    }

    /// The index of the embedded field of struct `id`, if it has one. A map lookup.
    pub fn embedded_field(&self, id: &NominalId) -> Option<usize> {
        self.embedded.get(id).copied()
    }

    /// The keepers, in order.
    pub fn keeper_types(&self) -> impl Iterator<Item = &NominalId> {
        self.keepers.iter()
    }

    /// Whether the struct or enum `id` has a drop hook. A set lookup.
    pub fn has_drop_hook(&self, id: &NominalId) -> bool {
        self.drop_hooks.contains(id)
    }

    /// Whether the struct or enum `id` has a clone hook. A set lookup.
    pub fn has_clone_hook(&self, id: &NominalId) -> bool {
        self.clone_hooks.contains(id)
    }

    /// The types with a drop hook, in order.
    pub fn drop_hook_types(&self) -> impl Iterator<Item = &NominalId> {
        self.drop_hooks.iter()
    }

    /// The types with a clone hook, in order.
    pub fn clone_hook_types(&self) -> impl Iterator<Item = &NominalId> {
        self.clone_hooks.iter()
    }

    /// Whether dropping a value of `ty` runs a drop hook: `ty` is a struct or enum with one,
    /// or holds one through its fields or payloads (type arguments substituted), nullables,
    /// boxes or list elements. Linear in the types reached; constant when the table records no
    /// drop hook.
    pub fn reaches_drop_hook(&self, ty: &Type) -> bool {
        !self.drop_hooks.is_empty() && self.reaches_hook(ty, &self.drop_hooks)
    }

    /// Whether dropping a value of `ty` could possibly execute a user drop hook (and thus observe
    /// an early release through a weak reference). Conservatively returns `true` for `Any`,
    /// interfaces, `WordArray`, closures, type parameters, opaque types, `open`/`abstract`
    /// classes, and imported classes (whose private fields or subclasses may hold drop-hook
    /// structs), while proving scalars, `String`, `IntArray`, `EnumClass`, and local final
    /// classes/structs over hook-free fields to be hook-free.
    pub fn may_run_drop_hook(&self, ty: &Type) -> bool {
        let mut seen = std::collections::HashSet::new();
        let mut pending = vec![ty.clone()];
        while let Some(current) = pending.pop() {
            match current {
                Type::Byte
                | Type::Short
                | Type::Int
                | Type::Long
                | Type::Float
                | Type::Double
                | Type::Bool
                | Type::Char
                | Type::String
                | Type::IntArray
                | Type::Unit
                | Type::Nothing
                | Type::Reference { .. }
                | Type::EnumClass(_)
                | Type::Error => {}
                Type::Any
                | Type::WordArray
                | Type::Interface { .. }
                | Type::Fn { .. }
                | Type::Parameter(_)
                | Type::Opaque(_) => return true,
                Type::Nullable(inner) | Type::Heap(inner) | Type::Rc(inner) => {
                    pending.push(*inner);
                }
                Type::Class {
                    ref id,
                    ref arguments,
                }
                | Type::Struct {
                    ref id,
                    ref arguments,
                }
                | Type::Enum {
                    ref id,
                    ref arguments,
                } => {
                    if self.drop_hooks.contains(id) {
                        return true;
                    }
                    if let Some(class) = self.classes.get(id) {
                        if class.imported
                            || class.opaque
                            || class.hierarchy.is_open
                            || class.hierarchy.is_abstract
                        {
                            return true;
                        }
                        if let Some(super_id) = &class.hierarchy.superclass {
                            let super_args = class
                                .hierarchy
                                .superclass_arguments
                                .iter()
                                .map(|arg| arg.substitute(arguments))
                                .collect();
                            pending.push(Type::Class {
                                id: super_id.clone(),
                                arguments: super_args,
                            });
                        }
                    }
                    if !seen.insert(current.clone()) {
                        continue;
                    }
                    match self.definitions.get(id) {
                        Some(TypeDef::Struct { fields, .. }) => {
                            let is_class = self.classes.contains_key(id);
                            for (index, (_, _, field)) in fields.iter().enumerate() {
                                if is_class && self.is_weak_property(id, index) {
                                    continue;
                                }
                                pending.push(field.substitute(arguments));
                            }
                        }
                        Some(TypeDef::Enum { variants, .. }) => pending.extend(
                            variants
                                .iter()
                                .flat_map(|(_, payloads)| payloads)
                                .map(|payload| payload.substitute(arguments)),
                        ),
                        None => return true,
                    }
                }
            }
        }
        false
    }

    /// Whether cloning a value of `ty` runs a clone hook, as [`TypeTable::reaches_drop_hook`]
    /// says for drop hooks.
    pub fn reaches_clone_hook(&self, ty: &Type) -> bool {
        !self.clone_hooks.is_empty() && self.reaches_hook(ty, &self.clone_hooks)
    }

    /// Whether comparing values of `ty` with `==` may run Prism code: an `equals` operator it
    /// reaches as [`TypeTable::reaches_drop_hook`] says, or one a function value's captures
    /// may reach. Equality glue holds accesses to the guarded fields whose comparison may, so
    /// that the code it runs cannot free what it walks (`writable-extension-properties`).
    pub fn equality_may_run_code(&self, ty: &Type) -> bool {
        !self.equality_operators.is_empty() && self.reaches(ty, &self.equality_operators, true)
    }

    /// Whether cloning a value of `ty` may run a clone hook, function values' captures
    /// counted, as [`TypeTable::equality_may_run_code`] says for `equals` operators.
    pub fn clone_may_run_code(&self, ty: &Type) -> bool {
        !self.clone_hooks.is_empty() && self.reaches(ty, &self.clone_hooks, true)
    }

    fn reaches_hook(&self, ty: &Type, hooks: &LayeredBTreeSet<NominalId>) -> bool {
        self.reaches(ty, hooks, false)
    }

    fn reaches(&self, ty: &Type, hooks: &LayeredBTreeSet<NominalId>, functions: bool) -> bool {
        let mut seen = std::collections::HashSet::new();
        let mut pending = vec![ty.clone()];
        while let Some(ty) = pending.pop() {
            match ty {
                Type::Fn { .. } if functions => return true,
                Type::Nullable(inner) | Type::Heap(inner) | Type::Rc(inner) => pending.push(*inner),
                Type::Struct {
                    ref id,
                    ref arguments,
                }
                | Type::Enum {
                    ref id,
                    ref arguments,
                } => {
                    if hooks.contains(id) {
                        return true;
                    }
                    if !seen.insert(ty.clone()) {
                        continue;
                    }
                    match self.definitions.get(id) {
                        Some(TypeDef::Struct { fields, .. }) => pending.extend(
                            fields
                                .iter()
                                .map(|(_, _, field)| field.substitute(arguments)),
                        ),
                        Some(TypeDef::Enum { variants, .. }) => pending.extend(
                            variants
                                .iter()
                                .flat_map(|(_, payloads)| payloads)
                                .map(|payload| payload.substitute(arguments)),
                        ),
                        None => {}
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// Adds the definitions and markers of `other` that this table does not record. Two tables
    /// of one program never disagree about a struct or an enum, since a [`NominalId`] is unique
    /// in a program and every definition comes from the same declarations (D5 of
    /// `monomorphization`). A class is the exception: its own file sees all its stored
    /// properties in declaration order, every other file the ones its ABI entry gives, in the
    /// entry's order (D18 of `classes`); here the declaring file's view replaces an importer's.
    pub fn extend_from(&mut self, other: &TypeTable) {
        self.extend(other, true);
    }

    /// [`TypeTable::extend_from`], keeping every class and interface this table already records
    /// as it is. A body's field projections index a class's contents as the table it was built
    /// with lists them, so a table that bodies were built with is extended only this way: an
    /// instance unit's table is its generic's file's, extended with what its type arguments
    /// reach (`kotlin-collections`: replacing an importer's view of a class by its declaring
    /// file's made an instance read one property for another).
    pub fn extend_keeping_from(&mut self, other: &TypeTable) {
        self.extend(other, false);
    }

    fn extend(&mut self, other: &TypeTable, declaring_view_wins: bool) {
        self.equality_operators
            .extend(other.equality_operators.iter().cloned());
        self.drop_hooks.extend(other.drop_hooks.iter().cloned());
        self.clone_hooks.extend(other.clone_hooks.iter().cloned());
        self.keepers.extend(other.keepers.iter().cloned());
        for (id, record) in &other.enum_classes {
            self.enum_classes
                .insert_if_absent(id.clone(), || record.clone());
        }
        for (id, class) in &other.classes {
            // The declaring file's record wins over an importer's view of the class, and
            // brings the contents it describes: the two views list different properties
            // (D18 of `classes`).
            match self.classes.get(id) {
                Some(existing) if !declaring_view_wins || !existing.imported || class.imported => {}
                _ => {
                    self.classes.insert(id.clone(), class.clone());
                    if let Some(definition) = other.definitions.get(id) {
                        self.definitions.insert(id.clone(), definition.clone());
                    }
                }
            }
        }
        for (id, interface) in &other.interfaces {
            match self.interfaces.get(id) {
                Some(existing)
                    if !declaring_view_wins || !existing.imported || interface.imported => {}
                _ => {
                    self.interfaces.insert(id.clone(), interface.clone());
                }
            }
        }
        self.class_tables.clear();
        self.embedded.extend(
            other
                .embedded
                .iter()
                .map(|(id, index)| (id.clone(), *index)),
        );
        for (id, definition) in &other.definitions {
            // The contents of a class came with its record, above.
            if self.classes.contains_key(id) && self.definitions.contains_key(id) {
                continue;
            }
            debug_assert!(
                self.definitions
                    .get(id)
                    .is_none_or(|existing| existing == definition),
                "two definitions of {}::{}",
                id.module,
                id.name
            );
            self.insert_definition(id.clone(), definition.clone());
        }
        for (id, marker) in &other.markers {
            self.markers.insert_if_absent(id.clone(), || marker.clone());
        }
    }

    /// Whether values of `ty` are duplicated implicitly by a bitwise copy (the `ownership` spec,
    /// "Built-In Copy Types"). The error type counts as `Copy`, so an earlier error is not
    /// reported again as a move.
    pub fn is_copy(&self, ty: &Type) -> bool {
        match ty {
            Type::Byte
            | Type::Short
            | Type::Int
            | Type::Long
            | Type::Float
            | Type::Double
            | Type::Bool
            | Type::Char
            | Type::Unit
            | Type::Nothing
            | Type::EnumClass(_)
            | Type::Error => true,
            Type::Reference { mutable, .. } => !mutable,
            Type::Nullable(inner) => self.is_copy(inner),
            Type::Struct { id, arguments } | Type::Enum { id, arguments } => {
                self.marker(id) == Some(TypeMarker::Copy)
                    && self.marker_arguments_satisfy(id, arguments, |ty| self.is_copy(ty))
            }
            Type::Parameter(parameter) => parameter.bound == Some(TypeMarker::Copy),
            // A word may hold an object, which a copy would have to count (D4 of
            // `uniform-words`).
            // A class value is a reference to an object, which a copy would have to count (D3
            // of `classes`).
            Type::Fn { .. }
            | Type::String
            | Type::WordArray
            | Type::IntArray
            | Type::Heap(_)
            | Type::Rc(_)
            | Type::Class { .. }
            | Type::Interface { .. }
            | Type::Any
            | Type::Opaque(_) => false,
        }
    }

    /// Whether values of `ty` can be duplicated by an explicit `.clone()` (the `ownership` spec,
    /// "Built-In Clone Types"). Every `Copy` type is `Clone`.
    pub fn is_clone(&self, ty: &Type) -> bool {
        match ty {
            // A share is cloned by taking another share, whatever its contents (D1 of
            // `shared-references`), a word by taking one when it holds an object (D4 of
            // `uniform-words`), and a function value by a promoting share (D3 of
            // `shared-function-values`).
            Type::String
            | Type::WordArray
            | Type::IntArray
            | Type::Rc(_)
            | Type::Class { .. }
            | Type::Interface { .. }
            | Type::Fn { .. }
            | Type::Any => true,
            Type::Nullable(inner) | Type::Heap(inner) => self.is_clone(inner),
            Type::Struct { id, arguments } | Type::Enum { id, arguments } => {
                self.marker(id).is_some()
                    && self.marker_arguments_satisfy(id, arguments, |ty| self.is_clone(ty))
            }
            // `Copy` implies `Clone`.
            Type::Parameter(parameter) => parameter.bound.is_some(),
            _ => self.is_copy(ty),
        }
    }

    /// Whether values of `ty` have a word form (D5 of `uniform-words`, D1 of
    /// `shared-function-values`): they convert to an `Any`, and an `Any` is tested for them and
    /// cast to them. It is the form [`Type::has_word_form`] reads from the type alone, except
    /// that a share whose contents may carry loans has none ([`Self::carries_loans`]: a share of
    /// a function value or of a keeper): the type `Any` would hide those borrows from the borrow
    /// checker, and an `Any` holds no borrow (D4). Function types themselves have a word form
    /// (D1): coercing one to a word takes a promoting share, and borrowing closures cannot be
    /// boxed (`escapes.rs`).
    pub fn has_word_form(&self, ty: &Type) -> bool {
        ty.has_word_form() && (ty.is_function_value() || !self.carries_loans(ty))
    }

    /// Whether a value of type `ty` may carry loans that outlive the statement creating it: a
    /// reference, a function value (whose closure borrows its captures), a keeper struct
    /// (`Composition`, `Modifier`, which hold the borrows of the calls that make them), or a
    /// nullable, a `Heap<T>` or an `Rc<T>` of one. Other structs and enums never carry loans,
    /// since their fields and payloads cannot be borrows and a capturing closure cannot be
    /// stored in them. Neither does a value of a type parameter, nor a list, nor an `Any`.
    /// The borrow checker tracks loans through exactly these types.
    pub fn carries_loans(&self, ty: &Type) -> bool {
        match ty {
            Type::Reference { .. } | Type::Fn { .. } => true,
            Type::Struct { .. } => ty.contains_keeper(self),
            Type::Nullable(inner) | Type::Heap(inner) | Type::Rc(inner) => {
                self.carries_loans(inner)
            }
            _ => false,
        }
    }
}

/// Semantic representation of a Prism type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Type {
    /// 8-bit signed integer.
    Byte,
    /// 16-bit signed integer.
    Short,
    /// 64-bit signed integer (32 bits from the flag day of `numeric-tower`).
    Int,
    /// 64-bit signed integer.
    Long,
    /// 32-bit IEEE floating point.
    Float,
    /// 64-bit IEEE floating point.
    Double,
    /// Boolean (`true` or `false`).
    Bool,
    /// Unicode scalar value character literal (`'a'`).
    Char,
    /// UTF-8 string.
    String,
    /// The runtime's array of words (D3 of `kotlin-collections`): a counted reference to an
    /// object of a fixed number of words, each a reference the array holds. Internal to the
    /// bundled library, which builds the collection classes over it; its `size`, `get` and
    /// `set` are lowered inline.
    WordArray,
    /// The runtime's array of 32-bit integers (D3 of `kotlin-collections`), as
    /// [`Type::WordArray`] but holding numbers only: the hash indices of maps and sets.
    IntArray,
    /// Unit type `()`, equivalent to `void`.
    Unit,
    /// Bottom type `Nothing`, representing expressions that diverge or return.
    Nothing,
    /// Stack-scoped borrowed reference (`&T` or `&mut T`).
    Reference { mutable: bool, inner: Box<Type> },
    /// Nullable type `T?`.
    Nullable(Box<Type>),
    /// Single-owner heap boxed indirection `Heap<T>` for recursive types.
    Heap(Box<Type>),
    /// The built-in shared owner `Rc<T>` (D1 of `shared-references`): one of the counted shares
    /// of a value, whose contents read like a shared reference's referent.
    Rc(Box<Type>),
    /// Nominal struct type, with one argument per type parameter of a generic struct. Its fields
    /// live in the checker's type table.
    Struct { id: NominalId, arguments: Vec<Type> },
    /// Nominal enum type, with one argument per type parameter of a generic enum. Its variants
    /// live in the checker's type table.
    Enum { id: NominalId, arguments: Vec<Type> },
    /// A Kotlin enum class (D9 of `data-enum-sealed`): the ordinal of one of its entries, a
    /// 32-bit integer, in typed code, and in a word a narrow immediate of the type id the
    /// registry gives the enum class. Its entries are the variants, without payloads, of the
    /// enum definition the type table holds under `id`.
    EnumClass(NominalId),
    /// A class type (D2 of `classes`): a reference to a shared object of the class `id`. Its
    /// stored properties are the fields of the struct definition the type table holds under
    /// `id`, the object's contents, which [`Type::shared_contents`] names. The type checker and
    /// the typed tree see this type; from MIR on it is the share of its contents
    /// ([`Type::lowered_classes`]).
    Class { id: NominalId, arguments: Vec<Type> },
    /// An interface type (D2 of `interfaces-and-inheritance`): a word that refers to an object
    /// of a class implementing the interface, or holds a value with a word form. The type
    /// checker and the typed tree see it; from MIR on it is `Any`
    /// ([`Type::lowered_classes`]).
    Interface { id: NominalId, arguments: Vec<Type> },
    /// A type name with no struct or enum declaration in scope. Opaque types compare by name,
    /// and have no members.
    Opaque(String),
    /// First-class function type. With `receiver`, a function type with a receiver
    /// (`ColumnScope.(Int) -> Unit`, D2 of `receiver-lambdas`): `params[0]` is the receiver's
    /// borrow, `&T` or `&mut T` for `mut T.() -> R`.
    Fn {
        is_compose: bool,
        receiver: bool,
        params: Vec<Type>,
        ret: Box<Type>,
    },
    /// A type parameter of the enclosing generic declaration (`T` in `fun <T> id(x: T)`).
    Parameter(TypeParameter),
    /// The built-in type `Any` (D4 of `uniform-words`): a value of any type that has a word
    /// form, held as a word. `Any?` is its nullable, whose `null` is the word 0. It is never
    /// `Copy` and always `Clone`, like an `Rc<T>`, and has no place inside it.
    Any,
    /// Sentinel type for error recovery and downstream error suppression.
    Error,
}

impl Type {
    /// Whether the type is one of the six number types (D1 of `numeric-tower`).
    pub fn is_number(&self) -> bool {
        matches!(
            self,
            Type::Byte | Type::Short | Type::Int | Type::Long | Type::Float | Type::Double
        )
    }

    /// Whether the type is `Byte`, `Short`, `Int` or `Long`.
    pub fn is_integer(&self) -> bool {
        matches!(self, Type::Byte | Type::Short | Type::Int | Type::Long)
    }

    /// Whether the type is `Float` or `Double`.
    pub fn is_floating_point(&self) -> bool {
        matches!(self, Type::Float | Type::Double)
    }

    /// Whether the type is a number, a `Boolean` or a `Char`: a scalar, printed, compared and
    /// copied as one (D1 of `numeric-tower`).
    pub fn is_scalar(&self) -> bool {
        self.is_number() || matches!(self, Type::Bool | Type::Char)
    }

    /// The rank of a number type in mixed arithmetic (D5 of `numeric-tower`): `Byte`, `Short`
    /// and `Int` rank as `Int`, below `Long`, `Float` and `Double`. `None` for any other type.
    pub fn number_rank(&self) -> Option<u8> {
        Some(match self {
            Type::Byte | Type::Short | Type::Int => 0,
            Type::Long => 1,
            Type::Float => 2,
            Type::Double => 3,
            _ => return None,
        })
    }

    /// The type of a number rank: `Int`, `Long`, `Float` or `Double`.
    pub fn of_number_rank(rank: u8) -> Type {
        match rank {
            0 => Type::Int,
            1 => Type::Long,
            2 => Type::Float,
            _ => Type::Double,
        }
    }

    /// The function type with `params` and `ret`.
    pub fn function(is_compose: bool, params: Vec<Type>, ret: Type) -> Type {
        Type::Fn {
            is_compose,
            receiver: false,
            params,
            ret: Box::new(ret),
        }
    }

    /// The non-generic struct `id`.
    pub fn plain_struct(id: NominalId) -> Type {
        Type::Struct {
            id,
            arguments: Vec::new(),
        }
    }

    /// The non-generic enum `id`.
    pub fn plain_enum(id: NominalId) -> Type {
        Type::Enum {
            id,
            arguments: Vec::new(),
        }
    }

    /// The nominal identity of a struct, enum or class type.
    pub fn nominal_id(&self) -> Option<&NominalId> {
        match self {
            Type::Struct { id, .. }
            | Type::Enum { id, .. }
            | Type::Class { id, .. }
            | Type::Interface { id, .. }
            | Type::EnumClass(id) => Some(id),
            _ => None,
        }
    }

    /// The non-generic interface `id`.
    pub fn plain_interface(id: NominalId) -> Type {
        Type::Interface {
            id,
            arguments: Vec::new(),
        }
    }

    /// The non-generic class `id`.
    pub fn plain_class(id: NominalId) -> Type {
        Type::Class {
            id,
            arguments: Vec::new(),
        }
    }

    /// What a counted reference refers to (D2 of `classes`): the contents of an `Rc<T>`, or
    /// the contents of a class value, the struct of the class's identity. `None` for any
    /// other type.
    pub fn shared_contents(&self) -> Option<Type> {
        match self {
            Type::Rc(inner) => Some((**inner).clone()),
            Type::Class { id, arguments } => Some(Type::Struct {
                id: id.clone(),
                arguments: arguments.clone(),
            }),
            _ => None,
        }
    }

    /// Whether a property of this type is stored in checked form (D13 of `classes`): its
    /// zero bytes are no value of the type, so its storage is the nullable of the type, `null`
    /// until the property is initialized. A number, a `Boolean`, a `Char` and a nullable are
    /// stored as they are, and read as zero, `false` or `null` before their initialization.
    pub fn is_checked_property(&self) -> bool {
        // A property of a class's type parameter is a word, null until written (D14 of
        // `generic-classes`).
        if self.is_class_parameter() {
            return false;
        }
        !matches!(
            self,
            Type::Byte
                | Type::Short
                | Type::Int
                | Type::Long
                | Type::Float
                | Type::Double
                | Type::Bool
                | Type::Char
                | Type::Unit
                | Type::Nothing
                | Type::Nullable(_)
                | Type::Error
        )
    }

    /// The type a property of this type is stored as: its nullable when the property is
    /// checked ([`Type::is_checked_property`]), itself otherwise.
    pub fn property_storage(&self) -> Type {
        if self.is_checked_property() {
            Type::Nullable(Box::new(self.clone()))
        } else {
            self.clone()
        }
    }

    /// Whether the type is a class type.
    pub fn is_class(&self) -> bool {
        matches!(self, Type::Class { .. })
    }

    /// Whether the type is a class or an interface type: a value of it refers to an object
    /// (D2 and D3 of `interfaces-and-inheritance`).
    pub fn is_object_type(&self) -> bool {
        matches!(self, Type::Class { .. } | Type::Interface { .. })
    }

    /// Whether the type is an interface type.
    pub fn is_interface(&self) -> bool {
        matches!(self, Type::Interface { .. })
    }

    /// Whether a value of the type is a reference to an object of a class, or `null`: a class
    /// or interface type or its nullable. A place of such a type is shared where another would
    /// move (D3 of `classes`, D3 of `interfaces-and-inheritance`).
    pub fn is_class_value(&self) -> bool {
        match self {
            Type::Class { .. } | Type::Interface { .. } => true,
            Type::Nullable(inner) => inner.is_object_type(),
            _ => false,
        }
    }

    /// Whether a value of the type is a reference to an immutable string object, or `null`: a
    /// `String` or a `String?` (D1 of `strings-as-objects`).
    pub fn is_string_value(&self) -> bool {
        match self {
            Type::String => true,
            Type::Nullable(inner) => **inner == Type::String,
            _ => false,
        }
    }

    /// Whether a place of the type is shared where another would move: a class value, a
    /// string, a word, an array, or a function value, or the nullable of one (D10 of
    /// `strings-as-objects`, D3 of `shared-function-values`). A consuming use of such a place
    /// takes another reference and leaves the place usable.
    pub fn is_shared_value(&self) -> bool {
        self.is_class_value()
            || self.is_string_value()
            || self.is_word_value()
            || self.is_array()
            || self.is_function_value()
    }

    /// Whether the type is one of the runtime's arrays, `WordArray` or `IntArray` (D3 of
    /// `kotlin-collections`): a counted reference, shared where it is read, whose operations run
    /// no Prism code.
    pub fn is_array(&self) -> bool {
        matches!(self, Type::WordArray | Type::IntArray)
    }

    /// Whether a value of the type is a word: `Any`, `Any?`, or a value of a word type
    /// parameter or its nullable (D10 of `generic-classes`). A place of such a type is read by
    /// sharing the word, and written by storing the new word and releasing the old one.
    pub fn is_word_value(&self) -> bool {
        self.is_word() || self.is_shared_word()
    }

    /// Whether a place of the type holds a counted reference that no borrow reaches into: a
    /// string (D11 of `strings-as-objects`) or a word (D10 of `generic-classes`), whose object
    /// is reached only through a share or an unbox that takes one. Replacing such a place frees
    /// nothing a borrow reaches, so a `var` field of the type is not guarded, and a shared
    /// borrow of one lends a share taken where it is made.
    ///
    /// An array's nullable counts too: a class's `WordArray` property is laid out as one while
    /// the object is initialized (D3 of `kotlin-collections`), and replacing it frees nothing a
    /// borrow reaches either.
    pub fn is_counted_reference(&self) -> bool {
        self.is_string_value()
            || self.is_word_value()
            || self.is_array_value()
            || self.is_function_value()
    }

    /// Whether the type is an array or the nullable of one.
    pub fn is_array_value(&self) -> bool {
        match self {
            Type::Nullable(inner) => inner.is_array(),
            other => other.is_array(),
        }
    }

    /// Whether a value of the type is a word shared as an interface value is (D10 of
    /// `generic-classes`): a value of a class's or an interface's type parameter, or of a
    /// function's bounded by a class or an interface, or the nullable of one.
    pub fn is_shared_word(&self) -> bool {
        match self {
            // A function's word parameter too: each instance shares it where its argument is
            // shared and copies it where it is `Copy`.
            Type::Parameter(parameter) => parameter.is_word,
            Type::Nullable(inner) => inner.is_shared_word(),
            _ => false,
        }
    }

    /// Whether the type is a class's or an interface's type parameter.
    pub fn is_class_parameter(&self) -> bool {
        matches!(self, Type::Parameter(parameter) if parameter.is_class_parameter())
    }

    /// Whether the type mentions a class type anywhere.
    pub fn mentions_class(&self) -> bool {
        match self {
            Type::Class { .. } | Type::Interface { .. } => true,
            // Erased to the word (D11 of `generic-classes`).
            Type::Parameter(parameter) => parameter.is_class_parameter(),
            Type::Reference { inner, .. }
            | Type::Nullable(inner)
            | Type::Heap(inner)
            | Type::Rc(inner) => inner.mentions_class(),
            Type::Struct { arguments, .. } | Type::Enum { arguments, .. } => {
                arguments.iter().any(Type::mentions_class)
            }
            Type::Fn { params, ret, .. } => {
                params.iter().any(Type::mentions_class) || ret.mentions_class()
            }
            _ => false,
        }
    }

    /// The type with every class type replaced by the share of its contents,
    /// `Rc<Struct { id }>`: the type the stages after the type checker give a class value (D2
    /// of `classes`).
    pub fn lowered_classes(&self) -> Type {
        if !self.mentions_class() {
            return self.clone();
        }
        let lower = |types: &[Type]| types.iter().map(Type::lowered_classes).collect();
        match self {
            // One contents whatever the arguments (D2 and D11 of `generic-classes`).
            Type::Class { id, .. } => Type::Rc(Box::new(Type::Struct {
                id: id.clone(),
                arguments: Vec::new(),
            })),
            // An interface value is a word (D2 of `interfaces-and-inheritance`).
            Type::Interface { .. } => Type::Any,
            // A value of a class's type parameter is the word, which may be null (D11 of
            // `generic-classes`).
            Type::Parameter(parameter) if parameter.is_class_parameter() || parameter.is_star() => {
                Type::Nullable(Box::new(Type::Any))
            }
            Type::Reference { mutable, inner } => Type::Reference {
                mutable: *mutable,
                inner: Box::new(inner.lowered_classes()),
            },
            Type::Nullable(inner) => inner.lowered_classes().nullable(),
            Type::Heap(inner) => Type::Heap(Box::new(inner.lowered_classes())),
            Type::Rc(inner) => Type::Rc(Box::new(inner.lowered_classes())),
            Type::Struct { id, arguments } => Type::Struct {
                id: id.clone(),
                arguments: lower(arguments),
            },
            Type::Enum { id, arguments } => Type::Enum {
                id: id.clone(),
                arguments: lower(arguments),
            },
            Type::Fn {
                is_compose,
                receiver,
                params,
                ret,
            } => Type::Fn {
                is_compose: *is_compose,
                receiver: *receiver,
                params: lower(params),
                ret: Box::new(ret.lowered_classes()),
            },
            other => other.clone(),
        }
    }

    /// The type with `arguments[i]` in place of each type parameter of index `i`, normalized
    /// through [`Type::nullable`], so `T?` with `T = String?` is `String?` (D4 of `generics`). A
    /// parameter without an argument stays as it is.
    /// Whether the type is the star projection `*`.
    pub fn is_star(&self) -> bool {
        matches!(self, Type::Parameter(parameter) if parameter.is_star())
    }

    /// The star projection `*` as a type argument.
    pub fn star() -> Type {
        Type::Parameter(TypeParameter::star())
    }

    /// The type a member declares, `self`, on a receiver whose type arguments are
    /// `arguments`, some of which may be stars (D8 of `generic-classes`): a parameter given a
    /// star reads as its bound (`Any?` without one) in an out-position (`out`, a result or a
    /// property read) and as `Nothing` in an in-position (a parameter or a property write);
    /// a function type's parameters flip the position, and a class's or an interface's
    /// arguments keep the star. Without a star it is [`Self::substitute`].
    pub fn substitute_projected(&self, arguments: &[Type], out: bool) -> Type {
        if !arguments.iter().any(Type::is_star) {
            return self.substitute(arguments);
        }
        match self {
            Type::Parameter(parameter) if parameter.is_star() => self.clone(),
            Type::Parameter(parameter) => match arguments.get(parameter.index as usize) {
                Some(argument) if argument.is_star() => {
                    if out {
                        // A star that stands for a subclass's bounded parameter carries that
                        // bound (`Pen<*>` read through its superclass `Holder<T>`).
                        match argument {
                            Type::Parameter(star) if star.upper_bound.is_some() => {
                                star.bound_type()
                            }
                            _ => parameter.bound_type().substitute(arguments),
                        }
                    } else {
                        Type::Nothing
                    }
                }
                _ => self.substitute(arguments),
            },
            Type::Nullable(inner) => inner.substitute_projected(arguments, out).nullable(),
            Type::Fn {
                params,
                ret,
                is_compose,
                receiver,
            } => Type::Fn {
                params: params
                    .iter()
                    .map(|param| param.substitute_projected(arguments, !out))
                    .collect(),
                ret: Box::new(ret.substitute_projected(arguments, out)),
                is_compose: *is_compose,
                receiver: *receiver,
            },
            _ => self.substitute(arguments),
        }
    }

    pub fn substitute(&self, arguments: &[Type]) -> Type {
        if arguments.is_empty() {
            return self.clone();
        }
        match self {
            Type::Parameter(parameter) if parameter.is_star() => self.clone(),
            Type::Parameter(parameter) => arguments
                .get(parameter.index as usize)
                .cloned()
                .unwrap_or_else(|| self.clone()),
            Type::Reference { mutable, inner } => Type::Reference {
                mutable: *mutable,
                inner: Box::new(inner.substitute(arguments)),
            },
            Type::Nullable(inner) => inner.substitute(arguments).nullable(),
            Type::Heap(inner) => Type::Heap(Box::new(inner.substitute(arguments))),
            Type::Rc(inner) => Type::Rc(Box::new(inner.substitute(arguments))),
            Type::Struct { id, arguments: own } => Type::Struct {
                id: id.clone(),
                arguments: own.iter().map(|ty| ty.substitute(arguments)).collect(),
            },
            Type::Enum { id, arguments: own } => Type::Enum {
                id: id.clone(),
                arguments: own.iter().map(|ty| ty.substitute(arguments)).collect(),
            },
            Type::Class { id, arguments: own } => Type::Class {
                id: id.clone(),
                arguments: own.iter().map(|ty| ty.substitute(arguments)).collect(),
            },
            Type::Interface { id, arguments: own } => Type::Interface {
                id: id.clone(),
                arguments: own.iter().map(|ty| ty.substitute(arguments)).collect(),
            },
            Type::Fn {
                is_compose,
                receiver,
                params,
                ret,
            } => Type::Fn {
                is_compose: *is_compose,
                receiver: *receiver,
                params: params.iter().map(|ty| ty.substitute(arguments)).collect(),
                ret: Box::new(ret.substitute(arguments)),
            },
            other => other.clone(),
        }
    }

    /// Pushes the id of every struct and enum the type mentions, function types included.
    pub fn collect_nominal_ids(&self, out: &mut Vec<NominalId>) {
        match self {
            Type::EnumClass(id) => out.push(id.clone()),
            Type::Struct { id, arguments }
            | Type::Enum { id, arguments }
            | Type::Class { id, arguments }
            | Type::Interface { id, arguments } => {
                out.push(id.clone());
                for argument in arguments {
                    argument.collect_nominal_ids(out);
                }
            }
            Type::Reference { inner, .. }
            | Type::Nullable(inner)
            | Type::Heap(inner)
            | Type::Rc(inner) => inner.collect_nominal_ids(out),
            Type::Fn { params, ret, .. } => {
                for param in params {
                    param.collect_nominal_ids(out);
                }
                ret.collect_nominal_ids(out);
            }
            _ => {}
        }
    }

    /// Whether the type mentions a type parameter anywhere, function types included.
    pub fn mentions_parameter(&self) -> bool {
        match self {
            Type::Parameter(parameter) => !parameter.is_star(),
            Type::Reference { inner, .. }
            | Type::Nullable(inner)
            | Type::Heap(inner)
            | Type::Rc(inner) => inner.mentions_parameter(),
            Type::Struct { arguments, .. }
            | Type::Enum { arguments, .. }
            | Type::Class { arguments, .. }
            | Type::Interface { arguments, .. } => arguments.iter().any(Type::mentions_parameter),
            Type::Fn { params, ret, .. } => {
                params.iter().any(Type::mentions_parameter) || ret.mentions_parameter()
            }
            _ => false,
        }
    }

    /// The type with each type parameter for which `replace` gives a type replaced by it,
    /// function types included; the others are kept.
    pub fn map_parameters(&self, replace: &dyn Fn(&TypeParameter) -> Option<Type>) -> Type {
        let map = |ty: &Type| ty.map_parameters(replace);
        match self {
            Type::Parameter(parameter) => replace(parameter).unwrap_or_else(|| self.clone()),
            Type::Reference { mutable, inner } => Type::Reference {
                mutable: *mutable,
                inner: Box::new(map(inner)),
            },
            Type::Nullable(inner) => map(inner).nullable(),
            Type::Heap(inner) => Type::Heap(Box::new(map(inner))),
            Type::Rc(inner) => Type::Rc(Box::new(map(inner))),
            Type::Struct { id, arguments } => Type::Struct {
                id: id.clone(),
                arguments: arguments.iter().map(map).collect(),
            },
            Type::Enum { id, arguments } => Type::Enum {
                id: id.clone(),
                arguments: arguments.iter().map(map).collect(),
            },
            Type::Class { id, arguments } => Type::Class {
                id: id.clone(),
                arguments: arguments.iter().map(map).collect(),
            },
            Type::Interface { id, arguments } => Type::Interface {
                id: id.clone(),
                arguments: arguments.iter().map(map).collect(),
            },
            Type::Fn {
                is_compose,
                receiver,
                params,
                ret,
            } => Type::Fn {
                is_compose: *is_compose,
                receiver: *receiver,
                params: params.iter().map(map).collect(),
                ret: Box::new(map(ret)),
            },
            other => other.clone(),
        }
    }

    /// Whether the type mentions a type parameter of a function, a struct or an enum, which
    /// is instantiated, anywhere, function types included; a class's parameters and stars,
    /// which are erased to the word, do not count (D12 of `generic-classes`).
    pub fn mentions_function_parameter(&self) -> bool {
        match self {
            Type::Parameter(parameter) => parameter.owner == ParameterOwner::Function,
            Type::Reference { inner, .. }
            | Type::Nullable(inner)
            | Type::Heap(inner)
            | Type::Rc(inner) => inner.mentions_function_parameter(),
            Type::Struct { arguments, .. }
            | Type::Enum { arguments, .. }
            | Type::Class { arguments, .. }
            | Type::Interface { arguments, .. } => {
                arguments.iter().any(Type::mentions_function_parameter)
            }
            Type::Fn { params, ret, .. } => {
                params.iter().any(Type::mentions_function_parameter)
                    || ret.mentions_function_parameter()
            }
            _ => false,
        }
    }

    /// Whether the type mentions a type parameter outside every function type: a value of it may
    /// hold a value of the parameter's type (a generic slot, D7 of `generics`).
    pub fn mentions_parameter_outside_functions(&self) -> bool {
        match self {
            Type::Parameter(parameter) => !parameter.is_star(),
            Type::Reference { inner, .. }
            | Type::Nullable(inner)
            | Type::Heap(inner)
            | Type::Rc(inner) => inner.mentions_parameter_outside_functions(),
            Type::Struct { arguments, .. }
            | Type::Enum { arguments, .. }
            | Type::Class { arguments, .. }
            | Type::Interface { arguments, .. } => arguments
                .iter()
                .any(Type::mentions_parameter_outside_functions),
            _ => false,
        }
    }

    /// The first reference the type contains outside every function type, if any: a type
    /// argument must not contain one (D7 of `generics`).
    pub fn reference_outside_functions(&self) -> Option<&Type> {
        match self {
            Type::Reference { .. } => Some(self),
            Type::Nullable(inner) | Type::Heap(inner) | Type::Rc(inner) => {
                inner.reference_outside_functions()
            }
            Type::Struct { arguments, .. }
            | Type::Enum { arguments, .. }
            | Type::Class { arguments, .. }
            | Type::Interface { arguments, .. } => {
                arguments.iter().find_map(Type::reference_outside_functions)
            }
            _ => None,
        }
    }

    /// Makes a type nullable. `Error` stays `Error`, and nullable types never nest (`T??` is
    /// `T?`).
    pub fn nullable(self) -> Type {
        match self {
            Type::Error | Type::Nullable(_) => self,
            other => Type::Nullable(Box::new(other)),
        }
    }

    /// Whether a value of `self` can be used as a value of `to` without changing its
    /// representation (D8 of `closures`): the types are equal, or differ only by `&mut T`
    /// weakening to `&T` (behind shared borrows too, inside a nullable, and in the parameters
    /// and result of a function type, contravariantly in the parameters). Compose flags must
    /// match. An error on either side converts, so earlier errors are not reported again.
    ///
    /// The type checker allows a function value other than a named function or variant
    /// constructor to convert only by this relation, and the backend lowers such a `Subtype`
    /// coercion as a plain copy.
    pub fn converts_in_place(&self, to: &Type) -> bool {
        if self == to || *self == Type::Error || *to == Type::Error {
            return true;
        }
        match (self, to) {
            // Behind a shared borrow nothing is written, so the referent may weaken too.
            (
                Type::Reference { inner, .. },
                Type::Reference {
                    mutable: false,
                    inner: target,
                },
            ) => inner.converts_in_place(target),
            (
                Type::Reference {
                    mutable: true,
                    inner,
                },
                Type::Reference {
                    mutable: true,
                    inner: target,
                },
            ) => inner.converts_in_place(target) && target.converts_in_place(inner),
            (Type::Nullable(inner), Type::Nullable(target)) => inner.converts_in_place(target),
            (Type::Heap(inner), Type::Heap(target)) | (Type::Rc(inner), Type::Rc(target)) => {
                inner.converts_in_place(target) && target.converts_in_place(inner)
            }
            (
                Type::Struct { id, arguments },
                Type::Struct {
                    id: target,
                    arguments: target_arguments,
                },
            )
            | (
                Type::Enum { id, arguments },
                Type::Enum {
                    id: target,
                    arguments: target_arguments,
                },
            )
            | (
                Type::Class { id, arguments },
                Type::Class {
                    id: target,
                    arguments: target_arguments,
                },
            )
            | (
                Type::Interface { id, arguments },
                Type::Interface {
                    id: target,
                    arguments: target_arguments,
                },
            ) => {
                // An interface value given for another interface it implements is the same
                // word (an upcast, D2 of `interfaces-and-inheritance`): a function giving a
                // `List<R>` is a function giving an `Iterable<R>`. Assignability is the
                // caller's.
                if id != target
                    && matches!(self, Type::Interface { .. })
                    && matches!(to, Type::Interface { .. })
                {
                    return true;
                }
                id == target
                    && arguments.len() == target_arguments.len()
                    && arguments
                        .iter()
                        .zip(target_arguments)
                        .all(|(a, b)| a.converts_in_place(b) && b.converts_in_place(a))
            }
            (
                // Whether either type has a receiver is ignored: `T.(A) -> R` and `(&T, A) -> R`
                // share a representation (D2 of `receiver-lambdas`).
                Type::Fn {
                    is_compose,
                    params,
                    ret,
                    ..
                },
                Type::Fn {
                    is_compose: target_compose,
                    params: target_params,
                    ret: target_ret,
                    ..
                },
            ) => {
                is_compose == target_compose
                    && params.len() == target_params.len()
                    && target_params
                        .iter()
                        .zip(params)
                        .all(|(target, param)| target.converts_in_place(param))
                    && ret.converts_in_place(target_ret)
            }
            _ => false,
        }
    }

    /// Whether the type is a keeper (D12 of `composable-arguments-outlive`), or a nullable or
    /// `Heap<T>` of one: a value that may hold the borrows of the arguments of the call that
    /// made it.
    ///
    /// Keepers are the structs `types` records as annotated `@Keeper` (D6 of
    /// `compose-library-in-prism`): a set lookup.
    pub fn contains_keeper(&self, types: &TypeTable) -> bool {
        match self {
            Type::Struct { id, .. } => types.is_keeper(id),
            Type::Nullable(inner) | Type::Heap(inner) | Type::Rc(inner) => {
                inner.contains_keeper(types)
            }
            _ => false,
        }
    }

    /// Whether values of the type have a word form, as far as the type alone says (D5 of
    /// `uniform-words`): the scalars, whose form follows their width (an immediate, or a box
    /// for a 64-bit number), a share, which is already a reference to an object, `Any` itself,
    /// and the nullable of one of these, whose `null` is the word 0. Strings, structs, enums,
    /// lists, boxes, function values, `Unit`, references and type parameters get theirs from
    /// the stage that makes them objects. The error type counts as having one, so an earlier
    /// error is not reported again. [`TypeTable::has_word_form`] is the whole rule.
    pub fn has_word_form(&self) -> bool {
        match self {
            Type::Byte
            | Type::Short
            | Type::Int
            | Type::Long
            | Type::Float
            | Type::Double
            | Type::Bool
            | Type::Char
            | Type::Rc(_)
            | Type::Class { .. }
            | Type::Interface { .. }
            | Type::EnumClass(_)
            | Type::Any
            // A string is an object (D14 of `strings-as-objects`): its word is the reference.
            | Type::String
            // A function value is a closure object (D1 of `shared-function-values`): its word
            // is the reference.
            | Type::Fn { .. }
            | Type::Error => true,
            Type::Nullable(inner) => inner.has_word_form(),
            // The runtime's arrays are the library's own representation, never a program's
            // value: no `Any` and no type argument holds one.
            Type::WordArray
            | Type::IntArray
            | Type::Unit
            | Type::Nothing
            | Type::Reference { .. }
            | Type::Heap(_)
            | Type::Struct { .. }
            | Type::Enum { .. }
            | Type::Opaque(_) => false,
            // A class's type parameter, and a function's that is a word (D4 of
            // `generic-classes`).
            Type::Parameter(parameter) => parameter.is_word,
        }
    }

    /// Whether the type is `Any` or `Any?`: a word (D4 of `uniform-words`).
    pub fn is_word(&self) -> bool {
        match self {
            Type::Any => true,
            Type::Nullable(inner) => **inner == Type::Any,
            _ => false,
        }
    }

    /// Whether the type is a function type or a nullable of one.
    pub fn is_function_value(&self) -> bool {
        match self {
            Type::Fn { .. } => true,
            Type::Nullable(inner) => matches!(**inner, Type::Fn { .. }),
            _ => false,
        }
    }

    /// Whether the type is a reference (`&T` or `&mut T`) or a nullable/box/share wrapper of one
    /// (outside function types). An owning lambda cannot capture a value whose type contains a
    /// reference (`shared-function-values` D5).
    pub fn contains_reference(&self) -> bool {
        match self {
            Type::Reference { .. } => true,
            Type::Nullable(inner) | Type::Heap(inner) | Type::Rc(inner) => {
                inner.contains_reference()
            }
            _ => false,
        }
    }
}

impl Type {
    /// Renders `expected` and `found` for a diagnostic. Nominal types show their bare names,
    /// unless both render the same, in which case each nominal type is qualified with its
    /// defining module (`a/lib::User` versus `b/lib::User`).
    pub fn render_pair(expected: &Type, found: &Type) -> (String, String) {
        let (e, f) = (expected.to_string(), found.to_string());
        if e == f && expected != found {
            (expected.qualified(), found.qualified())
        } else {
            (e, f)
        }
    }

    /// The constructor of an extension's receiver type, as `prism_abi::receiver_constructor`
    /// writes it for the same type in an ABI (`lib/team.Team`, `Int`, `Range`), so that a MIR
    /// callee finds its ABI symbol and the code generator names the extension's symbol.
    pub fn receiver_constructor(&self) -> String {
        match self {
            Type::Struct { id, .. } | Type::Enum { id, .. }
                if *id == NominalId::builtin_range() =>
            {
                "Range".to_string()
            }
            Type::Struct { id, .. }
            | Type::Enum { id, .. }
            | Type::Class { id, .. }
            | Type::Interface { id, .. }
            | Type::EnumClass(id) => format!("{}.{}", id.module, id.name),
            Type::Opaque(name) => name.clone(),
            Type::Unit => "Unit".to_string(),
            other => other.to_string(),
        }
    }

    /// Renders the type with every nominal type qualified by its defining module.
    pub fn qualified(&self) -> String {
        match self {
            Type::Struct { id, arguments }
            | Type::Enum { id, arguments }
            | Type::Class { id, arguments }
            | Type::Interface { id, arguments } => format!(
                "{}::{}{}",
                id.module,
                id.name,
                render_arguments(arguments, Type::qualified)
            ),
            Type::EnumClass(id) => format!("{}::{}", id.module, id.name),
            Type::Reference { mutable, inner } => {
                format!(
                    "{}{}",
                    if *mutable { "&mut " } else { "&" },
                    inner.qualified()
                )
            }
            Type::Nullable(inner) if needs_parentheses(inner) => {
                format!("({})?", inner.qualified())
            }
            Type::Nullable(inner) => format!("{}?", inner.qualified()),
            Type::Heap(inner) => format!("Heap<{}>", inner.qualified()),
            Type::Rc(inner) => format!("Rc<{}>", inner.qualified()),
            Type::Fn {
                is_compose,
                receiver,
                params,
                ret,
            } => render_function(*is_compose, *receiver, params, ret, Type::qualified),
            other => other.to_string(),
        }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Byte => write!(f, "Byte"),
            Type::Short => write!(f, "Short"),
            Type::Int => write!(f, "Int"),
            Type::Long => write!(f, "Long"),
            Type::Float => write!(f, "Float"),
            Type::Double => write!(f, "Double"),
            Type::Bool => write!(f, "Boolean"),
            Type::Char => write!(f, "Char"),
            Type::String => write!(f, "String"),
            Type::WordArray => write!(f, "WordArray"),
            Type::IntArray => write!(f, "IntArray"),
            Type::Unit => write!(f, "Unit"),
            Type::Nothing => write!(f, "Nothing"),
            Type::Reference { mutable, inner } => {
                if *mutable {
                    write!(f, "&mut {}", inner)
                } else {
                    write!(f, "&{}", inner)
                }
            }
            Type::Nullable(inner) if needs_parentheses(inner) => write!(f, "({})?", inner),
            Type::Nullable(inner) => write!(f, "{}?", inner),
            Type::Heap(inner) => write!(f, "Heap<{}>", inner),
            Type::Rc(inner) => write!(f, "Rc<{}>", inner),
            Type::Struct { id, arguments }
            | Type::Enum { id, arguments }
            | Type::Class { id, arguments }
            | Type::Interface { id, arguments } => write!(
                f,
                "{}{}",
                id.name,
                render_arguments(arguments, Type::to_string)
            ),
            Type::EnumClass(id) => write!(f, "{}", id.name),
            Type::Opaque(name) => write!(f, "{}", name),
            Type::Fn {
                is_compose,
                receiver,
                params,
                ret,
            } => write!(
                f,
                "{}",
                render_function(*is_compose, *receiver, params, ret, Type::to_string)
            ),
            Type::Parameter(parameter) => write!(f, "{}", parameter.name),
            Type::Any => write!(f, "Any"),
            Type::Error => write!(f, "<error>"),
        }
    }
}

/// Renders a function type as written: `compose `, then the receiver (`mut Builder.`) when it
/// has one, then its other parameters and its result.
fn render_function(
    is_compose: bool,
    receiver: bool,
    params: &[Type],
    ret: &Type,
    render: impl Fn(&Type) -> String,
) -> String {
    let mut text = String::new();
    // Kotlin's spelling, whichever the source wrote (D2 of `kotlin-spellings`).
    if is_compose {
        text.push_str("@Composable ");
    }
    let mut skipped = 0;
    if receiver {
        if let Some(Type::Reference { mutable, inner }) = params.first() {
            if *mutable {
                text.push_str("mut ");
            }
            text.push_str(&render(inner));
            text.push('.');
            skipped = 1;
        }
    }
    let rendered: Vec<String> = params.iter().skip(skipped).map(&render).collect();
    text.push_str(&format!("({}) -> {}", rendered.join(", "), render(ret)));
    text
}

/// Renders a nominal type's arguments (`<Int, String>`), or nothing when it has none.
fn render_arguments(arguments: &[Type], render: impl Fn(&Type) -> String) -> String {
    if arguments.is_empty() {
        return String::new();
    }
    let rendered: Vec<String> = arguments.iter().map(render).collect();
    format!("<{}>", rendered.join(", "))
}

/// Whether a nullable of `inner` is written with parentheses, as in source: `(&T)?` is an
/// optional borrow, while `&T?` borrows a nullable, and `(() -> T)?` is an optional function.
fn needs_parentheses(inner: &Type) -> bool {
    matches!(inner, Type::Reference { .. } | Type::Fn { .. })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference(mutable: bool, inner: Type) -> Type {
        Type::Reference {
            mutable,
            inner: Box::new(inner),
        }
    }

    fn function(params: Vec<Type>, ret: Type) -> Type {
        Type::function(false, params, ret)
    }

    /// `uniform-words` D4 and D5: `Any` is `Clone` and never `Copy`, and which types have a
    /// word form.
    #[test]
    fn any_is_clone_and_what_has_a_word_form() {
        let types = TypeTable::default();
        let nullable = |ty: Type| Type::Nullable(Box::new(ty));
        assert_eq!(Type::Any.to_string(), "Any");
        assert_eq!(nullable(Type::Any).to_string(), "Any?");
        assert_eq!(Type::Any.qualified(), "Any");
        assert_eq!(Type::Any.receiver_constructor(), "Any");
        assert!(!types.is_copy(&Type::Any) && types.is_clone(&Type::Any));
        assert!(!types.is_copy(&nullable(Type::Any)) && types.is_clone(&nullable(Type::Any)));
        assert!(Type::Any.is_word() && nullable(Type::Any).is_word());
        assert!(!Type::Int.is_word() && !nullable(Type::Int).is_word());
        assert!(!reference(false, Type::Any).is_word());

        let share = |ty: Type| Type::Rc(Box::new(ty));
        for ty in [
            Type::Int,
            Type::Double,
            Type::Bool,
            Type::Char,
            share(Type::String),
            share(share(Type::Any)),
            Type::Any,
            nullable(Type::Double),
            nullable(share(Type::Int)),
            Type::String,
            nullable(Type::String),
            function(Vec::new(), Type::Unit),
            nullable(function(Vec::new(), Type::Unit)),
        ] {
            assert!(types.has_word_form(&ty), "{}", ty);
        }
        for ty in [
            Type::Unit,
            Type::Nothing,
            Type::Heap(Box::new(Type::Int)),
            reference(false, Type::Double),
            Type::Parameter(TypeParameter {
                index: 0,
                name: "T".to_string(),
                bound: None,
                ..Default::default()
            }),
        ] {
            assert!(!types.has_word_form(&ty), "{}", ty);
        }
        // A share that may carry loans has no word form: an `Any` holds no borrow.
        let callback = share(function(Vec::new(), Type::Unit));
        assert!(callback.has_word_form());
        assert!(types.carries_loans(&callback));
        assert!(!types.has_word_form(&callback));
        assert!(!types.has_word_form(&nullable(callback)));
        assert!(!types.has_word_form(&share(Type::Heap(Box::new(function(
            Vec::new(),
            Type::Unit
        ))))));
        // A share of a plain struct or a list interface never does: nothing stored there holds a borrow.
        assert!(!types.carries_loans(&share(Type::list_of(function(Vec::new(), Type::Unit)))));
        assert!(!types.carries_loans(&Type::Any));
    }

    /// `T.(params) -> ret`, or `mut T.(params) -> ret` with `mutable`.
    fn receiver_function(mutable: bool, receiver: Type, params: Vec<Type>, ret: Type) -> Type {
        let mut all = vec![reference(mutable, receiver)];
        all.extend(params);
        Type::Fn {
            is_compose: false,
            receiver: true,
            params: all,
            ret: Box::new(ret),
        }
    }

    #[test]
    fn receiver_and_plain_function_types_convert_in_place() {
        let scope = Type::plain_struct(NominalId::new("main", "Scope"));
        let with_receiver = receiver_function(false, scope.clone(), vec![Type::Int], Type::Unit);
        let plain = function(vec![reference(false, scope.clone()), Type::Int], Type::Unit);
        // One representation: both directions, though the types differ.
        assert_ne!(with_receiver, plain);
        assert!(with_receiver.converts_in_place(&plain));
        assert!(plain.converts_in_place(&with_receiver));
        // A shared receiver may become a mutable one, never the reverse.
        let mutable = receiver_function(true, scope.clone(), vec![Type::Int], Type::Unit);
        assert!(with_receiver.converts_in_place(&mutable));
        assert!(!mutable.converts_in_place(&with_receiver));
        let plain_mutable = function(vec![reference(true, scope.clone()), Type::Int], Type::Unit);
        assert!(mutable.converts_in_place(&plain_mutable));
        assert!(!plain_mutable.converts_in_place(&with_receiver));
        // Rendering keeps the receiver as written.
        assert_eq!(with_receiver.to_string(), "Scope.(Int) -> Unit");
        assert_eq!(mutable.to_string(), "mut Scope.(Int) -> Unit");
        assert_eq!(plain.to_string(), "(&Scope, Int) -> Unit");
        assert_eq!(
            function(vec![with_receiver.clone()], Type::Unit).to_string(),
            "(Scope.(Int) -> Unit) -> Unit"
        );
        assert_eq!(with_receiver.qualified(), "main::Scope.(Int) -> Unit");
    }

    #[test]
    fn conversions_in_place() {
        let shared = reference(false, Type::Int);
        let mutable = reference(true, Type::Int);
        // Equal types and errors.
        assert!(Type::Int.converts_in_place(&Type::Int));
        assert!(Type::Error.converts_in_place(&Type::String));
        assert!(Type::String.converts_in_place(&Type::Error));
        // `&mut T` to `&T`, inside a nullable and behind shared borrows, never the reverse.
        assert!(mutable.converts_in_place(&shared));
        assert!(!shared.converts_in_place(&mutable));
        assert!(mutable
            .clone()
            .nullable()
            .converts_in_place(&shared.clone().nullable()));
        assert!(
            reference(false, mutable.clone()).converts_in_place(&reference(false, shared.clone()))
        );
        assert!(
            !reference(true, mutable.clone()).converts_in_place(&reference(true, shared.clone()))
        );
        // Steps that change a representation.
        assert!(!Type::Int.converts_in_place(&Type::Int.nullable()));
        assert!(!Type::Nothing.converts_in_place(&Type::Int));
        assert!(!Type::Heap(Box::new(Type::Int))
            .converts_in_place(&Type::Heap(Box::new(Type::Int.nullable()))));
        // Function types: contravariant parameters, covariant results, equal compose flags.
        let show = function(vec![Type::Int.nullable()], Type::Unit);
        let each = function(vec![Type::Int], Type::Unit);
        assert!(!show.converts_in_place(&each));
        assert!(
            !function(vec![], Type::Int).converts_in_place(&function(vec![], Type::Int.nullable()))
        );
        assert!(function(vec![shared.clone()], Type::Int)
            .converts_in_place(&function(vec![mutable.clone()], Type::Int)));
        assert!(!function(vec![mutable.clone()], Type::Int)
            .converts_in_place(&function(vec![shared.clone()], Type::Int)));
        assert!(
            function(vec![], mutable.clone()).converts_in_place(&function(vec![], shared.clone()))
        );
        assert!(show
            .clone()
            .nullable()
            .converts_in_place(&show.clone().nullable()));
        let composable = Type::function(true, vec![], Type::Unit);
        assert!(!composable.converts_in_place(&function(vec![], Type::Unit)));
        assert!(show.is_function_value() && show.clone().nullable().is_function_value());
        assert!(!Type::Int.is_function_value());
    }

    #[test]
    fn copy_and_clone_of_built_in_types() {
        let table = TypeTable::with_builtins();
        for ty in [Type::Int, Type::Double, Type::Bool, Type::Char, Type::Unit] {
            assert!(table.is_copy(&ty) && table.is_clone(&ty), "{}", ty);
        }
        assert!(table.is_copy(&Type::plain_struct(NominalId::builtin_range())));
        assert!(!table.is_copy(&Type::String));
        assert!(table.is_clone(&Type::String));
        assert!(table.is_clone(&Type::Heap(Box::new(Type::String))));
        assert!(!table.is_copy(&Type::Heap(Box::new(Type::Int))));
        assert!(table.is_copy(&reference(false, Type::String)));
        assert!(!table.is_copy(&reference(true, Type::Int)));
        assert!(!table.is_clone(&reference(true, Type::Int)));
        assert!(table.is_copy(&Type::Int.nullable()));
        assert!(!table.is_copy(&Type::String.nullable()));
        assert!(table.is_clone(&Type::String.nullable()));
    }

    #[test]
    fn a_restricted_table_holds_what_its_types_reach() {
        let mut table = TypeTable::with_builtins();
        let secret = NominalId::new("lib/box", "Secret");
        let holder = NominalId::new("lib/box", "Holder");
        let user = NominalId::new("lib/user", "User");
        let unrelated = NominalId::new("lib/box", "Unrelated");
        table.insert_definition(
            secret.clone(),
            TypeDef::Struct {
                parameters: Vec::new(),
                fields: vec![("n".to_string(), false, Type::Int)],
            },
        );
        table.insert_definition(
            holder.clone(),
            TypeDef::Struct {
                parameters: Vec::new(),
                fields: vec![(
                    "s".to_string(),
                    false,
                    Type::Heap(Box::new(Type::plain_struct(secret.clone()))),
                )],
            },
        );
        table.insert_definition(
            unrelated.clone(),
            TypeDef::Struct {
                parameters: Vec::new(),
                fields: Vec::new(),
            },
        );
        // A type of another module known by its marker alone keeps its marker.
        table.insert_marker(user.clone(), Some(TypeMarker::Clone), Vec::new());
        table.insert_marker(secret.clone(), Some(TypeMarker::Copy), Vec::new());
        let restricted = table.restricted_to(&[
            Type::plain_struct(holder.clone()).nullable(),
            Type::plain_struct(user.clone()),
        ]);
        assert!(restricted.definition(&holder).is_some());
        assert!(restricted.definition(&secret).is_some());
        assert_eq!(restricted.marker(&secret), Some(TypeMarker::Copy));
        assert!(restricted.definition(&user).is_none());
        assert_eq!(restricted.marker(&user), Some(TypeMarker::Clone));
        assert!(!restricted.knows(&unrelated));
        assert!(restricted.definition(&NominalId::builtin_range()).is_some());
        let mut union = TypeTable::new();
        union.extend_from(&restricted);
        union.extend_from(&table.restricted_to(&[Type::plain_struct(unrelated.clone())]));
        assert!(union.knows(&unrelated) && union.knows(&holder));
    }

    #[test]
    fn copy_and_clone_follow_markers() {
        let mut table = TypeTable::new();
        let point = NominalId::new("main", "Point");
        let user = NominalId::new("main", "User");
        let file = NominalId::new("main", "File");
        table.insert_marker(point.clone(), Some(TypeMarker::Copy), Vec::new());
        table.insert_marker(user.clone(), Some(TypeMarker::Clone), Vec::new());
        table.insert_marker(file.clone(), None, Vec::new());
        // The first marker is kept.
        table.insert_marker(file.clone(), Some(TypeMarker::Copy), Vec::new());
        assert!(table.is_copy(&Type::plain_struct(point.clone())));
        assert!(table.is_copy(&Type::plain_struct(point).nullable()));
        assert!(!table.is_copy(&Type::plain_struct(user.clone())));
        assert!(table.is_clone(&Type::plain_enum(user)));
        assert!(!table.is_clone(&Type::plain_struct(file.clone())));
        assert!(table.knows(&file));
        assert_eq!(table.marker(&file), None);
        assert!(!table.is_copy(&Type::plain_struct(NominalId::new("main", "Unknown"))));
    }

    fn parameter(index: u32, name: &str, bound: Option<TypeMarker>) -> Type {
        Type::Parameter(TypeParameter {
            index,
            name: name.to_string(),
            bound,
            ..Default::default()
        })
    }

    fn nominal(id: &NominalId, arguments: Vec<Type>) -> Type {
        Type::Struct {
            id: id.clone(),
            arguments,
        }
    }

    #[test]
    fn substitution_flattens_nullables() {
        let t = parameter(0, "T", None);
        assert_eq!(
            t.clone().nullable().substitute(&[Type::String.nullable()]),
            Type::String.nullable()
        );
        let boxed = NominalId::new("main", "Box");
        let function = Type::function(false, vec![t.clone()], nominal(&boxed, vec![t.clone()]));
        assert_eq!(
            function.substitute(&[Type::Int]).to_string(),
            "(Int) -> Box<Int>"
        );
        assert!(function.mentions_parameter());
        assert!(!function.mentions_parameter_outside_functions());
        assert!(Type::Heap(Box::new(t)).mentions_parameter_outside_functions());
    }

    #[test]
    fn list_interface_renders_substitutes_and_is_clone() {
        let table = TypeTable::with_builtins();
        let t = parameter(0, "T", None);
        let list = Type::list_of;
        assert_eq!(list(Type::Int.nullable()).to_string(), "List<Int?>");
        assert_eq!(
            list(list(Type::String)).qualified(),
            "prism/collections/list::List<prism/collections/list::List<String>>"
        );
        assert_eq!(
            list(t.clone()).receiver_constructor(),
            "prism/collections/list.List"
        );
        assert_eq!(
            list(t.clone()).substitute(&[Type::String]),
            list(Type::String)
        );
        assert!(list(t.clone()).mentions_parameter_outside_functions());
        assert!(list(reference(false, Type::Int))
            .reference_outside_functions()
            .is_some());
        // Never `Copy`; always `Clone` as a shared interface value.
        assert!(!table.is_copy(&list(Type::Int)));
        assert!(table.is_clone(&list(Type::Int)) && table.is_clone(&list(Type::String)));
        assert!(table.is_clone(&list(Type::function(false, Vec::new(), Type::Unit))));
        assert!(table.is_clone(&list(t)));
    }

    #[test]
    fn markers_of_generic_types_are_conditional() {
        let mut table = TypeTable::new();
        let pair = NominalId::new("main", "Pair");
        let handle = NominalId::new("main", "Handle");
        table.insert_marker(pair.clone(), Some(TypeMarker::Copy), vec![0, 1]);
        table.insert_marker(handle.clone(), Some(TypeMarker::Copy), Vec::new());
        let ints = nominal(&pair, vec![Type::Int, Type::Int]);
        assert!(table.is_copy(&ints) && table.is_clone(&ints));
        let strings = nominal(&pair, vec![Type::String, Type::Int]);
        assert!(!table.is_copy(&strings) && table.is_clone(&strings));
        let functions = nominal(
            &pair,
            vec![Type::function(false, Vec::new(), Type::Unit), Type::Int],
        );
        assert!(!table.is_copy(&functions) && table.is_clone(&functions));
        let opaque = nominal(&pair, vec![Type::Opaque("File".to_string()), Type::Int]);
        assert!(!table.is_clone(&opaque));
        assert!(table.is_copy(&nominal(&handle, vec![Type::String])));
        assert_eq!(
            nominal(&pair, vec![Type::Int, Type::String]).qualified(),
            "main::Pair<Int, String>"
        );
    }

    #[test]
    fn type_parameters_follow_their_bounds() {
        let table = TypeTable::new();
        let copy = parameter(0, "T", Some(TypeMarker::Copy));
        let clone = parameter(0, "T", Some(TypeMarker::Clone));
        let unbounded = parameter(0, "T", None);
        assert!(table.is_copy(&copy) && table.is_clone(&copy));
        assert!(!table.is_copy(&clone) && table.is_clone(&clone));
        assert!(!table.is_copy(&unbounded) && !table.is_clone(&unbounded));
    }

    #[test]
    fn nullable_references_and_functions_render_as_written() {
        let shared_int = Type::Reference {
            mutable: false,
            inner: Box::new(Type::Int),
        };
        assert_eq!(shared_int.clone().nullable().to_string(), "(&Int)?");
        let borrowed_nullable = Type::Reference {
            mutable: false,
            inner: Box::new(Type::Int.nullable()),
        };
        assert_eq!(borrowed_nullable.to_string(), "&Int?");
        let function = Type::function(false, vec![], Type::Int);
        assert_eq!(function.nullable().qualified(), "(() -> Int)?");
    }
}
