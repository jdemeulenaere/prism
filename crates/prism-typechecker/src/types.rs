//! Subtyping rules for Prism, and the lowering of annotations and ABI types to semantic types.
//!
//! The semantic [`Type`] itself lives in `prism-typed-tree`, which the typed tree shares with
//! later stages; the rules stay with the type checker.

use prism_abi::{
    AbiType, AbiTypeDefinition, AbiTypeMembers, AbiTypeParameter, NominalKind, PrimKind,
};
use prism_typed_tree::hierarchy::{Hierarchy, NoHierarchy};
use prism_typed_tree::types::NominalMarker;
pub use prism_typed_tree::types::{NominalId, Type, TypeDef, TypeParameter, BUILTIN_MODULE};

/// The assignability rules over semantic types: subtyping, and the join of two branches. The
/// `_in` forms take the subtype relation between classes and interfaces (D2 of
/// `interfaces-and-inheritance`); the others know no hierarchy, every class being only itself.
pub trait TypeRelations {
    /// Checks whether `self` is assignable to `expected`, where no class has a supertype.
    fn is_assignable_to(&self, expected: &Type) -> bool {
        self.is_assignable_in(expected, &NoHierarchy)
    }
    /// Checks whether `self` is assignable to `expected` under `hierarchy`; see the
    /// implementation for `Type`.
    fn is_assignable_in(&self, expected: &Type, hierarchy: &dyn Hierarchy) -> bool;
    /// Whether a shared borrow of `self` can be read as a shared borrow of `target`.
    fn is_shared_view_of(&self, target: &Type) -> bool;
    /// Joins the types of two branches into the least type both are assignable to, where no
    /// class has a supertype.
    fn join(&self, other: &Type) -> Option<Type> {
        self.join_in(other, &NoHierarchy)
    }
    /// Joins the types of two branches under `hierarchy`.
    fn join_in(&self, other: &Type, hierarchy: &dyn Hierarchy) -> Option<Type>;
}

impl TypeRelations for Type {
    /// Checks whether `self` is assignable to `expected` according to Prism's subtyping lattice:
    /// - `Error` unifies with any type (suppresses cascade errors)
    /// - `Nothing <= T` for all `T` (divergent expressions can be placed in any value branch)
    /// - `T <= T?` for all `T` (non-null value is assignable to nullable)
    /// - `&mut T <= &T` (mutable borrow can coerce to shared borrow at call sites); references are
    ///   otherwise invariant in their referent
    /// - `Heap<T>` is invariant in its contents, and `List<T>` in its elements
    /// - `T <= Any` for a `T` that has a word form and is not nullable (D6 of `uniform-words`):
    ///   a scalar or a share. With `T <= T?` and `T? <= U?`, they and their nullables are
    ///   assignable to `Any?`. Nothing else involves `Any`: an `Any` is assignable to no other
    ///   type, and an `Any?` not to `Any`. What the type alone cannot say, that a share's
    ///   contents may carry loans, is checked where the conversion is made
    ///   (`TypeChecker::coerce_to`).
    /// - Structs and Enums are nominal (matched by [`NominalId`])
    /// - A class or interface type is assignable to each of its supertypes, by `hierarchy`
    ///   (D2 of `interfaces-and-inheritance`); type arguments stay invariant
    /// - All other types are strictly invariant (e.g. `Int` does NOT widen to `Double`)
    fn is_assignable_in(&self, expected: &Type, hierarchy: &dyn Hierarchy) -> bool {
        if self == &Type::Error || expected == &Type::Error {
            return true;
        }

        if self == &Type::Nothing {
            return true;
        }

        if self == expected {
            return true;
        }

        // Generic types are invariant in their arguments (D11 of `generics`); an argument that
        // is an earlier error matches any.
        if let (
            Type::Struct {
                id: self_id,
                arguments: self_arguments,
            },
            Type::Struct { id, arguments },
        )
        | (
            Type::Enum {
                id: self_id,
                arguments: self_arguments,
            },
            Type::Enum { id, arguments },
        ) = (self, expected)
        {
            if self_id == id
                && self_arguments.len() == arguments.len()
                && self_arguments
                    .iter()
                    .zip(arguments)
                    .all(|(found, expected)| same_modulo_errors(found, expected))
            {
                return true;
            }
        }

        // A class or interface is each of its supertypes (D2 of `interfaces-and-inheritance`),
        // with the arguments its supertypes are given compared by their variance (D8 of
        // `generic-classes`).
        if let (
            Type::Class {
                id: self_id,
                arguments: self_arguments,
            }
            | Type::Interface {
                id: self_id,
                arguments: self_arguments,
            },
            Type::Class { id, arguments } | Type::Interface { id, arguments },
        ) = (self, expected)
        {
            if hierarchy.is_nominal_subtype(self_id, id)
                && arguments_conform(self_id, self_arguments, id, arguments, hierarchy)
            {
                return true;
            }
        }

        // Built-in scalars and `String` implement `Comparable<Self>` (D17 of `kotlin-collections`).
        // `Comparable<in T>` is contravariant, so `Self` is assignable to `Comparable<A>` when `A`
        // is `*`, `Error`, or assignable to `Self` (`Self` or `Nothing`), or raw `Comparable`.
        if self.is_comparable_builtin() {
            if let Type::Interface { id, arguments } = expected {
                if id.is_comparable() {
                    if arguments.is_empty() {
                        return true;
                    }
                    if let [wanted] = arguments.as_slice() {
                        if wanted.is_star() || wanted.is_assignable_in(self, hierarchy) {
                            return true;
                        }
                    }
                }
            }
        }

        // A value of a type parameter is a value of its bound, and a word parameter's is an
        // `Any?` (D6 of `generic-classes`).
        if let Type::Parameter(parameter) = self {
            if let Some(bound) = &parameter.upper_bound {
                if bound.is_assignable_in(expected, hierarchy) {
                    return true;
                }
            }
            if parameter.is_word {
                let nullable_any = Type::Nullable(Box::new(Type::Any));
                if expected == &nullable_any {
                    return true;
                }
            }
        }

        // A value with a word form is an `Any`; a nullable one is only an `Any?`, by the two
        // rules below.
        if expected == &Type::Any {
            return !matches!(self, Type::Nullable(_)) && self.has_word_form();
        }

        // T <= T?
        if let Type::Nullable(inner) = expected {
            if self.is_assignable_in(inner, hierarchy) {
                return true;
            }
        }

        // T? <= U? if T <= U
        if let (Type::Nullable(self_inner), Type::Nullable(exp_inner)) = (self, expected) {
            if self_inner.is_assignable_in(exp_inner, hierarchy) {
                return true;
            }
        }

        // Boxes are invariant (D8 of `heap-boxes`): `Heap<Int>` and `Heap<Int?>` hold contents
        // of different layouts, so a box cannot be read as a box of another type.
        if let (Type::Heap(self_inner), Type::Heap(exp_inner)) = (self, expected) {
            return same_modulo_errors(self_inner, exp_inner);
        }

        // Shares are invariant (D1 of `shared-references`), as boxes are.
        if let (Type::Rc(self_inner), Type::Rc(exp_inner)) = (self, expected) {
            return same_modulo_errors(self_inner, exp_inner);
        }

        // Lists are invariant (D2 of `collections`): their elements are stored in place, so a
        // `List<Int>` cannot be read as a `List<Int?>`.
        if let (Type::List(self_inner), Type::List(exp_inner)) = (self, expected) {
            return same_modulo_errors(self_inner, exp_inner);
        }

        // References are invariant: a reference points at existing storage, so it cannot change
        // the representation of its referent (`&Int` is not a `&(Int?)`). `&mut` may weaken to
        // `&` at the outer layer, and behind shared borrows.
        if let (
            Type::Reference {
                mutable: self_mut,
                inner: self_inner,
            },
            Type::Reference {
                mutable: exp_mut,
                inner: exp_inner,
            },
        ) = (self, expected)
        {
            return if *exp_mut {
                *self_mut && (self_inner == exp_inner || is_error_pair(self_inner, exp_inner))
            } else {
                self_inner.is_shared_view_of(exp_inner)
            };
        }

        // Function subtyping: matching compose flag, contravariant params, covariant return
        if let (
            // Whether either has a receiver is ignored: `T.(A) -> R` and `(&T, A) -> R` convert
            // into each other (D2 of `receiver-lambdas`).
            Type::Fn {
                is_compose: self_comp,
                params: self_params,
                kinds: self_kinds,
                ret: self_ret,
                ..
            },
            Type::Fn {
                is_compose: exp_comp,
                params: exp_params,
                kinds: exp_kinds,
                ret: exp_ret,
                ..
            },
        ) = (self, expected)
        {
            // A parameter may gain `escaping`, never lose it (D3 of `escaping-closures`).
            if self_comp == exp_comp
                && self_params.len() == exp_params.len()
                && self_kinds
                    .iter()
                    .zip(exp_kinds)
                    .all(|(&given, &wanted)| given.converts_to(wanted))
                && exp_params
                    .iter()
                    .zip(self_params.iter())
                    .all(|(exp_p, self_p)| exp_p.is_assignable_in(self_p, hierarchy))
                && self_ret.is_assignable_in(exp_ret, hierarchy)
            {
                return true;
            }
        }

        false
    }

    /// Whether a shared borrow of `self` can be read as a shared borrow of `target`: the two are
    /// the same type, except that a reference inside `self` may be `&mut` where `target` has `&`.
    fn is_shared_view_of(&self, target: &Type) -> bool {
        if self == target || is_error_pair(self, target) {
            return true;
        }
        match (self, target) {
            (
                Type::Reference { inner, .. },
                Type::Reference {
                    mutable: false,
                    inner: target_inner,
                },
            ) => inner.is_shared_view_of(target_inner),
            _ => false,
        }
    }

    /// Joins the types of two branches (`if`/`else`, `when`) into the least type both are
    /// assignable to, or `None` if they have no common type.
    ///
    /// `Nothing` joins to the other side, and a nullable side makes the join nullable, so
    /// `Int` joined with `null` (`Nothing?`) is `Int?`.
    ///
    /// Two classes join to their nearest common superclass, and two class or interface types
    /// neither of which is assignable to the other to `Any`: no join invents an interface (D2
    /// of `interfaces-and-inheritance`).
    fn join_in(&self, other: &Type, hierarchy: &dyn Hierarchy) -> Option<Type> {
        if self == &Type::Error || other == &Type::Error {
            return Some(Type::Error);
        }
        if other.is_assignable_in(self, hierarchy) {
            return Some(self.clone());
        }
        if self.is_assignable_in(other, hierarchy) {
            return Some(other.clone());
        }
        match (self, other) {
            (Type::Nullable(inner), _) => inner.join_in(other, hierarchy).map(Type::nullable),
            (_, Type::Nullable(inner)) => self.join_in(inner, hierarchy).map(Type::nullable),
            (
                Type::Class {
                    id: a,
                    arguments: a_arguments,
                },
                Type::Class {
                    id: b,
                    arguments: b_arguments,
                },
            ) => {
                let common = if a == b {
                    Some(a.clone())
                } else {
                    hierarchy.common_superclass(a, b)
                };
                Some(match common {
                    Some(common) => {
                        let arguments =
                            join_arguments((a, a_arguments), (b, b_arguments), &common, hierarchy);
                        Type::Class {
                            id: common,
                            arguments,
                        }
                    }
                    None => Type::Any,
                })
            }
            (a, b) if a.is_object_type() && b.is_object_type() => Some(Type::Any),
            _ => None,
        }
    }
}

/// Converts a type recorded in an imported file's ABI, in a signature or definition whose
/// declaration has the type `parameters`. Phase 1 has already bound each nominal name to its
/// defining module; an unbound name stays opaque, and a type parameter is the declaration's.
pub fn type_from_abi(ty: &AbiType, parameters: &[TypeParameter]) -> Type {
    let convert = |inner: &AbiType| type_from_abi(inner, parameters);
    match ty {
        AbiType::Prim(prim) => match prim {
            PrimKind::Byte => Type::Byte,
            PrimKind::Short => Type::Short,
            PrimKind::Int => Type::Int,
            PrimKind::Long => Type::Long,
            PrimKind::Float => Type::Float,
            PrimKind::Double => Type::Double,
            PrimKind::Bool => Type::Bool,
            PrimKind::Char => Type::Char,
            PrimKind::String => Type::String,
            PrimKind::WordArray => Type::WordArray,
            PrimKind::IntArray => Type::IntArray,
            PrimKind::Nothing => Type::Nothing,
            PrimKind::Any => Type::Any,
        },
        AbiType::Unit => Type::Unit,
        AbiType::Nominal {
            kind,
            module,
            name,
            args,
            ..
        } => {
            let id = NominalId::new(module.clone(), name.clone());
            let arguments = args.iter().map(convert).collect();
            match kind {
                NominalKind::Struct => Type::Struct { id, arguments },
                NominalKind::Enum => Type::Enum { id, arguments },
                NominalKind::Class => Type::Class { id, arguments },
                NominalKind::Interface => Type::Interface { id, arguments },
                NominalKind::EnumClass => Type::EnumClass(id),
            }
        }
        AbiType::Range => Type::plain_struct(NominalId::builtin_range()),
        AbiType::Star => Type::star(),
        AbiType::Unbound { name, .. } => Type::Opaque(name.clone()),
        AbiType::Parameter { index, name } => parameters
            .get(*index as usize)
            .map_or_else(|| Type::Opaque(name.clone()), TypeParameter::as_type),
        AbiType::Nullable(inner) => Type::Nullable(Box::new(convert(inner))),
        AbiType::Ref { mutable, inner } => Type::Reference {
            mutable: *mutable,
            inner: Box::new(convert(inner)),
        },
        AbiType::Heap(inner) => Type::Heap(Box::new(convert(inner))),
        AbiType::Rc(inner) => Type::Rc(Box::new(convert(inner))),
        AbiType::List(inner) => Type::List(Box::new(convert(inner))),
        AbiType::Fn {
            compose,
            receiver,
            params,
            kinds,
            ret,
        } => Type::Fn {
            is_compose: *compose,
            receiver: *receiver,
            params: params.iter().map(convert).collect(),
            kinds: kinds.clone(),
            ret: Box::new(convert(ret)),
        },
    }
}

/// The type parameters an ABI records for a declaration, before lowering their type bounds.
fn bare_type_parameters_from_abi(parameters: &[AbiTypeParameter]) -> Vec<TypeParameter> {
    parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| TypeParameter {
            index: index as u32,
            name: parameter.name.clone(),
            bound: parameter.bound,
            variance: parameter.variance,
            // A type bound of a function's parameter is a word's (D4 of `generic-classes`).
            is_word: parameter.upper_bound.is_some(),
            ..Default::default()
        })
        .collect()
}

/// Populates `upper_bound` on `converted` from `parameters`, once each parameter's `owner` and
/// `is_word` are settled (a bound may mention the declaration's parameters, `T : Comparable<T>`).
fn resolve_abi_upper_bounds(converted: &mut [TypeParameter], parameters: &[AbiTypeParameter]) {
    if parameters
        .iter()
        .any(|parameter| parameter.upper_bound.is_some())
    {
        let unbounded = converted.to_vec();
        for (parameter, written) in converted.iter_mut().zip(parameters) {
            parameter.upper_bound = written
                .upper_bound
                .as_ref()
                .map(|bound| Box::new(type_from_abi(bound, &unbounded)));
        }
    }
}

/// The type parameters an ABI records for a declaration, as semantic type parameters.
pub fn type_parameters_from_abi(parameters: &[AbiTypeParameter]) -> Vec<TypeParameter> {
    let mut converted = bare_type_parameters_from_abi(parameters);
    resolve_abi_upper_bounds(&mut converted, parameters);
    converted
}

/// The type parameters an ABI records for a function, each a word when it has a type bound or
/// when the function's signature, `signature` (its parameters', receiver's and return types),
/// gives it to a class or an interface (D4 of `generic-classes`), as the declaring file's
/// checker decides it (`function_type_parameters`): so that a call from another file is
/// checked against the signature alone, an inferred struct included.
pub fn function_type_parameters_from_abi<'a>(
    parameters: &[AbiTypeParameter],
    signature: impl IntoIterator<Item = &'a AbiType>,
) -> Vec<TypeParameter> {
    let mut converted = bare_type_parameters_from_abi(parameters);
    if !converted.iter().all(|parameter| parameter.is_word) {
        for ty in signature {
            for parameter in converted.iter_mut().filter(|parameter| !parameter.is_word) {
                parameter.is_word = abi_gives_to_object(ty, parameter.index);
            }
        }
        for ty in parameters.iter().filter_map(|p| p.upper_bound.as_ref()) {
            for parameter in converted.iter_mut().filter(|parameter| !parameter.is_word) {
                parameter.is_word = abi_gives_to_object(ty, parameter.index);
            }
        }
    }
    resolve_abi_upper_bounds(&mut converted, parameters);
    converted
}

/// Whether `ty` gives the type parameter at `index` to a class or an interface: as one of its
/// type arguments, bare or nullable, at any depth.
fn abi_gives_to_object(ty: &AbiType, index: u32) -> bool {
    let bare = |argument: &AbiType| {
        let argument = match argument {
            AbiType::Nullable(inner) => inner.as_ref(),
            other => other,
        };
        matches!(argument, AbiType::Parameter { index: found, .. } if *found == index)
    };
    match ty {
        AbiType::Nominal { kind, args, .. } => {
            (matches!(kind, NominalKind::Class | NominalKind::Interface) && args.iter().any(bare))
                || args
                    .iter()
                    .any(|argument| abi_gives_to_object(argument, index))
        }
        AbiType::Unbound { args, .. } => args.iter().any(|a| abi_gives_to_object(a, index)),
        AbiType::Nullable(inner)
        | AbiType::Ref { inner, .. }
        | AbiType::Heap(inner)
        | AbiType::Rc(inner)
        | AbiType::List(inner) => abi_gives_to_object(inner, index),
        AbiType::Fn { params, ret, .. } => {
            params.iter().any(|param| abi_gives_to_object(param, index))
                || abi_gives_to_object(ret, index)
        }
        AbiType::Prim(_)
        | AbiType::Unit
        | AbiType::Range
        | AbiType::Parameter { .. }
        | AbiType::Star => false,
    }
}

/// Whether a class or interface `found` with `found_arguments` conforms, as a subtype, to its
/// supertype `expected` with `expected_arguments` (D8 of `generic-classes`): the arguments
/// `found` gives `expected`, substituted, compared one by one by the variance of `expected`'s
/// parameter. A type written without arguments, which only the compiler writes, is compared by
/// its id alone.
fn arguments_conform(
    found: &NominalId,
    found_arguments: &[Type],
    expected: &NominalId,
    expected_arguments: &[Type],
    hierarchy: &dyn Hierarchy,
) -> bool {
    if expected_arguments.is_empty() || (found_arguments.is_empty() && found == expected) {
        return true;
    }
    let given: Vec<Type> = if found == expected {
        found_arguments.to_vec()
    } else {
        match hierarchy.supertype_arguments_of(found, expected) {
            Some(map) => map
                .iter()
                .map(|argument| argument.substitute(found_arguments))
                .collect(),
            None => return found_arguments.is_empty(),
        }
    };
    if given.len() != expected_arguments.len() {
        return false;
    }
    let variances = hierarchy.variances_of(expected);
    given
        .iter()
        .zip(expected_arguments)
        .enumerate()
        .all(
            |(index, (given, wanted))| match variances.get(index).copied().unwrap_or_default() {
                // Every argument conforms to a star.
                _ if wanted.is_star() => true,
                prism_ast::Variance::Out => given.is_assignable_in(wanted, hierarchy),
                prism_ast::Variance::In => wanted.is_assignable_in(given, hierarchy),
                prism_ast::Variance::Invariant => same_modulo_errors(given, wanted),
            },
        )
}

/// The arguments of `common`, a common superclass of `a` and `b`, in the join of `a` and `b`
/// with their arguments (D8 of `generic-classes`): each pair the two give `common` stays when
/// equal, joins for an `out` parameter, and is otherwise a star. Empty when either is written
/// without arguments.
fn join_arguments(
    (a, a_arguments): (&NominalId, &[Type]),
    (b, b_arguments): (&NominalId, &[Type]),
    common: &NominalId,
    hierarchy: &dyn Hierarchy,
) -> Vec<Type> {
    let given = |id: &NominalId, arguments: &[Type]| -> Option<Vec<Type>> {
        if id == common {
            return Some(arguments.to_vec());
        }
        let map = hierarchy.supertype_arguments_of(id, common)?;
        Some(
            map.iter()
                .map(|argument| argument.substitute(arguments))
                .collect(),
        )
    };
    let (Some(from_a), Some(from_b)) = (given(a, a_arguments), given(b, b_arguments)) else {
        return Vec::new();
    };
    if from_a.len() != from_b.len() {
        return Vec::new();
    }
    let variances = hierarchy.variances_of(common);
    from_a
        .iter()
        .zip(&from_b)
        .enumerate()
        .map(|(index, (x, y))| {
            if x == y {
                return x.clone();
            }
            match variances.get(index).copied().unwrap_or_default() {
                prism_ast::Variance::Out => x.join_in(y, hierarchy).unwrap_or_else(Type::star),
                _ => Type::star(),
            }
        })
        .collect()
}

/// Whether either type is the error type, which is compatible with everything.
fn is_error_pair(a: &Type, b: &Type) -> bool {
    a == &Type::Error || b == &Type::Error
}

/// Whether `a` and `b` are the same type, where an error anywhere inside one matches the other.
fn same_modulo_errors(a: &Type, b: &Type) -> bool {
    if a == b || is_error_pair(a, b) {
        return true;
    }
    match (a, b) {
        (Type::Nullable(a), Type::Nullable(b))
        | (Type::Heap(a), Type::Heap(b))
        | (Type::Rc(a), Type::Rc(b))
        | (Type::List(a), Type::List(b)) => same_modulo_errors(a, b),
        (
            Type::Reference {
                mutable: a_mutable,
                inner: a,
            },
            Type::Reference {
                mutable: b_mutable,
                inner: b,
            },
        ) => a_mutable == b_mutable && same_modulo_errors(a, b),
        (
            Type::Struct {
                id: a_id,
                arguments: a,
            },
            Type::Struct {
                id: b_id,
                arguments: b,
            },
        )
        | (
            Type::Enum {
                id: a_id,
                arguments: a,
            },
            Type::Enum {
                id: b_id,
                arguments: b,
            },
        ) => {
            a_id == b_id
                && a.len() == b.len()
                && a.iter().zip(b).all(|(a, b)| same_modulo_errors(a, b))
        }
        (
            // A receiver does not change the representation (D2 of `receiver-lambdas`).
            Type::Fn {
                is_compose: a_compose,
                params: a_params,
                kinds: a_kinds,
                ret: a_ret,
                ..
            },
            Type::Fn {
                is_compose: b_compose,
                params: b_params,
                kinds: b_kinds,
                ret: b_ret,
                ..
            },
        ) => {
            a_compose == b_compose
                && a_kinds == b_kinds
                && a_params.len() == b_params.len()
                && a_params
                    .iter()
                    .zip(b_params)
                    .all(|(a, b)| same_modulo_errors(a, b))
                && same_modulo_errors(a_ret, b_ret)
        }
        _ => false,
    }
}

/// The contents of a class as a file that does not declare it sees them (D18 of `classes`):
/// one field per property of the class's entry that is reached in place (a default accessor
/// and a written type), in the entry's order, each of its storage type, with the class record
/// that says which are checked. The fields' positions are not the object's: such a file
/// reaches each through an offset cell, by the property's name.
pub fn class_contents_from_abi(
    class: &prism_abi::AbiClass,
) -> (Vec<(String, bool, Type)>, prism_typed_tree::ClassDef) {
    let parameters = class_type_parameters_from_abi(&class.type_parameters);
    let mut fields = Vec::new();
    let mut checked = Vec::new();
    for property in &class.properties {
        if !property.is_stored_for_importers() || class.kind.is_interface() {
            continue;
        }
        let Some(ty) = &property.ty else {
            continue;
        };
        let ty = type_from_abi(ty, &parameters);
        checked.push(ty.is_checked_property());
        fields.push((
            property.name.clone(),
            property.is_var,
            ty.property_storage(),
        ));
    }
    // Which members its unit generates, which another unit's `==` may call directly; the glue
    // itself is its own unit's.
    let generated = |name: &str, bit: u8| {
        if class
            .functions
            .iter()
            .any(|function| function.generated && function.name == name)
        {
            bit
        } else {
            0
        }
    };
    let data = class.is_data.then(|| prism_typed_tree::DataClassDef {
        name: String::new(),
        properties: Vec::new(),
        only_val_properties: class.only_val_properties,
        glue: generated("equals", prism_typed_tree::DataClassDef::EQUALS)
            | generated("hashCode", prism_typed_tree::DataClassDef::HASH_CODE)
            | generated("toString", prism_typed_tree::DataClassDef::TO_STRING),
        inherited: 0,
    });
    // The member a `for` loop over the class's objects takes its list from (`state-objects`
    // D11), which only the bundled library declares.
    let iteration_list = class
        .functions
        .iter()
        .find(|function| function.modifiers.gives_iteration_list)
        .map(|function| prism_typed_tree::hierarchy::function_key_of(&function.name, None));
    let class = prism_typed_tree::ClassDef {
        checked,
        imported: true,
        hierarchy: class_hierarchy_from_abi(class),
        data,
        opaque: false,
        iteration_list,
    };
    (fields, class)
}

/// The type arguments a supertype an entry records is given, in the type parameters of the
/// entry's class.
fn supertype_arguments(ty: &AbiType, parameters: &[TypeParameter]) -> Vec<Type> {
    match ty {
        AbiType::Nominal { args, .. } => args
            .iter()
            .map(|argument| type_from_abi(argument, parameters))
            .collect(),
        _ => Vec::new(),
    }
}

/// The type parameters of a class's or an interface's entry: words, with their variance and
/// bounds (D17 of `generic-classes`).
pub fn class_type_parameters_from_abi(parameters: &[AbiTypeParameter]) -> Vec<TypeParameter> {
    let mut converted = bare_type_parameters_from_abi(parameters);
    for parameter in &mut converted {
        parameter.owner = prism_typed_tree::ParameterOwner::Class;
        parameter.is_word = true;
    }
    resolve_abi_upper_bounds(&mut converted, parameters);
    converted
}

/// The id of a supertype an entry records, when it is a class or an interface.
fn supertype_id(ty: &AbiType) -> Option<NominalId> {
    match ty {
        AbiType::Nominal {
            kind: NominalKind::Class | NominalKind::Interface,
            module,
            name,
            ..
        } => Some(NominalId::new(module.clone(), name.clone())),
        _ => None,
    }
}

/// The members of a class's or an interface's entry as its tables see them (D10 of
/// `interfaces-and-inheritance`), sorted by key.
fn table_members_from_abi(class: &prism_abi::AbiClass) -> Vec<prism_typed_tree::TableMember> {
    let interface = class.kind.is_interface();
    let open = |modifiers: &prism_abi::AbiModifiers| {
        interface
            || modifiers.is_open
            || modifiers.is_abstract
            || (modifiers.is_override
                && !modifiers.is_final
                && (class.is_open || class.is_abstract))
    };
    let parameters = class_type_parameters_from_abi(&class.type_parameters);
    let mut members = Vec::new();
    // Keyed by name here; the keys of overloads are given once the supertypes' records are
    // in (`TypeTable::assign_member_keys`, D2 of `class-constructors-and-overloads`).
    for function in &class.functions {
        members.push(prism_typed_tree::TableMember {
            key: format!("{}()", function.name),
            has_body: function.modifiers.has_body,
            is_open: open(&function.modifiers),
            is_override: function.modifiers.is_override,
            parameters: abi_signature(function, &parameters),
            signature: None,
        });
    }
    for property in &class.properties {
        let mut keys = vec![property.name.clone()];
        if property.is_var {
            keys.push(format!(
                "{}{}",
                property.name,
                prism_ast::decl::SETTER_SUFFIX
            ));
        }
        for key in keys {
            members.push(prism_typed_tree::TableMember {
                key,
                has_body: property.modifiers.has_body,
                is_open: open(&property.modifiers),
                is_override: property.modifiers.is_override,
                parameters: prism_typed_tree::Signature {
                    parameters: Vec::new(),
                    vararg: None,
                },
                signature: None,
            });
        }
    }
    members.sort_by(|a, b| a.key.cmp(&b.key));
    members
}

/// The parameter types of the member `function` of an entry, as its declaration writes them,
/// in the entry's type parameters `parameters`.
pub fn abi_signature(
    function: &prism_abi::AbiMember,
    parameters: &[TypeParameter],
) -> prism_typed_tree::Signature {
    let vararg = function.params.iter().position(|p| p.is_vararg);
    prism_typed_tree::Signature {
        parameters: function
            .params
            .iter()
            .map(|parameter| type_from_abi(&parameter.ty, parameters))
            .collect(),
        vararg,
    }
}

/// Where the class of the entry `class` sits in its hierarchy.
pub fn class_hierarchy_from_abi(class: &prism_abi::AbiClass) -> prism_typed_tree::ClassHierarchy {
    let parameters = class_type_parameters_from_abi(&class.type_parameters);
    prism_typed_tree::ClassHierarchy {
        superclass: class.superclass.as_ref().and_then(supertype_id),
        interfaces: class.interfaces.iter().filter_map(supertype_id).collect(),
        superclass_arguments: class
            .superclass
            .as_ref()
            .map(|ty| supertype_arguments(ty, &parameters))
            .unwrap_or_default(),
        interface_arguments: class
            .interfaces
            .iter()
            .filter(|ty| supertype_id(ty).is_some())
            .map(|ty| supertype_arguments(ty, &parameters))
            .collect(),
        thunks: Vec::new(),
        is_open: class.is_open,
        is_abstract: class.is_abstract,
        members: table_members_from_abi(class),
    }
}

/// The record of the interface of the entry `class`.
pub fn interface_from_abi(class: &prism_abi::AbiClass) -> prism_typed_tree::InterfaceDef {
    let parameters = class_type_parameters_from_abi(&class.type_parameters);
    prism_typed_tree::InterfaceDef {
        supertypes: class.interfaces.iter().filter_map(supertype_id).collect(),
        supertype_arguments: class
            .interfaces
            .iter()
            .filter(|ty| supertype_id(ty).is_some())
            .map(|ty| supertype_arguments(ty, &parameters))
            .collect(),
        parameters,
        is_fun: class.kind == prism_ast::ClassKind::FunInterface,
        imported: true,
        members: table_members_from_abi(class),
        opaque: false,
    }
}

/// The class record of a definition an ABI records, when it is a class's (not an interface's).
pub fn class_definition_from_abi(
    definition: &AbiTypeDefinition,
) -> Option<prism_typed_tree::ClassDef> {
    match &definition.members {
        AbiTypeMembers::Class(class) if !class.kind.is_interface() => {
            Some(class_contents_from_abi(class).1)
        }
        AbiTypeMembers::PrivateClass { kind, superclass } if !kind.is_interface() => {
            Some(prism_typed_tree::ClassDef {
                checked: Vec::new(),
                imported: true,
                hierarchy: prism_typed_tree::ClassHierarchy {
                    superclass: superclass.as_ref().and_then(supertype_id),
                    ..prism_typed_tree::ClassHierarchy::default()
                },
                data: None,
                opaque: false,
                iteration_list: None,
            })
        }
        _ => None,
    }
}

/// The interface record of a definition an ABI records, when it is an interface's.
pub fn interface_definition_from_abi(
    definition: &AbiTypeDefinition,
) -> Option<prism_typed_tree::InterfaceDef> {
    match &definition.members {
        AbiTypeMembers::Class(class) if class.kind.is_interface() => {
            Some(interface_from_abi(class))
        }
        AbiTypeMembers::PrivateClass { kind, .. } if kind.is_interface() => {
            Some(prism_typed_tree::InterfaceDef {
                is_fun: *kind == prism_ast::ClassKind::FunInterface,
                imported: true,
                ..prism_typed_tree::InterfaceDef::default()
            })
        }
        _ => None,
    }
}

/// The type-table entry of a struct or enum definition an ABI records: its id, its definition
/// and its marker, as an importer records them ([`crate::TypeChecker::ingest_file_abi`]) and as
/// the program-wide table of instance units is built from Phase 1a definitions (D13 of
/// `instance-cache`).
pub fn type_definition_from_abi(
    definition: &AbiTypeDefinition,
) -> (NominalId, TypeDef, NominalMarker) {
    let id = NominalId::new(definition.module.clone(), definition.name.clone());
    let parameters = type_parameters_from_abi(&definition.type_parameters);
    let convert = |ty: &AbiType| type_from_abi(ty, &parameters);
    let type_definition = match &definition.members {
        AbiTypeMembers::Fields(fields) => TypeDef::Struct {
            parameters: parameters.clone(),
            fields: fields
                .iter()
                .map(|(name, is_var, ty)| (name.clone(), *is_var, convert(ty)))
                .collect(),
        },
        AbiTypeMembers::Variants(variants) => TypeDef::Enum {
            parameters: parameters.clone(),
            variants: variants
                .iter()
                .map(|(name, payloads)| (name.clone(), payloads.iter().map(convert).collect()))
                .collect(),
        },
        // What another file sees of a class's contents (D18 of `classes`): the stored
        // properties its entry gives, in the entry's order.
        AbiTypeMembers::Class(class) => TypeDef::Struct {
            parameters: Vec::new(),
            fields: class_contents_from_abi(class).0,
        },
        AbiTypeMembers::PrivateClass { .. } => TypeDef::Struct {
            parameters: Vec::new(),
            fields: Vec::new(),
        },
    };
    let marker = NominalMarker {
        marker: definition.marker,
        parameters: definition.marker_parameters.clone(),
    };
    (id, type_definition, marker)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_primitive_subtyping_and_immutability() {
        assert!(Type::Int.is_assignable_to(&Type::Int));
        assert!(Type::Char.is_assignable_to(&Type::Char));
        // No implicit widening
        assert!(!Type::Int.is_assignable_to(&Type::Double));
        assert!(!Type::Double.is_assignable_to(&Type::Int));
        assert!(!Type::String.is_assignable_to(&Type::Int));
    }

    /// `uniform-words` D6: a value with a word form is an `Any`, and nothing else involves it.
    #[test]
    fn values_with_a_word_form_are_assignable_to_any() {
        let nullable = |ty: Type| Type::Nullable(Box::new(ty));
        let share = Type::Rc(Box::new(Type::String));
        for ty in [
            Type::Int,
            Type::Double,
            Type::Bool,
            Type::Char,
            Type::String,
            share.clone(),
            Type::Any,
        ] {
            assert!(ty.is_assignable_to(&Type::Any), "{}", ty);
            assert!(ty.is_assignable_to(&nullable(Type::Any)), "{}", ty);
            // A nullable is only an `Any?`.
            assert!(
                !nullable(ty.clone()).is_assignable_to(&Type::Any),
                "{}?",
                ty
            );
            assert!(
                nullable(ty.clone()).is_assignable_to(&nullable(Type::Any)),
                "{}?",
                ty
            );
        }
        // `null` is an `Any?`, and no `Any`.
        assert!(nullable(Type::Nothing).is_assignable_to(&nullable(Type::Any)));
        assert!(!nullable(Type::Nothing).is_assignable_to(&Type::Any));
        // What has no word form yet.
        let reference = Type::Reference {
            mutable: false,
            inner: Box::new(Type::Double),
        };
        for ty in [
            Type::Unit,
            Type::Heap(Box::new(Type::Int)),
            Type::List(Box::new(Type::Any)),
            Type::plain_struct(NominalId::new("main", "P")),
            Type::function(false, Vec::new(), Type::Unit),
            reference,
        ] {
            assert!(!ty.is_assignable_to(&Type::Any), "{}", ty);
            assert!(!ty.is_assignable_to(&nullable(Type::Any)), "{}", ty);
        }
        // No conversion leaves `Any` but a cast.
        for ty in [Type::Double, share, Type::Bool, nullable(Type::Double)] {
            assert!(!Type::Any.is_assignable_to(&ty), "{}", ty);
            assert!(!nullable(Type::Any).is_assignable_to(&ty), "{}", ty);
        }
        // Generic types stay invariant.
        let list = |ty: Type| Type::List(Box::new(ty));
        assert!(!list(Type::Double).is_assignable_to(&list(Type::Any)));
        assert!(!Type::Rc(Box::new(Type::Double)).is_assignable_to(&Type::Rc(Box::new(Type::Any))));
        // Branches join to `Any` when one of them is one, and never otherwise.
        assert_eq!(Type::Any.join(&Type::Double), Some(Type::Any));
        assert_eq!(
            Type::Char.join(&nullable(Type::Any)),
            Some(nullable(Type::Any))
        );
        assert_eq!(Type::Int.join(&Type::Char), None);
    }

    #[test]
    fn any_comes_back_from_an_abi_as_the_built_in_type() {
        let any = AbiType::Prim(PrimKind::Any);
        assert_eq!(type_from_abi(&any, &[]), Type::Any);
        assert_eq!(
            type_from_abi(&AbiType::Nullable(Box::new(any)), &[]),
            Type::Nullable(Box::new(Type::Any))
        );
    }

    /// `interfaces-and-inheritance` D2: a class is each of its supertypes, an interface each
    /// of its super-interfaces, both are `Any`, and nothing converts down. Two classes join to
    /// their nearest common superclass, else to `Any`.
    #[test]
    fn classes_and_interfaces_are_subtypes_of_their_supertypes() {
        use prism_typed_tree::{ClassDef, ClassHierarchy, InterfaceDef, TypeTable};
        let id = |name: &str| NominalId::new("main", name);
        let mut table = TypeTable::new();
        table.insert_interface(id("Named"), InterfaceDef::default());
        table.insert_interface(
            id("Titled"),
            InterfaceDef {
                supertypes: vec![id("Named")],
                ..Default::default()
            },
        );
        let class = |superclass: Option<&str>, interfaces: &[&str]| ClassDef {
            hierarchy: ClassHierarchy {
                superclass: superclass.map(id),
                interfaces: interfaces.iter().map(|name| id(name)).collect(),
                is_open: true,
                ..Default::default()
            },
            ..Default::default()
        };
        table.insert_class(id("Shape"), class(None, &["Titled"]));
        table.insert_class(id("Circle"), class(Some("Shape"), &[]));
        table.insert_class(id("Square"), class(Some("Shape"), &[]));
        table.insert_class(id("Other"), class(None, &[]));
        let class_type = |name: &str| Type::plain_class(id(name));
        let interface_type = |name: &str| Type::plain_interface(id(name));
        let up = |from: &Type, to: &Type| from.is_assignable_in(to, &table);
        assert!(up(&class_type("Circle"), &class_type("Shape")));
        assert!(up(&class_type("Circle"), &interface_type("Named")));
        assert!(up(&interface_type("Titled"), &interface_type("Named")));
        assert!(up(&interface_type("Named"), &Type::Any));
        assert!(up(&class_type("Circle"), &Type::Any));
        assert!(up(
            &class_type("Circle").nullable(),
            &interface_type("Named").nullable()
        ));
        assert!(!up(&class_type("Shape"), &class_type("Circle")));
        assert!(!up(&interface_type("Named"), &class_type("Shape")));
        assert!(!up(&class_type("Other"), &interface_type("Named")));
        assert!(!up(&class_type("Circle").nullable(), &class_type("Shape")));
        // Without the hierarchy a class is only itself.
        assert!(!class_type("Circle").is_assignable_to(&class_type("Shape")));
        assert_eq!(
            class_type("Circle").join_in(&class_type("Square"), &table),
            Some(class_type("Shape"))
        );
        assert_eq!(
            class_type("Circle").join_in(&class_type("Other"), &table),
            Some(Type::Any)
        );
        assert_eq!(
            class_type("Circle").join_in(&class_type("Shape").nullable(), &table),
            Some(class_type("Shape").nullable())
        );
    }

    #[test]
    fn test_nothing_bottom_type_subtyping() {
        assert!(Type::Nothing.is_assignable_to(&Type::Int));
        assert!(Type::Nothing.is_assignable_to(&Type::String));
        assert!(Type::Nothing.is_assignable_to(&Type::Unit));
        assert!(Type::Nothing.is_assignable_to(&Type::Nullable(Box::new(Type::Int))));
        // Nothing is not a supertype
        assert!(!Type::Int.is_assignable_to(&Type::Nothing));
    }

    #[test]
    fn test_nullable_subtyping() {
        let opt_int = Type::Nullable(Box::new(Type::Int));
        assert!(Type::Int.is_assignable_to(&opt_int));
        assert!(!opt_int.is_assignable_to(&Type::Int));
        assert!(!Type::String.is_assignable_to(&opt_int));
    }

    #[test]
    fn test_reference_subtyping() {
        let r_mut = Type::Reference {
            mutable: true,
            inner: Box::new(Type::Int),
        };
        let r_shared = Type::Reference {
            mutable: false,
            inner: Box::new(Type::Int),
        };
        // &mut Int can coerce to &Int
        assert!(r_mut.is_assignable_to(&r_shared));
        // &Int cannot coerce to &mut Int
        assert!(!r_shared.is_assignable_to(&r_mut));
    }

    #[test]
    fn test_nominal_identity_equality() {
        let a_user = Type::plain_struct(NominalId::new("a/lib", "User"));
        let b_user = Type::plain_struct(NominalId::new("b/lib", "User"));
        let a_enum = Type::plain_enum(NominalId::new("a/lib", "User"));
        assert!(a_user.is_assignable_to(&a_user.clone()));
        assert!(!a_user.is_assignable_to(&b_user));
        assert!(!a_user.is_assignable_to(&a_enum));
        assert!(!a_enum.is_assignable_to(&a_user));
        assert!(Type::Opaque("T".into()).is_assignable_to(&Type::Opaque("T".into())));
        assert!(!Type::Opaque("User".into()).is_assignable_to(&a_user));
    }

    #[test]
    fn test_error_sentinel_unification() {
        assert!(Type::Error.is_assignable_to(&Type::Int));
        assert!(Type::Int.is_assignable_to(&Type::Error));
        assert!(Type::Error.is_assignable_to(&Type::Error));
    }

    #[test]
    fn references_are_invariant_in_their_referent() {
        let shared = |t: Type| Type::Reference {
            mutable: false,
            inner: Box::new(t),
        };
        let mutable = |t: Type| Type::Reference {
            mutable: true,
            inner: Box::new(t),
        };
        let nullable_int = Type::Nullable(Box::new(Type::Int));
        // A reference cannot change its referent's representation.
        assert!(!shared(Type::Int).is_assignable_to(&shared(nullable_int.clone())));
        assert!(!mutable(Type::Int).is_assignable_to(&mutable(nullable_int.clone())));
        assert!(!mutable(Type::Int).is_assignable_to(&shared(nullable_int.clone())));
        assert!(!shared(Type::Nothing).is_assignable_to(&shared(Type::Int)));
        // `&mut` weakens to `&`, at the top and behind shared borrows only.
        assert!(mutable(Type::Int).is_assignable_to(&shared(Type::Int)));
        assert!(shared(mutable(Type::Int)).is_assignable_to(&shared(shared(Type::Int))));
        assert!(mutable(mutable(Type::Int)).is_assignable_to(&shared(shared(Type::Int))));
        assert!(!mutable(mutable(Type::Int)).is_assignable_to(&mutable(shared(Type::Int))));
        assert!(!shared(Type::Int).is_assignable_to(&mutable(Type::Int)));
        // Nullable references keep the nullable rules.
        assert!(shared(Type::Int).is_assignable_to(&Type::Nullable(Box::new(shared(Type::Int)))));
        assert!(Type::Nullable(Box::new(mutable(Type::Int)))
            .is_assignable_to(&Type::Nullable(Box::new(shared(Type::Int)))));
        // The error type is still absorbed behind a reference.
        assert!(shared(Type::Error).is_assignable_to(&shared(Type::Int)));
        assert!(mutable(Type::Int).is_assignable_to(&mutable(Type::Error)));
    }
}
