//! `prism-codegen`: the Tier 1 backend, which compiles the elaborated MIR of each file into native
//! code in memory with Cranelift and links the files of a program through a function table (the
//! `code-generation` spec; D1 of `codegen-core`).

mod adapters;
pub mod artifact;
pub mod contract;
pub(crate) mod data_class_tables;
pub(crate) mod data_classes;
pub mod dump;
pub mod entry;
mod equality;
pub mod error;
mod errors;
pub mod externals;
pub mod glue;
pub mod instances;
pub mod isa;
pub mod layout;
pub mod link;
mod lower;
pub mod program;
pub mod reload;
pub mod representation;
mod shadow;
pub mod supported;
pub mod symbols;
pub mod tables;
pub mod unit;
mod variables;
mod word;

#[cfg(test)]
mod counts_tests;
#[cfg(test)]
mod lowering_tests;
#[cfg(test)]
mod reload_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod unwind_tests;

pub use artifact::{requirement_module, UnitArtifact};
pub use dump::{dump_file, dump_instances, DumpError, InstanceDumpError};
pub use entry::find_main;
pub use error::{BackendError, CodegenError, CodegenErrorKind};
pub use externals::{register_foreign_functions, ForeignFunction};
pub use instances::{
    build_instance_unit, check_instances, collect_instances, plan_instances, InstanceError,
    InstanceUnit, PlannedInstance,
};
pub use layout::{dump_layouts, Layout, LayoutTable};
pub use link::{compiled_code_bytes, FunctionTable, Linker, SlotChange, ValueKeys, ValueTable};
pub use program::{Program, RunningProgram, PROGRAM_STACK_SIZE};
pub use reload::{LiveProgram, PreparedReload, ReloadWrites, SlotKind};
pub use shadow::{external_raises, record_candidates, record_candidates_with_counts};
pub use supported::check_file;
pub use unit::CodeUnit;
