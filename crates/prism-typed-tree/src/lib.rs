//! `prism-typed-tree`: the type checker's output for one file.
//!
//! The typed tree records every decision the type checker makes about a body (what each name
//! refers to, the type of every expression, which argument fills which parameter, and every
//! implicit move, copy, borrow and conversion), so that later stages never re-derive one. See
//! the `typed-tree` spec, and [`tree`] for the invariants the tree carries.

pub mod arena;
pub mod classes;
pub mod dump;
pub mod hierarchy;
pub mod instantiation;
pub mod layered;
pub mod tree;
pub mod types;
pub mod validate;

pub use arena::{Arena, ArenaId, BodyId, ExpressionId, LocalId, StatementId};
pub use hierarchy::{ClassHierarchy, InterfaceDef, Position, TableMember};
pub use tree::*;
pub use types::{
    ClassDef, DataClassDef, EnumClassDef, NominalId, NominalMarker, ParameterKind, ParameterOwner,
    Type, TypeDef, TypeParameter, TypeTable, BUILTIN_MODULE,
};
pub use validate::foreign_parameters;
