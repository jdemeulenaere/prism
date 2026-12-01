//! The tables of a class (D7, D8 and D10 of `interfaces-and-inheritance`): its id, the display
//! of its ancestors, its class table of slot addresses and its directory of interface tables,
//! laid out around its descriptor.
//!
//! ```text
//! D - 16 * (j + 1)    directory entry j: (interface id, address of the class's table for it)
//! D .. D + 120        the TypeDescriptor, whose word at 56 is the directory word
//! D + 120             depth (32 bits), length of the class table (32 bits)
//! D + 128 .. D + 192  display: the ids of the ancestors, root first
//! D + 192 ..          the class table, one slot address per position
//!                     then the ids of the ancestors from depth 8
//! ```
//!
//! Everything here is a function of the type table's records, which every unit that mentions
//! the class builds from the same declarations and entries, so no position is resolved at link.

use crate::symbols::function_symbol;
use prism_abi::DeterministicHasher;
use prism_typed_tree::hierarchy::{member_symbol, Implementation};
use prism_typed_tree::{DeclarationPath, NominalId, Type, TypeTable};

/// The id of the class or interface `id` (D7): the first eight bytes of the hash of its module
/// and name, never 0. The linker claims each id a unit holds (`UnitArtifact::type_claims`), so
/// two types of one program that hash alike fail the link instead of sharing an id.
pub fn type_id(id: &NominalId) -> u64 {
    let mut hasher = DeterministicHasher::new();
    hasher.write_str("type id");
    hasher.write_str(&id.module);
    hasher.write_str(&id.name);
    let fingerprint = hasher.finish();
    let value = prism_object::type_id(&fingerprint.0);
    if value == 0 {
        1
    } else {
        value
    }
}

/// The symbol of the function that implements the member keyed `key` declared by the class or
/// interface `owner`: its member function or accessor.
pub fn implementation_symbol(types: &TypeTable, owner: &NominalId, key: &str) -> String {
    let receiver = if types.is_interface(owner) {
        Type::plain_interface(owner.clone())
    } else {
        Type::plain_class(owner.clone())
    };
    let name = member_symbol(key);
    // A key that carries parameter types names an overload, whose symbol carries them too (D2
    // of `class-constructors-and-overloads`).
    let signature = types
        .declared_functions(owner, name)
        .iter()
        .find(|member| member.key == key)
        .and_then(|member| member.signature.clone());
    let path =
        DeclarationPath::extension(owner.module.clone(), receiver, name).with_signature(signature);
    function_symbol(&path)
}

/// The symbol of the member function of the class `id` annotated `@IterationList` (D11 of
/// `state-objects`), whose slot the class's descriptor names, or `None`.
pub fn iteration_list_symbol(types: &TypeTable, id: &NominalId) -> Option<String> {
    let key = types.class(id)?.iteration_list.as_ref()?;
    Some(implementation_symbol(types, id, key))
}

/// The symbol of the thunk `<class>.<member>#as(<interface>)` that the class `class` defines
/// for the member keyed `key`, which `interface` introduces in another form (D9 of
/// `generic-classes`).
pub fn thunk_symbol(class: &NominalId, key: &str, interface: &NominalId) -> String {
    let path = DeclarationPath::extension(
        class.module.clone(),
        Type::plain_class(class.clone()),
        thunk_name(
            prism_typed_tree::hierarchy::thunk_member_name(key),
            interface,
        ),
    );
    function_symbol(&path)
}

/// The name of the thunk of `member` for `interface`: `compare#as(Comparator)`.
pub fn thunk_name(member: &str, interface: &NominalId) -> String {
    format!("{}#as({})", member, interface.name)
}

/// The filler of the member keyed `key` of `interface`'s table in the class `class`: the thunk
/// of the nearest class, itself or a superclass, that joins the member's two forms for that
/// interface or one it extends (D9 of `generic-classes`), else the implementation.
fn interface_filler(
    types: &TypeTable,
    class: &NominalId,
    interface: &NominalId,
    key: &str,
) -> Filler {
    let class_impl = types.implementation(class, key);
    for ancestor in types.superclass_chain(class) {
        // When `ancestor` inherited an interface default that a subclass overrode, its thunk
        // bridged that interface default's form rather than the subclass override's.
        if &ancestor != class {
            let ancestor_impl = types.implementation(&ancestor, key);
            if matches!(
                &ancestor_impl,
                prism_typed_tree::hierarchy::Implementation::Declared(owner)
                    if types.is_interface(owner)
            ) && ancestor_impl != class_impl
            {
                continue;
            }
        }
        let Some(hierarchy) = types.class_hierarchy(&ancestor) else {
            continue;
        };
        for (joined, introducer) in &hierarchy.thunks {
            if joined == key
                && (introducer == interface
                    || types.implemented_interfaces(interface).contains(introducer))
            {
                return Filler::Slot(thunk_symbol(&ancestor, key, introducer));
            }
        }
    }
    filler(types, class, key)
}

/// What a position or an interface member is filled with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filler {
    /// The slot of a generated function.
    Slot(String),
    /// Nothing: a member of `Any` the class does not override, whose default is reached through
    /// the runtime's words until the library fills these positions.
    Empty,
}

/// The tables of one class, as its unit lays them out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassTables {
    /// The class's ancestors from the root, itself last.
    pub ancestors: Vec<NominalId>,
    /// The key and filler of each position of the class table.
    pub table: Vec<(String, Filler)>,
    /// The directory: `mask + 1` entries, each an interface or empty, indexed with `shift`.
    pub directory: Vec<Option<NominalId>>,
    pub shift: u32,
    /// The table of each interface the class implements, inherited ones included: the filler
    /// of each member in the interface's order.
    pub interface_tables: Vec<(NominalId, Vec<(String, Filler)>)>,
}

impl ClassTables {
    /// The directory word of the tables.
    pub fn directory_word(&self) -> u64 {
        prism_object::directory_word(self.shift, self.directory.len() as u64 - 1)
    }

    /// The size of the directory before the descriptor, in bytes: where the descriptor starts in
    /// the data object.
    pub fn directory_size(&self) -> usize {
        self.directory.len() * prism_object::DIRECTORY_ENTRY_SIZE
    }
}

fn filler(types: &TypeTable, class: &NominalId, key: &str) -> Filler {
    match types.implementation(class, key) {
        Implementation::Declared(owner) => Filler::Slot(implementation_symbol(types, &owner, key)),
        Implementation::Any => any_filler(key),
        Implementation::Abstract | Implementation::Ambiguous(_) => Filler::Empty,
    }
}

/// The filler of a member of `Any` a class does not override: the slot of its inherited body
/// in the library (D15).
fn any_filler(key: &str) -> Filler {
    match prism_typed_tree::hierarchy::any_default(key) {
        Some(path) => Filler::Slot(function_symbol(&path)),
        None => Filler::Empty,
    }
}

/// The smallest directory, and for it the first shift of 0, 4, ..., 60, that puts the `ids` in
/// distinct entries (D8): its entries and its shift.
fn directory(interfaces: &[(NominalId, u64)]) -> (Vec<Option<NominalId>>, u32) {
    let mut size = interfaces.len().max(1).next_power_of_two();
    loop {
        let mask = size as u64 - 1;
        for shift in (0..64).step_by(4) {
            let mut entries: Vec<Option<NominalId>> = vec![None; size];
            let distinct = interfaces.iter().all(|(interface, id)| {
                let index = ((id >> shift) & mask) as usize;
                if entries[index].is_some() {
                    return false;
                }
                entries[index] = Some(interface.clone());
                true
            });
            if distinct {
                return (entries, shift);
            }
        }
        size *= 2;
    }
}

/// The tables of the class `id`, from the type table's records.
pub fn class_tables(types: &TypeTable, id: &NominalId) -> ClassTables {
    let mut ancestors = types.superclass_chain(id);
    ancestors.reverse();
    let table = types
        .class_table(id)
        .into_iter()
        .map(|position| {
            let filler = match position.implementation {
                Implementation::Declared(owner) => {
                    Filler::Slot(implementation_symbol(types, &owner, &position.key))
                }
                Implementation::Any => any_filler(&position.key),
                _ => Filler::Empty,
            };
            (position.key, filler)
        })
        .collect();
    let interfaces: Vec<NominalId> = types.implemented_interfaces(id).into_iter().collect();
    let ids: Vec<(NominalId, u64)> = interfaces
        .iter()
        .map(|interface| (interface.clone(), type_id(interface)))
        .collect();
    let (directory, shift) = directory(&ids);
    let interface_tables = interfaces
        .iter()
        .map(|interface| {
            let members = types
                .interface_table(interface)
                .into_iter()
                .map(|key| {
                    let filler = interface_filler(types, id, interface, &key);
                    (key, filler)
                })
                .collect();
            (interface.clone(), members)
        })
        .collect();
    ClassTables {
        ancestors,
        table,
        directory,
        shift,
        interface_tables,
    }
}

/// The tables fingerprint of the class `id` (D20 of `interfaces-and-inheritance`), and the
/// symbols that fill its tables, in name order: a function of the type table's records, which
/// covers the superclass, the ancestors, every position of the class table and of each
/// interface table with its key and its filler, which members of `Any` the class overrides
/// and the member that gives the list its loops walk (the descriptor's entries, D11 of
/// `state-objects`). An abstract class has one too, for its subclasses' sake: its tables are
/// the prefix of theirs.
pub fn tables_fingerprint(
    types: &TypeTable,
    id: &NominalId,
) -> (prism_abi::ContentHash, Vec<String>) {
    let tables = class_tables(types, id);
    let mut hasher = DeterministicHasher::new();
    hasher.write_str("class tables");
    hasher.write_u64(tables.ancestors.len() as u64);
    for ancestor in &tables.ancestors {
        hasher.write_u64(type_id(ancestor));
    }
    let mut fillers = std::collections::BTreeSet::new();
    let mut position = |hasher: &mut DeterministicHasher, key: &str, filler: &Filler| {
        hasher.write_str(key);
        match filler {
            Filler::Slot(symbol) => {
                hasher.write_u8(1);
                hasher.write_str(symbol);
                fillers.insert(symbol.clone());
            }
            Filler::Empty => hasher.write_u8(0),
        }
    };
    hasher.write_u64(tables.table.len() as u64);
    for (key, filler) in &tables.table {
        position(&mut hasher, key, filler);
    }
    hasher.write_u64(tables.interface_tables.len() as u64);
    for (interface, members) in &tables.interface_tables {
        hasher.write_u64(type_id(interface));
        hasher.write_u64(members.len() as u64);
        for (key, filler) in members {
            position(&mut hasher, key, filler);
        }
    }
    for key in prism_typed_tree::hierarchy::ANY_MEMBERS {
        let overridden = matches!(types.implementation(id, key), Implementation::Declared(_));
        hasher.write_u8(u8::from(overridden));
    }
    match iteration_list_symbol(types, id) {
        Some(symbol) => {
            hasher.write_u8(1);
            hasher.write_str(&symbol);
            fillers.insert(symbol);
        }
        None => hasher.write_u8(0),
    }
    (hasher.finish(), fillers.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// code-generation: "Positions do not follow declaration order".
    #[test]
    fn positions_do_not_follow_declaration_order() {
        use prism_typed_tree::{ClassDef, ClassHierarchy, TableMember};
        let id = |name: &str| NominalId::new("main", name);
        let member = |key: &str| TableMember {
            key: key.to_string(),
            has_body: true,
            is_open: true,
            is_override: false,
            parameters: prism_typed_tree::Signature {
                parameters: Vec::new(),
                vararg: None,
            },
            signature: None,
        };
        let overriding = |key: &str| TableMember {
            is_override: true,
            ..member(key)
        };
        let mut types = TypeTable::new();
        let class = |superclass: Option<&str>, members: Vec<TableMember>| ClassDef {
            hierarchy: ClassHierarchy {
                superclass: superclass.map(id),
                is_open: true,
                members,
                ..Default::default()
            },
            ..Default::default()
        };
        // Sorted by key, as a record keeps them: `zeta` is declared first in the source.
        types.insert_class(
            id("A"),
            class(None, vec![member("alpha()"), member("zeta()")]),
        );
        types.insert_class(
            id("B"),
            class(Some("A"), vec![member("beta()"), overriding("zeta()")]),
        );
        let slots = |class: &str| -> Vec<String> {
            class_tables(&types, &id(class))
                .table
                .into_iter()
                .skip(3)
                .map(|(_, filler)| match filler {
                    Filler::Slot(symbol) => symbol,
                    Filler::Empty => "<empty>".to_string(),
                })
                .collect()
        };
        assert_eq!(slots("A"), vec!["main::main.A.alpha", "main::main.A.zeta"]);
        assert_eq!(
            slots("B"),
            vec![
                "main::main.A.alpha",
                "main::main.B.zeta",
                "main::main.B.beta"
            ]
        );
    }

    /// `state-objects` D11: the member that gives the list a loop walks is a descriptor entry
    /// the tables fingerprint covers, so a class that gains or loses it changes its tables,
    /// which a reload answers by running `main` again (hot-reload, "A Reload That Changes a
    /// Class's Tables Runs main Again"), and its slot is one of the class's fillers.
    #[test]
    fn the_iteration_entry_is_part_of_the_tables() {
        use prism_typed_tree::ClassDef;
        let id = NominalId::new("main", "Items");
        let fingerprint = |iteration_list: Option<&str>| {
            let mut types = TypeTable::new();
            types.insert_class(
                id.clone(),
                ClassDef {
                    iteration_list: iteration_list.map(str::to_string),
                    ..Default::default()
                },
            );
            tables_fingerprint(&types, &id)
        };
        let (plain, plain_fillers) = fingerprint(None);
        let (listed, listed_fillers) = fingerprint(Some("list()"));
        assert_ne!(plain, listed);
        assert_ne!(listed, fingerprint(Some("items()")).0);
        assert!(!plain_fillers.iter().any(|symbol| symbol.ends_with(".list")));
        assert!(listed_fillers.contains(&"main::main.Items.list".to_string()));
    }

    #[test]
    fn a_directory_of_several_interfaces() {
        let interfaces: Vec<(NominalId, u64)> = (0..5)
            .map(|index| {
                let id = NominalId::new("main", format!("I{}", index));
                let value = type_id(&id);
                (id, value)
            })
            .collect();
        let (entries, shift) = directory(&interfaces);
        assert!(entries.len() >= 5 && entries.len().is_power_of_two());
        let mask = entries.len() as u64 - 1;
        for (interface, id) in &interfaces {
            let index = ((id >> shift) & mask) as usize;
            assert_eq!(entries[index].as_ref(), Some(interface));
        }
        // No interface: one empty entry.
        assert_eq!(directory(&[]), (vec![None], 0));
    }

    #[test]
    fn comparable_interface_id_matches_prism_object() {
        let id = type_id(&NominalId::new(
            prism_object::COMPARABLE_MODULE,
            prism_object::COMPARABLE_NAME,
        ));
        assert_eq!(
            id,
            prism_object::COMPARABLE_INTERFACE_ID,
            "COMPARABLE_INTERFACE_ID should be 0x{:016x}",
            id
        );
    }

    #[test]
    fn kproperty_interface_id_matches_prism_object() {
        let id = type_id(&NominalId::new(
            prism_object::KPROPERTY_MODULE,
            prism_object::KPROPERTY_NAME,
        ));
        assert_eq!(
            id,
            prism_object::KPROPERTY_INTERFACE_ID,
            "KPROPERTY_INTERFACE_ID should be 0x{:016x}",
            id
        );
    }

    #[test]
    fn exception_class_ids_match_prism_object() {
        use prism_object::exception_ids;
        let expected = [
            ("Throwable", exception_ids::THROWABLE),
            ("Exception", exception_ids::EXCEPTION),
            ("RuntimeException", exception_ids::RUNTIME_EXCEPTION),
            ("Error", exception_ids::ERROR),
            (
                "IllegalArgumentException",
                exception_ids::ILLEGAL_ARGUMENT_EXCEPTION,
            ),
            (
                "IllegalStateException",
                exception_ids::ILLEGAL_STATE_EXCEPTION,
            ),
            (
                "IndexOutOfBoundsException",
                exception_ids::INDEX_OUT_OF_BOUNDS_EXCEPTION,
            ),
            (
                "NullPointerException",
                exception_ids::NULL_POINTER_EXCEPTION,
            ),
            ("ClassCastException", exception_ids::CLASS_CAST_EXCEPTION),
            ("ArithmeticException", exception_ids::ARITHMETIC_EXCEPTION),
            (
                "NoSuchElementException",
                exception_ids::NO_SUCH_ELEMENT_EXCEPTION,
            ),
            (
                "ConcurrentModificationException",
                exception_ids::CONCURRENT_MODIFICATION_EXCEPTION,
            ),
            (
                "UnsupportedOperationException",
                exception_ids::UNSUPPORTED_OPERATION_EXCEPTION,
            ),
            (
                "NumberFormatException",
                exception_ids::NUMBER_FORMAT_EXCEPTION,
            ),
            (
                "UninitializedPropertyAccessException",
                exception_ids::UNINITIALIZED_PROPERTY_ACCESS_EXCEPTION,
            ),
            ("NotImplementedError", exception_ids::NOT_IMPLEMENTED_ERROR),
            ("AssertionError", exception_ids::ASSERTION_ERROR),
        ];
        let mut mismatches = Vec::new();
        for (name, pinned) in expected {
            let computed = type_id(&NominalId::new(prism_object::THROWABLE_MODULE, name));
            if computed != pinned {
                mismatches.push(format!(
                    "{}: 0x{:016x} (got 0x{:016x})",
                    name, computed, pinned
                ));
            }
        }
        assert!(
            mismatches.is_empty(),
            "mismatched exception class ids:\n{}",
            mismatches.join("\n")
        );
    }
}
