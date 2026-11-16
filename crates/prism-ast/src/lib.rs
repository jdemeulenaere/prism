//! `prism-ast`: Abstract Syntax Tree definitions for the Prism language.
//!
//! Conforms strictly to the architectural invariants documented in `openspec/specs/system-invariants/spec.md`
//! and syntax specifications in `openspec/specs/syntax/spec.md`.

pub mod class;
pub mod data_class;
pub mod decl;
pub mod defaults;
pub mod enum_class;
pub mod expr;
pub mod module;
pub mod object;
pub mod span;
pub mod statement;
pub mod types;

pub use class::*;
pub use decl::*;
pub use defaults::*;
pub use enum_class::{EnumEntry, GENERATED_ANNOTATION, LIST_BUILDER};
pub use expr::*;
pub use module::*;
pub use object::ObjectKind;
pub use span::*;
pub use statement::*;
pub use types::*;
