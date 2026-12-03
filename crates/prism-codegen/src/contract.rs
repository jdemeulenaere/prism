//! Type fingerprints and slot contracts (D5 and D6 of `hot-reload`).
//!
//! A **type fingerprint** is a structural BLAKE3 hash of a type: scalars, `String` and `Range`
//! by tag, references, nullables, boxes and lists by tag and contents, function types by their
//! parameters, result and compose flag, and structs and enums by qualified name, marker, type
//! arguments, and their fields' or variants' names and fingerprints in declaration order, with
//! type arguments substituted. A definition that reaches itself (through a box or a list) is hashed with a
//! back-reference to its position on the stack of definitions being hashed, so cycles end. Two
//! types with the same fingerprint have the same layout and the same drop, clone and equality
//! behaviour, and every [`prism_typed_tree::NominalId`] has one definition per program, so the
//! same type has the same fingerprint in every unit.
//!
//! A **slot contract** is what a slot's code expects of its callers: its kind, its parameter
//! and result fingerprints, and for closure code its captures with their modes, fingerprints
//! and paths (`t.id`), and how its environment is held. A reload repoints a slot only to code of the same contract;
//! code of a different contract gets a new slot ([`crate::link::FunctionTable::slot_for`]).
//!
//! Fingerprints are memoized per unit, so a unit's contracts cost time linear in the
//! definitions its signatures reach.

use crate::layout::EnvironmentKind;
use prism_abi::{ContentHash, DeterministicHasher};
use prism_mir::{Body, BodyOwner, CaptureMode, LocalId};
use prism_typed_tree::{NominalId, Type, TypeDef, TypeTable};
use std::collections::HashMap;

/// The fingerprints of the types of one unit, over its type table, memoized.
///
/// A fingerprint depends only on the type, never on which types were fingerprinted before it,
/// so the same type has the same fingerprint in every unit and in every version of a unit.
/// The two memos therefore hold different things: `fingerprints` the fingerprint of each type
/// asked for, and `definitions` the hash of each definition, which a fingerprint embeds.
pub struct TypeFingerprints<'t> {
    types: &'t TypeTable,
    /// The fingerprint of each type [`TypeFingerprints::fingerprint`] computed.
    fingerprints: HashMap<Type, ContentHash>,
    /// The hash of each definition computed so far that does not depend on where it is reached
    /// from, with the definitions on the cycles it reaches.
    definitions: HashMap<Frame, DefinitionHash>,
}

/// A struct or enum with its type arguments: an entry of the stack of definitions being
/// hashed, and the key of a definition's hash.
type Frame = (NominalId, Vec<Type>);

/// The memoized hash of a definition.
struct DefinitionHash {
    hash: ContentHash,
    /// The definitions on the cycles the definition reaches, itself included when it reaches
    /// itself. The hash holds where none of them is being hashed: reached from one of them, the
    /// definition would refer back to it instead of hashing it again.
    cycles: Vec<Frame>,
}

impl<'t> TypeFingerprints<'t> {
    pub fn new(types: &'t TypeTable) -> Self {
        Self {
            types,
            fingerprints: HashMap::new(),
            definitions: HashMap::new(),
        }
    }

    /// The fingerprint of `ty`.
    pub fn fingerprint(&mut self, ty: &Type) -> ContentHash {
        if let Some(hash) = self.fingerprints.get(ty) {
            return *hash;
        }
        let mut hasher = DeterministicHasher::new();
        hasher.write_str("type");
        let mut stack: Vec<Frame> = Vec::new();
        let mut cycles: Vec<Frame> = Vec::new();
        self.hash_type(ty, &mut stack, &mut cycles, &mut hasher);
        let hash = hasher.finish();
        self.fingerprints.insert(ty.clone(), hash);
        hash
    }

    /// The fingerprint of `ty` as the program wrote it, before its class types were lowered:
    /// its representation's fingerprint and, when it names a class or an interface, its
    /// qualified text, which holds the interfaces' identities and every type argument that
    /// the representation forgets (`MutableState<Int>` and `MutableState<String>` are both a
    /// word). A remembered value's slot is described by it, so a reload that changes the
    /// value's type arguments resets the slot (`compose`, "State Whose Type Changed Is
    /// Reset"), and a slot contract covers it (`hot-reload`, "Slots Record the Contract of
    /// Their Code").
    pub fn written_fingerprint(&mut self, ty: &Type) -> ContentHash {
        if !ty.mentions_class() {
            return self.fingerprint(ty);
        }
        let representation = self.fingerprint(&ty.lowered_classes());
        let mut hasher = DeterministicHasher::new();
        hasher.write_str("written");
        hasher.write_hash(&representation);
        hasher.write_str(&ty.qualified());
        hasher.finish()
    }

    /// The runtime type-test fingerprint of a canonical function type `ty` (D1 of
    /// `shared-function-values`): preserves written interface and class nominal identities (so
    /// `(Foo) -> Int`, `(Bar) -> Int`, and `(Any) -> Int` are distinct), erases generic
    /// class/interface arguments in covariant positions (so `() -> List<String>` matches
    /// `is () -> List<*>`), and preserves concrete vs `*` arguments in contravariant positions
    /// (so `(List<String>) -> Int` never falsely matches `is (List<*>) -> Int`, while an actual
    /// `(List<*>) -> Int` closure does).
    pub fn function_type_fingerprint(&mut self, ty: &Type) -> ContentHash {
        let erased = self.erased_function_type(ty, true);
        if !erased.mentions_class() {
            return self.fingerprint(&erased);
        }
        let representation = self.fingerprint(&erased.lowered_classes());
        let mut hasher = DeterministicHasher::new();
        hasher.write_str("fn-written");
        hasher.write_hash(&representation);
        hasher.write_str(&erased.qualified());
        hasher.finish()
    }

    /// Normalizes a function type for runtime type-test fingerprinting respecting variance:
    /// - In covariant positions (`covariant == true`, such as a function's return type), strips
    ///   generic arguments from `Class` and `Interface` mentions so `() -> List<String>` matches
    ///   `() -> List<*>`.
    /// - In contravariant / invariant positions (`covariant == false`, such as a function's
    ///   parameter or receiver types), keeps concrete generic arguments distinct from `*` so
    ///   `(List<String>) -> Int` and `(MutableState<Int>) -> Unit` never match `(List<*>) -> Int`
    ///   or `(MutableState<*>) -> Unit`.
    /// - Converts lowered `Rc<Struct(C)>` classes back to `Class(C)` and normalizes `Fn`
    ///   receiver/kinds.
    fn erased_function_type(&self, ty: &Type, covariant: bool) -> Type {
        match ty {
            Type::Nullable(inner) => {
                Type::Nullable(Box::new(self.erased_function_type(inner, covariant)))
            }
            Type::Reference { mutable, inner } => Type::Reference {
                mutable: *mutable,
                inner: Box::new(self.erased_function_type(inner, !*mutable && covariant)),
            },
            Type::Heap(inner) => Type::Heap(Box::new(self.erased_function_type(inner, false))),
            Type::Rc(inner) => match inner.as_ref() {
                Type::Struct { id, .. } if self.types.is_class(id) => Type::Class {
                    id: id.clone(),
                    arguments: Vec::new(),
                },
                other => Type::Rc(Box::new(self.erased_function_type(other, false))),
            },
            Type::Struct { id, arguments } => Type::Struct {
                id: id.clone(),
                arguments: arguments
                    .iter()
                    .map(|arg| self.erased_function_type(arg, false))
                    .collect(),
            },
            Type::Enum { id, arguments } => Type::Enum {
                id: id.clone(),
                arguments: arguments
                    .iter()
                    .map(|arg| self.erased_function_type(arg, false))
                    .collect(),
            },
            Type::Class { id, arguments } => Type::Class {
                id: id.clone(),
                arguments: if covariant {
                    Vec::new()
                } else {
                    arguments
                        .iter()
                        .map(|arg| self.erased_function_type(arg, false))
                        .collect()
                },
            },
            Type::Interface { id, arguments } => Type::Interface {
                id: id.clone(),
                arguments: if covariant {
                    Vec::new()
                } else {
                    arguments
                        .iter()
                        .map(|arg| self.erased_function_type(arg, false))
                        .collect()
                },
            },
            Type::Fn {
                is_compose,
                params,
                ret,
                ..
            } => Type::Fn {
                is_compose: *is_compose,
                receiver: false,
                params: params
                    .iter()
                    .map(|param| self.erased_function_type(param, !covariant))
                    .collect(),
                ret: Box::new(self.erased_function_type(ret, covariant)),
            },
            Type::Parameter(parameter) if parameter.is_class_parameter() => {
                Type::Nullable(Box::new(Type::Any))
            }
            other => other.clone(),
        }
    }

    /// Writes `ty` into `hasher`, and returns the lowest position of `stack` it refers back to,
    /// or `usize::MAX` when it refers to no definition being hashed. Adds to `cycles` the
    /// definitions on the cycles it reaches.
    fn hash_type(
        &mut self,
        ty: &Type,
        stack: &mut Vec<Frame>,
        cycles: &mut Vec<Frame>,
        hasher: &mut DeterministicHasher,
    ) -> usize {
        let tag = |hasher: &mut DeterministicHasher, tag: u8| {
            hasher.write_u8(tag);
            usize::MAX
        };
        match ty {
            Type::Int => tag(hasher, 1),
            Type::Double => tag(hasher, 2),
            // Tags of their own: 20 begins a class (`hash_class`).
            Type::Byte => tag(hasher, 24),
            Type::Short => tag(hasher, 25),
            Type::Long => tag(hasher, 26),
            Type::Float => tag(hasher, 27),
            Type::Bool => tag(hasher, 3),
            Type::Char => tag(hasher, 4),
            Type::String => tag(hasher, 5),
            Type::WordArray => tag(hasher, 28),
            Type::IntArray => tag(hasher, 29),
            Type::Unit => tag(hasher, 6),
            Type::Nothing => tag(hasher, 7),
            Type::Reference { mutable, inner } => {
                hasher.write_u8(8);
                hasher.write_u8(u8::from(*mutable));
                self.hash_type(inner, stack, cycles, hasher)
            }
            Type::Nullable(inner) => {
                hasher.write_u8(9);
                self.hash_type(inner, stack, cycles, hasher)
            }
            Type::Heap(inner) => {
                hasher.write_u8(10);
                self.hash_type(inner, stack, cycles, hasher)
            }
            // Tag 11 was the built-in list type, retired by `kotlin-collections`.
            // A share differs from a box in its glue (D5 of `shared-references`).
            Type::Rc(inner) => {
                hasher.write_u8(18);
                self.hash_type(inner, stack, cycles, hasher)
            }
            // A receiver does not change the representation (D2 of `receiver-lambdas`).
            Type::Fn {
                is_compose,
                params,
                ret,
                ..
            } => {
                hasher.write_u8(12);
                hasher.write_u8(u8::from(*is_compose));
                hasher.write_u64(params.len() as u64);
                let mut lowest = usize::MAX;
                for param in params {
                    lowest = lowest.min(self.hash_type(param, stack, cycles, hasher));
                }
                lowest.min(self.hash_type(ret, stack, cycles, hasher))
            }
            // The contents of a class are named as the class is (D19 of `classes`): only the
            // class's own unit knows them.
            Type::Struct { id, arguments } if self.types.is_class(id) => {
                self.hash_class(id, arguments, stack, cycles, hasher)
            }
            Type::Struct { id, arguments } | Type::Enum { id, arguments } => {
                hasher.write_u8(13);
                self.hash_nominal(id, arguments, stack, cycles, hasher)
            }
            Type::Opaque(name) => {
                hasher.write_u8(14);
                hasher.write_str(name);
                usize::MAX
            }
            Type::Parameter(parameter) => {
                hasher.write_u8(15);
                hasher.write_u64(u64::from(parameter.index));
                hasher.write_str(&parameter.name);
                usize::MAX
            }
            Type::Error => tag(hasher, 16),
            // An enum class is its ordinal, named by its identity (D9 of `data-enum-sealed`).
            // Its fingerprint covers its entries in order, so an edit of them gives another
            // type id (D16 of `data-enum-sealed`).
            Type::EnumClass(id) => {
                hasher.write_u8(30);
                hasher.write_str(&id.module);
                hasher.write_str(&id.name);
                let entries = self.types.enum_entries(id);
                hasher.write_u64(entries.len() as u64);
                for entry in entries {
                    hasher.write_str(entry);
                }
                usize::MAX
            }
            // A word: the fingerprint says nothing of how one is encoded (D17 of
            // `uniform-words`).
            Type::Any => tag(hasher, 19),
            // A class is named, never described (D19 of `classes`).
            Type::Class { id, arguments } => self.hash_class(id, arguments, stack, cycles, hasher),
            // An interface value is a word (D2 of `interfaces-and-inheritance`).
            Type::Interface { .. } => tag(hasher, 19),
        }
    }

    /// Writes the class `id` with `arguments` into `hasher`: its module and its name, then its
    /// type arguments by position, and nothing of its properties or members (D19 of
    /// `classes`), so that every unit computes the same fingerprint and a contract that
    /// mentions a class does not change with the class's body.
    fn hash_class(
        &mut self,
        id: &NominalId,
        arguments: &[Type],
        stack: &mut Vec<Frame>,
        cycles: &mut Vec<Frame>,
        hasher: &mut DeterministicHasher,
    ) -> usize {
        hasher.write_u8(20);
        hasher.write_str(&id.module);
        hasher.write_str(&id.name);
        hasher.write_u64(arguments.len() as u64);
        let mut lowest = usize::MAX;
        for argument in arguments {
            lowest = lowest.min(self.hash_type(argument, stack, cycles, hasher));
        }
        lowest
    }

    /// Writes the struct or enum `id` with `arguments` into `hasher`: a back-reference when it is
    /// being hashed already, otherwise the hash of its definition, memoized when it refers to no
    /// outer definition.
    fn hash_nominal(
        &mut self,
        id: &NominalId,
        arguments: &[Type],
        stack: &mut Vec<Frame>,
        cycles: &mut Vec<Frame>,
        hasher: &mut DeterministicHasher,
    ) -> usize {
        if let Some(position) = stack
            .iter()
            .position(|(other, other_arguments)| other == id && other_arguments == arguments)
        {
            hasher.write_u8(0);
            hasher.write_u64((stack.len() - position) as u64);
            for frame in &stack[position..] {
                if !cycles.contains(frame) {
                    cycles.push(frame.clone());
                }
            }
            return position;
        }
        let frame: Frame = (id.clone(), arguments.to_vec());
        if let Some(memoized) = self.definitions.get(&frame) {
            if memoized.cycles.iter().all(|member| !stack.contains(member)) {
                hasher.write_u8(1);
                hasher.write_hash(&memoized.hash);
                for member in &memoized.cycles {
                    if !cycles.contains(member) {
                        cycles.push(member.clone());
                    }
                }
                return usize::MAX;
            }
        }
        let own = stack.len();
        let first_cycle = cycles.len();
        stack.push(frame.clone());
        let mut inner = DeterministicHasher::new();
        inner.write_str(&id.module);
        inner.write_str(&id.name);
        inner.write_u8(match self.types.marker(id) {
            None => 0,
            Some(prism_ast::TypeMarker::Copy) => 1,
            Some(prism_ast::TypeMarker::Clone) => 2,
        });
        // Whether the type has a drop and a clone hook: values made with and without one must
        // never meet glue of the other kind (D12 of `drop-and-clone-hooks`). A type without
        // hooks keeps the bytes it always had.
        if self.types.has_drop_hook(id) {
            inner.write_str("drop hook");
        }
        if self.types.has_clone_hook(id) {
            inner.write_str("clone hook");
        }
        // The type arguments are hashed whatever the definition says: a struct without fields,
        // such as an intrinsic state handle, whose one word names a cell of its argument's
        // type, is a different type for each argument (`State<Int>` is not `State<String>`).
        let mut lowest = usize::MAX;
        inner.write_u64(arguments.len() as u64);
        for argument in arguments {
            lowest = lowest.min(self.hash_type(argument, stack, cycles, &mut inner));
        }
        match self.types.definition(id) {
            Some(TypeDef::Struct { fields, .. }) => {
                inner.write_u8(1);
                inner.write_u64(fields.len() as u64);
                for (name, is_var, field) in fields {
                    inner.write_str(name);
                    inner.write_u8(u8::from(*is_var));
                    let field = field.substitute(arguments);
                    lowest = lowest.min(self.hash_type(&field, stack, cycles, &mut inner));
                }
            }
            Some(TypeDef::Enum { variants, .. }) => {
                inner.write_u8(2);
                inner.write_u64(variants.len() as u64);
                for (name, payloads) in variants {
                    inner.write_str(name);
                    inner.write_u64(payloads.len() as u64);
                    for payload in payloads {
                        let payload = payload.substitute(arguments);
                        lowest = lowest.min(self.hash_type(&payload, stack, cycles, &mut inner));
                    }
                }
            }
            None => inner.write_u8(0),
        }
        stack.pop();
        let hash = inner.finish();
        // A definition that refers back only to itself, or to nothing on the stack, hashes the
        // same wherever it is reached from, as long as no definition on its cycles is being
        // hashed there.
        if lowest >= own {
            let cycles = cycles[first_cycle..].to_vec();
            self.definitions
                .insert(frame, DefinitionHash { hash, cycles });
        }
        hasher.write_u8(1);
        hasher.write_hash(&hash);
        if lowest >= own {
            usize::MAX
        } else {
            lowest
        }
    }
}

/// What a slot's code is the code of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyKind {
    Function,
    Default,
    Initializer,
    Accessor,
    Closure,
    /// A restart function, whose contract also covers its composable's (D8 of
    /// `compose-hot-reload`, adopted by `compose-transform`).
    Restart,
    /// An outlined `try` body (`exceptions-surface`, D3).
    Try,
}

impl BodyKind {
    /// The kind of `body`.
    pub fn of(body: &Body) -> BodyKind {
        match body.owner {
            BodyOwner::Function(_) => BodyKind::Function,
            BodyOwner::Value(_) => BodyKind::Initializer,
            BodyOwner::Default { .. } => BodyKind::Default,
            BodyOwner::Closure { .. } | BodyOwner::FunctionAdapter { .. } => BodyKind::Closure,
            BodyOwner::Restart { .. } => BodyKind::Restart,
            BodyOwner::Try { .. } => BodyKind::Try,
        }
    }

    fn tag(self) -> u8 {
        match self {
            BodyKind::Function => 1,
            BodyKind::Default => 2,
            BodyKind::Initializer => 3,
            BodyKind::Accessor => 4,
            BodyKind::Closure => 5,
            BodyKind::Restart => 6,
            // 7 was the retired root content adapter (D13 of `compose-library-in-prism`).
            BodyKind::Try => 8,
        }
    }
}

/// The contract of the code of `body`: its kind, compose flag, parameter and result
/// fingerprints, and for a closure its captures in order, each with its mode, fingerprint and,
/// for a closure written in source, its path, and its environment's kind (`environment`, `None`
/// outside closures). Parameter names are not part of it.
pub fn slot_contract(
    body: &Body,
    environment: Option<EnvironmentKind>,
    restarted: Option<&Body>,
    fingerprints: &mut TypeFingerprints,
) -> ContentHash {
    let mut hasher = DeterministicHasher::new();
    hasher.write_str("contract");
    // A restart function's own type never changes, so its contract covers the composable it
    // restarts: the two split together when a kept parameter's type changes (D8 of
    // `compose-hot-reload`, adopted by `compose-transform`).
    if let Some(restarted) = restarted {
        let restarted = slot_contract(restarted, None, None, fingerprints);
        hasher.write_str("restarts");
        hasher.write_hash(&restarted);
    }
    hasher.write_u8(BodyKind::of(body).tag());
    hasher.write_u8(u8::from(body.is_compose));
    hasher.write_u64(body.argument_count as u64);
    for local in body.arguments() {
        hasher.write_hash(&fingerprints.fingerprint(&body.locals[local].ty));
    }
    hasher.write_hash(&fingerprints.fingerprint(body.return_type()));
    // The types as written, where the lowered ones forget an interface or a type argument.
    if let Some(written) = &body.written_signature {
        hasher.write_str("written");
        for ty in written {
            hasher.write_hash(&fingerprints.written_fingerprint(ty));
        }
    }
    if body.owner.is_closure() {
        hasher.write_u64(body.capture_count as u64);
        for index in 0..body.capture_count {
            let local = LocalId((body.argument_count + 1 + index) as u32);
            hasher.write_u8(match body.capture_modes.get(index) {
                Some(CaptureMode::Shared) => 1,
                Some(CaptureMode::Mutable) => 2,
                Some(CaptureMode::Owned) => 3,
                None => 0,
            });
            hasher.write_hash(&fingerprints.fingerprint(&body.locals[local].ty));
            hasher.write_u8(u8::from(body.locals[local].is_cell));
            hasher.write_u8(u8::from(body.locals[local].is_weak));
            // A closure written in source takes each capture by its path, the binding's name
            // and its fields' names (`t.id`), which says what the environment's value is: two
            // paths of one type (`t.id`, `t.count`) are different captures, so a value made
            // before a reload never runs code that reads its copy of one path as the other.
            // A restart function's captures are its composable's
            // arguments, matched by position as a function's parameters are.
            if matches!(body.owner, BodyOwner::Closure { .. }) {
                hasher.write_str(body.locals[local].name.as_deref().unwrap_or(""));
            }
        }
        hasher.write_u8(u8::from(body.is_part));
        hasher.write_u8(match environment {
            None => 0,
            Some(EnvironmentKind::None) => 1,
            Some(EnvironmentKind::Frame) => 2,
            Some(EnvironmentKind::Allocated) => 4,
        });
    } else if body.owner.is_try() {
        hasher.write_u8(u8::from(body.caller_location));
        hasher.write_u64(body.capture_count as u64);
        for index in 0..body.capture_count {
            let local = LocalId((body.argument_count + 1 + index) as u32);
            hasher.write_u8(match body.capture_modes.get(index) {
                Some(CaptureMode::Shared) => 1,
                Some(CaptureMode::Mutable) => 2,
                Some(CaptureMode::Owned) => 3,
                None => 0,
            });
            hasher.write_hash(&fingerprints.fingerprint(&body.locals[local].ty));
            hasher.write_u8(u8::from(body.locals[local].is_cell));
            hasher.write_u8(u8::from(body.locals[local].is_weak));
            hasher.write_str(body.locals[local].name.as_deref().unwrap_or(""));
        }
        for slot in [&body.try_result_type, &body.try_return_type] {
            match slot {
                Some(ty) => {
                    hasher.write_u8(1);
                    hasher.write_hash(&fingerprints.fingerprint(ty));
                }
                None => hasher.write_u8(0),
            }
        }
        if let Some(protocol) = &body.try_exits {
            hasher.write_u8(u8::from(protocol.has_normal));
            hasher.write_u64(protocol.exits.len() as u64);
            for exit in &protocol.exits {
                match exit {
                    prism_mir::TryExitKind::Return => hasher.write_u8(1),
                    prism_mir::TryExitKind::Break(depth) => {
                        hasher.write_u8(2);
                        hasher.write_u64(u64::from(*depth));
                    }
                    prism_mir::TryExitKind::Continue(depth) => {
                        hasher.write_u8(3);
                        hasher.write_u64(u64::from(*depth));
                    }
                }
            }
        } else {
            hasher.write_u8(0);
            hasher.write_u64(0);
        }
    }
    hasher.finish()
}

/// The contract of the accessor of a top-level value of type `ty`, as written (D8 of
/// `hot-reload`): it takes nothing and returns the address of storage laid out for `ty`.
pub fn accessor_contract(ty: &Type, fingerprints: &mut TypeFingerprints) -> ContentHash {
    let mut hasher = DeterministicHasher::new();
    hasher.write_str("contract");
    hasher.write_u8(BodyKind::Accessor.tag());
    // The type as written, where it names a class or an interface (`hot-reload`, "Slots
    // Record the Contract of Their Code").
    hasher.write_hash(&fingerprints.written_fingerprint(ty));
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{lower_files, lower_source};
    use prism_mir::MirFile;

    /// The fingerprint of the struct or enum `name` declared in `file`.
    fn nominal(file: &MirFile, name: &str, is_enum: bool) -> ContentHash {
        let id = NominalId::new(file.module.clone(), name);
        let ty = if is_enum {
            Type::plain_enum(id)
        } else {
            Type::plain_struct(id)
        };
        TypeFingerprints::new(&file.types).fingerprint(&ty)
    }

    fn function_contract(file: &MirFile, name: &str) -> ContentHash {
        let (_, body) = file
            .bodies
            .iter()
            .find(|(_, body)| matches!(&body.owner, BodyOwner::Function(path) if path.name == name))
            .unwrap_or_else(|| panic!("no body {}", name));
        slot_contract(body, None, None, &mut TypeFingerprints::new(&file.types))
    }

    fn closure_contract(file: &MirFile) -> ContentHash {
        let (_, body) = file
            .bodies
            .iter()
            .find(|(_, body)| matches!(body.owner, BodyOwner::Closure { .. }))
            .expect("a closure");
        slot_contract(body, None, None, &mut TypeFingerprints::new(&file.types))
    }

    /// The contract of the restart function of `name`, which covers its composable's.
    fn restart_contract(file: &MirFile, name: &str) -> ContentHash {
        let (function, _) = file
            .bodies
            .iter()
            .find(|(_, body)| matches!(&body.owner, BodyOwner::Function(path) if path.name == name))
            .unwrap_or_else(|| panic!("no body {}", name));
        let (_, body) = file
            .bodies
            .iter()
            .find(|(_, body)| matches!(body.owner, BodyOwner::Restart { function: f } if f == function))
            .expect("a restart function");
        slot_contract(
            body,
            None,
            Some(&file.bodies[function]),
            &mut TypeFingerprints::new(&file.types),
        )
    }

    /// D8 of `compose-hot-reload`, adopted by `compose-transform`: a restart function splits
    /// with its composable when a kept parameter's type changes, and not for a body edit.
    #[test]
    fn a_restart_contract_covers_its_composable() {
        let int = lower_source("compose fun Badge(n: Int) { println(n) }\n");
        let edited = lower_source("compose fun Badge(n: Int) { println(n + 1) }\n");
        let bool = lower_source("compose fun Badge(n: Bool) { println(n) }\n");
        assert_eq!(
            restart_contract(&int, "Badge"),
            restart_contract(&edited, "Badge")
        );
        assert_ne!(
            restart_contract(&int, "Badge"),
            restart_contract(&bool, "Badge")
        );
    }

    /// compose-hot-reload, hot-reload: "A changed parameter type splits the restart function".
    #[test]
    fn a_changed_parameter_type_splits_the_restart_function() {
        let int = lower_source("compose fun Label(n: Int) { println(\"a\") }\n");
        let double = lower_source("compose fun Label(n: Double) { println(\"a\") }\n");
        let edited = lower_source("compose fun Label(n: Int) { println(\"b\") }\n");
        assert_ne!(
            restart_contract(&int, "Label"),
            restart_contract(&double, "Label")
        );
        assert_eq!(
            restart_contract(&int, "Label"),
            restart_contract(&edited, "Label")
        );
    }

    #[test]
    fn int_and_double_fields_differ() {
        let int = lower_source("struct P { val x: Int }\n");
        let double = lower_source("struct P { val x: Double }\n");
        assert_ne!(nominal(&int, "P", false), nominal(&double, "P", false));
        assert_eq!(
            nominal(&int, "P", false),
            nominal(
                &lower_source("struct P { val x: Int }\nfun f() {}\n"),
                "P",
                false
            )
        );
    }

    /// `state-handles`: a handle's one word names a cell of its type argument, so handles of
    /// two value types never share a fingerprint, nor do instances of a struct whose fields do
    /// not mention its parameter.
    #[test]
    fn type_arguments_of_a_struct_without_fields_differ() {
        let file = lower_source("struct Tag<T> { }\nfun f(a: Tag<Int>, b: Tag<Bool>) {}\n");
        let tag = |argument: Type| Type::Struct {
            id: NominalId::new(file.module.clone(), "Tag"),
            arguments: vec![argument],
        };
        let mut fingerprints = TypeFingerprints::new(&file.types);
        assert_ne!(
            fingerprints.fingerprint(&tag(Type::Int)),
            fingerprints.fingerprint(&tag(Type::Bool))
        );
    }

    #[test]
    fn adding_a_field_changes_a_struct() {
        let one = lower_source("struct P { val x: Int }\n");
        let two = lower_source("struct P { val x: Int, val y: Int }\n");
        assert_ne!(nominal(&one, "P", false), nominal(&two, "P", false));
    }

    #[test]
    fn a_recursive_enum_through_a_box_terminates() {
        let file = lower_source("enum Chain { End, Link(Int, Heap<Chain>) }\n");
        let first = nominal(&file, "Chain", true);
        assert_eq!(first, nominal(&file, "Chain", true));
        let other = lower_source("enum Chain { End, Link(Bool, Heap<Chain>) }\n");
        assert_ne!(first, nominal(&other, "Chain", true));
    }

    /// A fingerprint does not depend on which types were fingerprinted before it: reordering
    /// declarations must not change a contract.
    #[test]
    fn fingerprints_do_not_depend_on_the_order_they_are_computed_in() {
        let file = lower_source("struct P { val x: Int }\n");
        let p = Type::plain_struct(NominalId::new(file.module.clone(), "P"));
        let reference = Type::Reference {
            mutable: false,
            inner: Box::new(p.clone()),
        };
        let mut first = TypeFingerprints::new(&file.types);
        let in_order = (first.fingerprint(&p), first.fingerprint(&reference));
        let mut second = TypeFingerprints::new(&file.types);
        let reference_first = second.fingerprint(&reference);
        assert_eq!(in_order, (second.fingerprint(&p), reference_first));
    }

    #[test]
    fn mutually_recursive_definitions_do_not_depend_on_the_order() {
        let file = lower_source("enum A { End, Next(Heap<B>) }\nenum B { Stop, Then(Heap<A>) }\n");
        let a = Type::plain_enum(NominalId::new(file.module.clone(), "A"));
        let b = Type::plain_enum(NominalId::new(file.module.clone(), "B"));
        let boxed_b = Type::Heap(Box::new(b.clone()));
        let mut first = TypeFingerprints::new(&file.types);
        let a_first = (
            first.fingerprint(&a),
            first.fingerprint(&b),
            first.fingerprint(&boxed_b),
        );
        let mut second = TypeFingerprints::new(&file.types);
        let boxed_b_second = second.fingerprint(&boxed_b);
        let b_second = second.fingerprint(&b);
        let a_second = second.fingerprint(&a);
        assert_eq!(a_first, (a_second, b_second, boxed_b_second));
        assert_ne!(a_first.0, a_first.1);
    }

    #[test]
    fn boxes_of_different_contents_differ() {
        let file = lower_source("fun f() {}\n");
        let mut fingerprints = TypeFingerprints::new(&file.types);
        let boxed = |inner: Type| Type::Heap(Box::new(inner));
        assert_ne!(
            fingerprints.fingerprint(&boxed(Type::Int)),
            fingerprints.fingerprint(&boxed(Type::Nullable(Box::new(Type::Int))))
        );
    }

    #[test]
    fn the_same_type_in_two_units_has_the_same_fingerprint() {
        let files = lower_files(&[
            (
                "lib/shapes",
                "package lib\npublic struct P { val x: Int }\n",
            ),
            (
                "app/main",
                "package app\nimport /lib/shapes\nfun show(p: &P): Int = p.x\n",
            ),
        ]);
        let id = NominalId::new("lib/shapes", "P");
        let in_lib =
            TypeFingerprints::new(&files[0].types).fingerprint(&Type::plain_struct(id.clone()));
        let in_app = TypeFingerprints::new(&files[1].types).fingerprint(&Type::plain_struct(id));
        assert_eq!(in_lib, in_app);
    }

    #[test]
    fn a_renamed_parameter_keeps_the_contract_and_an_added_one_changes_it() {
        let base = function_contract(&lower_source("fun step(i: Int): Int = i\n"), "step");
        let renamed = function_contract(&lower_source("fun step(j: Int): Int = j * 2\n"), "step");
        assert_eq!(base, renamed);
        let added = function_contract(
            &lower_source("fun step(i: Int, k: Int): Int = i * k\n"),
            "step",
        );
        assert_ne!(base, added);
        let result = function_contract(&lower_source("fun step(i: Int): Bool = true\n"), "step");
        assert_ne!(base, result);
    }

    #[test]
    fn a_changed_capture_changes_a_closures_contract() {
        let one = closure_contract(&lower_source(
            "fun main() { val k = 1; val f: (Int) -> Int = { n -> n + k }; println(f(1)) }\n",
        ));
        let same = closure_contract(&lower_source(
            "fun main() { val k = 1; val f: (Int) -> Int = { n -> n * k }; println(f(1)) }\n",
        ));
        assert_eq!(one, same);
        let two = closure_contract(&lower_source(
            "fun main() { val k = 1; val j = 5; val f: (Int) -> Int = { n -> n + k + j }; println(f(1)) }\n",
        ));
        assert_ne!(one, two);
    }

    #[test]
    fn a_captured_path_swapped_for_one_of_the_same_type_changes_a_closures_contract() {
        let closure = |path: &str| {
            closure_contract(&lower_source(&format!(
                "struct T {{ val id: Int, val count: Int }}\n\
                 fun make(t: &T): () -> Int = {{ {} }}\n",
                path
            )))
        };
        assert_eq!(closure("t.id"), closure("t.id + 1"));
        assert_ne!(closure("t.id"), closure("t.count"));
    }

    #[test]
    fn part_closure_contract_tracks_is_part_flag() {
        let part_a = closure_contract(&lower_source(
            "class Model { var n: Int = 0; val bump: () -> Unit = { n += 1 } }\nfun main() {}\n",
        ));
        let part_b = closure_contract(&lower_source(
            "class Model { var n: Int = 0; val bump: () -> Unit = { n += 10 } }\nfun main() {}\n",
        ));
        let static_bump = closure_contract(&lower_source(
            "class Model { var n: Int = 0; val bump: () -> Unit = {} }\nfun main() {}\n",
        ));
        // Non-part owning closure capturing `this` with the exact same signature and captures.
        let non_part = closure_contract(&lower_source(
            "class Model { var n: Int = 0; fun make(): () -> Unit = { n += 1 } }\nfun main() {}\n",
        ));
        assert_eq!(
            part_a, part_b,
            "editing a part closure's body keeps its contract"
        );
        assert_ne!(
            part_a, static_bump,
            "flipping part <-> static changes the closure's contract"
        );
        assert_ne!(
            part_a, non_part,
            "flipping is_part with identical captures changes the closure's contract"
        );
    }
}
