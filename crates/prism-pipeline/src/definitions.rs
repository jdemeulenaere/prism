//! The definitions of a program's structs and enums, as Phase 1a builds them, and the type table
//! an instance's unit is built over (D13 of `instance-cache`).

use prism_abi::AbiTypeDefinition;
use prism_typed_tree::TypeTable;
use std::collections::HashMap;

/// The definition of every struct and enum of a program, private ones included, by defining
/// module and name, as Phase 1a builds them (`extract_abis`).
pub type ProgramDefinitions = HashMap<(String, String), AbiTypeDefinition>;

/// The type table of every struct and enum of the program, converted from its Phase 1a
/// definitions as an importer converts them, with the MIR's built-in `Range` (D13 of
/// `instance-cache`). Every [`NominalId`] has one definition per program, so this table agrees
/// with every file's on every type both hold.
pub fn program_types(definitions: &ProgramDefinitions) -> TypeTable {
    let mut types = TypeTable::with_builtins();
    let mut sorted: Vec<&AbiTypeDefinition> = definitions.values().collect();
    sorted.sort_by(|a, b| (&a.module, &a.name).cmp(&(&b.module, &b.name)));
    for definition in sorted {
        let (equality, drop_hook, clone_hook, keeper) = (
            definition.equality,
            definition.drop_hook,
            definition.clone_hook,
            definition.keeper,
        );
        let interface = match &definition.members {
            prism_abi::AbiTypeMembers::Class(class) if class.kind.is_interface() => {
                Some(prism_typechecker::types::interface_from_abi(class))
            }
            _ => None,
        };
        // A class's record says that its definition is the contents of a class, as another
        // file sees them (D18 of `classes`).
        let class = prism_typechecker::types::class_definition_from_abi(definition);
        let enum_class = definition.enum_class.clone();
        let (id, definition, marker) =
            prism_typechecker::types::type_definition_from_abi(definition);
        let is_interface = interface.is_some();
        if let Some(interface) = interface {
            types.insert_interface(id.clone(), interface);
        } else if let Some(class) = class {
            types.insert_class(id.clone(), class);
        }
        // An enum class's record (D9 of `data-enum-sealed`).
        if let Some(qualified_name) = enum_class {
            types.insert_enum_class(
                id.clone(),
                prism_typed_tree::EnumClassDef { qualified_name },
            );
        }
        // A type's `equals` operator is part of its definition, which the equality glue of an
        // instance whose type argument is the type calls (D6 of `operator-conventions`).
        if equality {
            types.insert_equality_operator(id.clone());
        }
        // A type's hooks are part of its definition (D10 of `drop-and-clone-hooks`).
        if drop_hook {
            types.insert_drop_hook(id.clone());
        }
        if clone_hook {
            types.insert_clone_hook(id.clone());
        }
        // So is the keeper annotation (D12 of `compose-library-in-prism`).
        if keeper {
            types.insert_keeper(id.clone());
        }
        types.insert_marker(id.clone(), marker.marker, marker.parameters);
        if !is_interface {
            types.insert_definition(id, definition);
        }
    }
    // The keys of overloaded members follow from the hierarchy, as every importer gives them
    // (D2 of `class-constructors-and-overloads`).
    types.assign_all_member_keys();
    prism_mir::mir_type_table(&types)
}
