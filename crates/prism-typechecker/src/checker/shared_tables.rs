//! The member files' definitions, ingested once per process (D26 of `kotlin-collections`).
//!
//! Every workspace file that can name a collection reads the six declaration member files of
//! D-021, whose twelve interfaces are the same for every such file. Their ABIs are ingested
//! once, by a checker of no file, and the overrides among them given their forms as a file
//! gives an import's (task 10.1 of `generic-classes`); the tables that ingestion wrote are then
//! frozen into [`SharedMemberTables`], which [`crate::members::MemberScope`] holds and every
//! file's checker installs below its own entries: a pointer copy per table, in place of the
//! ingestion (about 1.0 M instructions a file, and 0.4 M of override forms) it replaces.
//!
//! What the tables hold is what a file's own ingestion would have written, so a file sees the
//! same names, the same definitions and the same forms, and whatever it declares or imports is
//! recorded above them as before: a name it declares or imports hides a built-in one (the
//! scope's built-in layer is the lowest), and an import's view of an interface the tables
//! hold is skipped as a file skipped it after its own ingestion. The ingestion is the same for
//! every workspace file only because each of the ABIs' declarations is public, which is
//! checked: a member file that declares anything else gives no shared tables, and each file
//! ingests the ABIs itself, as before. So does a set of ABIs whose ingestion writes a table
//! that is not layered (an extension, an intrinsic, a field's default), which the frozen
//! checker is checked for.

use super::{classes::ClassInfo, TypeChecker};
use crate::scope::Symbol;
use crate::types::{NominalId, Type};
use prism_abi::{ExportedSymbol, FileAbi};
use prism_typed_tree::layered::{LayeredHashMap, LayeredHashSet};
use prism_typed_tree::{DeclarationPath, TypeTable};
use std::collections::HashMap;
use std::sync::Arc;

/// The tables a checker wrote when it ingested the declaration member files' ABIs, frozen:
/// shared by every workspace file's checker of a process, never written.
#[derive(Debug)]
pub struct SharedMemberTables {
    types: TypeTable,
    classes: LayeredHashMap<NominalId, ClassInfo>,
    seen_nominals: LayeredHashMap<String, Vec<NominalId>>,
    exported_nominals: LayeredHashSet<NominalId>,
    receiver_names: LayeredHashSet<String>,
    setter_names: LayeredHashSet<String>,
    track_caller: LayeredHashSet<DeclarationPath>,
    override_forms_given: LayeredHashSet<NominalId>,
    written_views: LayeredHashMap<DeclarationPath, Type>,
    overloaded_member_names: LayeredHashSet<String>,
    built_ins: Arc<HashMap<String, Symbol>>,
}

/// Whether every declaration `abi` exports, and every definition it records, is public: what
/// makes its ingestion the same for every workspace file, whatever its package.
fn declares_public_only(abi: &FileAbi) -> bool {
    let public = |visibility: &prism_ast::Visibility| *visibility == prism_ast::Visibility::Public;
    abi.symbols.iter().all(|symbol| match symbol {
        ExportedSymbol::Function { visibility, .. }
        | ExportedSymbol::ExtensionProperty { visibility, .. }
        | ExportedSymbol::Struct { visibility, .. }
        | ExportedSymbol::Enum { visibility, .. }
        | ExportedSymbol::Var { visibility, .. }
        | ExportedSymbol::Class { visibility, .. } => public(visibility),
    }) && abi
        .type_definitions
        .iter()
        // A class or interface reached through a signature is recorded as a private type's,
        // the same for every file; a struct or an enum would be recorded for its layout.
        .all(|definition| matches!(definition.members, prism_abi::AbiTypeMembers::Class(_)))
}

impl SharedMemberTables {
    /// The tables of the declaration member files whose ABIs are `abis`, in the order a file
    /// ingests them, or `None` when their ingestion depends on the file or writes a table that
    /// is not layered: each file then ingests them itself.
    pub(crate) fn build(abis: &[FileAbi]) -> Option<SharedMemberTables> {
        if !abis.iter().all(declares_public_only) {
            return None;
        }
        let mut checker = TypeChecker::new(None, "<member files>");
        for abi in abis {
            checker.ingest_built_in_abi(abi);
        }

        // What a file does with the classes it was given before its own
        // (`register_class_members`): their members keyed as their records key them, then
        // their overrides given their forms; the same for every file, since the classes'
        // supertypes are among them.
        checker.finish_member_keys(&[]);
        let mut ids: Vec<NominalId> = checker.classes.keys().cloned().collect();
        ids.sort();
        for id in &ids {
            checker.give_override_forms(id);
        }
        if !checker.wrote_layered_tables_only() {
            return None;
        }
        Some(SharedMemberTables {
            types: std::mem::take(&mut checker.types).frozen(),
            classes: std::mem::take(&mut checker.classes).frozen(),
            seen_nominals: std::mem::take(&mut checker.seen_nominals).frozen(),
            exported_nominals: std::mem::take(&mut checker.exported_nominals).frozen(),
            receiver_names: std::mem::take(&mut checker.receiver_names).frozen(),
            setter_names: std::mem::take(&mut checker.setter_names).frozen(),
            track_caller: std::mem::take(&mut checker.track_caller).frozen(),
            override_forms_given: std::mem::take(&mut checker.override_forms_given).frozen(),
            written_views: std::mem::take(&mut checker.written_views).frozen(),
            overloaded_member_names: std::mem::take(&mut checker.overloaded_member_names).frozen(),
            built_ins: Arc::clone(checker.env.built_ins()),
        })
    }
}

impl TypeChecker {
    /// Installs the shared tables `shared` below this checker's own, in place of ingesting the
    /// declaration member files: a pointer copy per table. The checker must be new.
    pub(crate) fn install_shared_tables(&mut self, shared: &SharedMemberTables) {
        self.types = shared.types.clone();
        self.classes = shared.classes.clone();
        self.seen_nominals = shared.seen_nominals.clone();
        self.exported_nominals = shared.exported_nominals.clone();
        self.receiver_names = shared.receiver_names.clone();
        self.setter_names = shared.setter_names.clone();
        self.track_caller = shared.track_caller.clone();
        self.override_forms_given = shared.override_forms_given.clone();
        self.written_views = shared.written_views.clone();
        self.overloaded_member_names = shared.overloaded_member_names.clone();
        self.env.set_built_ins(Arc::clone(&shared.built_ins));
    }

    /// Whether ingesting wrote nothing but the tables [`SharedMemberTables`] holds, the
    /// modules a file imports and the scope's built-in names: every other table a file's
    /// ingestion can write is as a new checker has it.
    fn wrote_layered_tables_only(&self) -> bool {
        self.errors.is_empty()
            && self.extension_keys.is_empty()
            && self.overloaded_extensions.is_empty()
            && self.imported_extensions.is_empty()
            && self.members.is_empty()
            && self.intrinsic_functions.is_empty()
            && self.externals.is_empty()
            && self.fact_functions.is_empty()
            && self.drives_composition.is_empty()
            && self.observable_read.is_empty()
            && self.constants.is_empty()
            && self.field_visibilities.is_empty()
            && self.field_defaults.is_empty()
            && self.variant_owners.is_empty()
            && self.hidden_member_signatures.is_empty()
            && self.hidden_operator_members.is_empty()
            && self.private_to_this.is_empty()
            && self.pending_thunks.is_empty()
            && self.delegation_targets.is_empty()
            && self.env.is_empty_but_built_ins()
    }
}
