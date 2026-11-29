//! A randomized test of the ABI codec (review of `precompiled-library`): random ABIs with
//! every variant and every field drawn at random round-trip exactly, every prefix of an
//! encoding is rejected, and a value changed at any one draw (a field, a length, a variant)
//! hashes differently, so that a field swapped, truncated or flattened by the codec, or one the
//! ABI hash leaves out, cannot pass unnoticed.

use crate::codec::{decode, encode};
use prism_abi::{
    AbiClass, AbiFieldDefault, AbiMember, AbiModifiers, AbiParameter, AbiProperty, AbiReceiver,
    AbiType, AbiTypeDefinition, AbiTypeMembers, AbiTypeParameter, ContentHash, ExportedSymbol,
    FileAbi, FunctionKind, NominalHeader, NominalKind, PrimKind,
};
use prism_ast::{
    ClassKind, DefaultInputs, ParameterKind, ReceiverMode, TypeMarker, Variance, Visibility,
};

/// A deterministic source of draws; the draw numbered `changed_at`, if any, takes another
/// value than the one the seed gives. The fields the ABI hash leaves out on purpose are drawn
/// from a second sequence ([`Draws::unhashed`]), which no change touches: type parameters'
/// names (types name a parameter by its index), a function parameter's default inputs (its
/// default's text is hashed, and they follow from it), a member parameter's default text (its
/// generator is the class's, and a caller depends on its inputs alone), a struct field
/// default's inputs.
struct Draws {
    state: u64,
    unhashed_state: u64,
    count: u64,
    changed_at: Option<u64>,
}

fn next(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

impl Draws {
    fn new(seed: u64, changed_at: Option<u64>) -> Self {
        Draws {
            state: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
            unhashed_state: seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1,
            count: 0,
            changed_at,
        }
    }

    /// A number below `bound` (at least 1).
    fn below(&mut self, bound: u64) -> u64 {
        let mut value = next(&mut self.state) % bound;
        if self.changed_at == Some(self.count) {
            value = (value + 1) % bound;
        }
        self.count += 1;
        value
    }

    /// A number below `bound` for a field the ABI hash leaves out on purpose.
    fn unhashed(&mut self, bound: u64) -> u64 {
        next(&mut self.unhashed_state) % bound
    }

    /// A name the ABI hash leaves out on purpose.
    fn unhashed_name(&mut self) -> String {
        ["T", "U", "Élément"][self.unhashed(3) as usize].to_string()
    }

    fn flag(&mut self) -> bool {
        self.below(2) == 1
    }

    fn string(&mut self) -> String {
        let length = self.below(3);
        (0..length)
            .map(|_| ["a", "b", "é"][self.below(3) as usize])
            .collect()
    }

    fn option<T>(&mut self, value: impl FnOnce(&mut Self) -> T) -> Option<T> {
        self.flag().then(|| value(self))
    }

    fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> T) -> Vec<T> {
        let length = self.below(3);
        (0..length).map(|_| item(self)).collect()
    }

    fn visibility(&mut self) -> Visibility {
        [
            Visibility::Private,
            Visibility::Package,
            Visibility::Internal,
            Visibility::Public,
            Visibility::Protected,
        ][self.below(5) as usize]
    }

    fn marker(&mut self) -> Option<TypeMarker> {
        self.option(|draws| [TypeMarker::Copy, TypeMarker::Clone][draws.below(2) as usize])
    }

    fn markers(&mut self) -> Vec<u32> {
        self.list(|draws| draws.below(4) as u32)
    }

    fn nominal_kind(&mut self) -> NominalKind {
        [
            NominalKind::Struct,
            NominalKind::Enum,
            NominalKind::Class,
            NominalKind::Interface,
            NominalKind::EnumClass,
        ][self.below(5) as usize]
    }

    fn parameter_kind(&mut self) -> ParameterKind {
        [ParameterKind::Plain, ParameterKind::Escaping][self.below(2) as usize]
    }

    fn function_kind(&mut self) -> FunctionKind {
        [
            FunctionKind::Prism,
            FunctionKind::Intrinsic,
            FunctionKind::External,
        ][self.below(3) as usize]
    }

    fn ty(&mut self, depth: u32) -> AbiType {
        let variants = if depth == 0 { 5 } else { 12 };
        match self.below(variants) {
            0 => AbiType::Prim(
                [
                    PrimKind::Byte,
                    PrimKind::Short,
                    PrimKind::Int,
                    PrimKind::Long,
                    PrimKind::Float,
                    PrimKind::Double,
                    PrimKind::Bool,
                    PrimKind::Char,
                    PrimKind::String,
                    PrimKind::Nothing,
                    PrimKind::Any,
                    PrimKind::WordArray,
                    PrimKind::IntArray,
                ][self.below(13) as usize],
            ),
            1 => AbiType::Unit,
            2 => AbiType::Range,
            3 => AbiType::Star,
            4 => AbiType::Parameter {
                index: self.below(4) as u32,
                name: self.unhashed_name(),
            },
            5 => AbiType::Nominal {
                kind: self.nominal_kind(),
                marker: self.marker(),
                marker_parameters: self.markers(),
                module: self.string(),
                name: self.string(),
                args: self.list(|draws| draws.ty(depth - 1)),
            },
            6 => AbiType::Unbound {
                name: self.string(),
                args: self.list(|draws| draws.ty(depth - 1)),
            },
            7 => AbiType::Nullable(Box::new(self.ty(depth - 1))),
            8 => AbiType::Ref {
                mutable: self.flag(),
                inner: Box::new(self.ty(depth - 1)),
            },
            9 => AbiType::Heap(Box::new(self.ty(depth - 1))),
            10 => AbiType::Rc(Box::new(self.ty(depth - 1))),
            _ => AbiType::Fn {
                compose: self.flag(),
                receiver: self.flag(),
                params: self.list(|draws| draws.ty(depth - 1)),
                kinds: self.list(Self::parameter_kind),
                ret: Box::new(self.ty(depth - 1)),
            },
        }
    }

    fn type_parameter(&mut self) -> AbiTypeParameter {
        AbiTypeParameter {
            name: self.unhashed_name(),
            bound: self.marker(),
            variance: [Variance::Invariant, Variance::Out, Variance::In][self.below(3) as usize],
            upper_bound: self.option(|draws| draws.ty(1)),
        }
    }

    /// A parameter of a function, or of a member when `member`. A vararg is never `escaping`
    /// (the parser rejects it).
    fn parameter(&mut self, member: bool) -> AbiParameter {
        let name = self.string();
        let ty = self.ty(2);
        let is_vararg = self.flag();
        let kind = match is_vararg {
            true => ParameterKind::Plain,
            false => self.parameter_kind(),
        };
        let has_default = self.flag();
        let (default, default_inputs) = match (has_default, member) {
            (false, _) => (None, DefaultInputs(self.unhashed(8))),
            (true, false) => (Some(self.string()), DefaultInputs(self.unhashed(8))),
            (true, true) => (
                Some(["1", "x + 1", "émis"][self.unhashed(3) as usize].to_string()),
                DefaultInputs(self.below(8)),
            ),
        };
        let inline_modifier = [
            prism_ast::InlineModifier::None,
            prism_ast::InlineModifier::Noinline,
            prism_ast::InlineModifier::Crossinline,
        ][self.below(3) as usize];
        AbiParameter {
            name,
            ty,
            kind,
            inline_modifier,
            default,
            default_inputs,
            is_vararg,
        }
    }

    fn function_parameter(&mut self) -> AbiParameter {
        self.parameter(false)
    }

    fn member_parameter(&mut self) -> AbiParameter {
        self.parameter(true)
    }

    fn modifiers(&mut self) -> AbiModifiers {
        AbiModifiers {
            is_open: self.flag(),
            is_abstract: self.flag(),
            is_override: self.flag(),
            is_final: self.flag(),
            has_body: self.flag(),
            tracks_caller: self.flag(),
            gives_iteration_list: self.flag(),
        }
    }

    fn member(&mut self) -> AbiMember {
        AbiMember {
            visibility: self.visibility(),
            modifiers: self.modifiers(),
            name: self.string(),
            is_compose: self.flag(),
            is_inline: self.flag(),
            is_operator: self.flag(),
            params: self.list(Self::member_parameter),
            return_type: self.option(|draws| draws.ty(1)),
            generated: self.flag(),
        }
    }

    fn property(&mut self) -> AbiProperty {
        AbiProperty {
            visibility: self.visibility(),
            modifiers: self.modifiers(),
            name: self.string(),
            is_var: self.flag(),
            ty: self.option(|draws| draws.ty(1)),
            setter_visibility: self.visibility(),
            default_getter: self.flag(),
            default_setter: self.flag(),
            compose_getter: self.flag(),
        }
    }

    fn class(&mut self) -> AbiClass {
        let mut class = AbiClass {
            kind: [
                ClassKind::Class,
                ClassKind::Interface,
                ClassKind::FunInterface,
            ][self.below(3) as usize],
            is_open: self.flag(),
            is_abstract: self.flag(),
            superclass: self.option(|draws| draws.ty(1)),
            interfaces: self.list(|draws| draws.ty(1)),
            constructors: self.list(Self::member),
            functions: self.list(Self::member),
            properties: self.list(Self::property),
            nested: self.list(Self::string),
            type_parameters: self.list(Self::type_parameter),
            is_data: false,
            only_val_properties: false,
            is_object: false,
            is_companion: false,
            is_sealed: false,
            sealed_subtypes: Vec::new(),
            hidden_sealed_subtypes: 0,
        };
        // Only a data class records whether its properties are all `val`.
        class.is_data = self.flag();
        class.only_val_properties = class.is_data && self.flag();
        // A class is an object, a companion object or neither; only a sealed one lists its
        // subtypes.
        match self.below(3) {
            0 => {}
            1 => class.is_object = true,
            _ => class.is_companion = true,
        }
        class.is_sealed = self.flag();
        if class.is_sealed {
            class.sealed_subtypes = self.list(Self::string);
            class.hidden_sealed_subtypes = self.below(3) as u32;
        }
        class
    }

    fn fields(&mut self) -> Vec<(String, bool, AbiType)> {
        self.list(|draws| (draws.string(), draws.flag(), draws.ty(1)))
    }

    fn definition(&mut self) -> AbiTypeDefinition {
        AbiTypeDefinition {
            module: self.string(),
            name: self.string(),
            type_parameters: self.list(Self::type_parameter),
            marker: self.marker(),
            marker_parameters: self.markers(),
            members: match self.below(4) {
                0 => AbiTypeMembers::Fields(self.fields()),
                1 => AbiTypeMembers::Variants(
                    self.list(|draws| (draws.string(), draws.list(|draws| draws.ty(1)))),
                ),
                2 => AbiTypeMembers::Class(Box::new(self.class())),
                _ => AbiTypeMembers::PrivateClass {
                    kind: [
                        ClassKind::Class,
                        ClassKind::Interface,
                        ClassKind::FunInterface,
                    ][self.below(3) as usize],
                    superclass: self.option(|draws| draws.ty(1)),
                },
            },
            equality: self.flag(),
            drop_hook: self.flag(),
            clone_hook: self.flag(),
            keeper: self.flag(),
            embedded: self.option(|draws| draws.below(4) as usize),
            enum_class: self.option(Self::string),
        }
    }

    fn symbol(&mut self) -> ExportedSymbol {
        match self.below(6) {
            0 => ExportedSymbol::Function {
                visibility: self.visibility(),
                kind: self.function_kind(),
                is_compose: self.flag(),
                is_inline: self.flag(),
                is_operator: self.flag(),
                drives_composition: self.flag(),
                track_caller: self.flag(),
                asserts: self.flag(),
                true_for_null: self.flag(),
                receiver: self.option(|draws| AbiReceiver {
                    mode: [
                        ReceiverMode::Shared,
                        ReceiverMode::Mutable,
                        ReceiverMode::Consuming,
                    ][draws.below(3) as usize],
                    ty: draws.ty(1),
                }),
                context: self.option(|draws| draws.ty(1)),
                name: self.string(),
                type_parameters: self.list(Self::type_parameter),
                params: self.list(Self::function_parameter),
                return_type: self.ty(2),
            },
            1 => {
                // One visibility and one default for each field.
                let fields = self.fields();
                let field_visibilities = fields.iter().map(|_| self.visibility()).collect();
                let field_defaults = fields
                    .iter()
                    .map(|_| {
                        self.option(|draws| AbiFieldDefault {
                            syntax: draws.string(),
                            inputs: DefaultInputs(draws.unhashed(8)),
                        })
                    })
                    .collect();
                ExportedSymbol::Struct {
                    visibility: self.visibility(),
                    name: self.string(),
                    type_parameters: self.list(Self::type_parameter),
                    marker: self.marker(),
                    marker_parameters: self.markers(),
                    fields,
                    field_visibilities,
                    field_defaults,
                    equality: self.flag(),
                    drop_hook: self.flag(),
                    clone_hook: self.flag(),
                    keeper: self.flag(),
                    embedded: self.option(|draws| draws.below(4) as usize),
                }
            }
            2 => ExportedSymbol::Enum {
                visibility: self.visibility(),
                name: self.string(),
                type_parameters: self.list(Self::type_parameter),
                marker: self.marker(),
                marker_parameters: self.markers(),
                variants: self.list(|draws| (draws.string(), draws.list(|draws| draws.ty(1)))),
                equality: self.flag(),
                drop_hook: self.flag(),
                clone_hook: self.flag(),
                enum_class: self.option(Self::string),
            },
            3 => ExportedSymbol::Var {
                visibility: self.visibility(),
                name: self.string(),
                ty: self.ty(2),
                is_const: self.flag(),
            },
            4 => ExportedSymbol::Class {
                visibility: self.visibility(),
                name: self.string(),
                class: self.class(),
            },
            _ => ExportedSymbol::ExtensionProperty {
                visibility: self.visibility(),
                kind: self.function_kind(),
                type_parameters: self.list(Self::type_parameter),
                receiver: self.ty(1),
                name: self.string(),
                ty: self.ty(2),
                writable: self.flag(),
                track_caller: self.flag(),
                observable_read: self.flag(),
                compose_getter: self.flag(),
            },
        }
    }

    /// A random ABI. Its `in_library` and `abi_hash`, which no hash covers, are fixed.
    fn abi(&mut self) -> FileAbi {
        FileAbi {
            package: self.option(Self::string),
            module: self.string(),
            in_library: true,
            symbols: self.list(Self::symbol),
            type_definitions: self.list(Self::definition),
            abi_hash: ContentHash([7; 32]),
        }
    }
}

fn abi(seed: u64, changed_at: Option<u64>) -> (FileAbi, u64) {
    let mut draws = Draws::new(seed, changed_at);
    let abi = draws.abi();
    (abi, draws.count)
}

/// Random ABIs round-trip exactly, re-encode to the same bytes, keep their hash, and every
/// prefix of their encoding decodes to nothing; so do the headers of their types.
#[test]
fn random_abis_round_trip() {
    for seed in 0..400 {
        let (abi, _) = abi(seed, None);
        let bytes = encode(&abi);
        let decoded = decode::<FileAbi>(&bytes).unwrap_or_else(|| panic!("seed {}", seed));
        assert_eq!(decoded, abi, "seed {}", seed);
        assert_eq!(encode(&decoded), bytes, "seed {}", seed);
        assert_eq!(
            decoded.computed_hash(),
            abi.computed_hash(),
            "seed {}",
            seed
        );
        for length in 0..bytes.len() {
            assert_eq!(
                decode::<FileAbi>(&bytes[..length]),
                None,
                "seed {}, prefix {}",
                seed,
                length
            );
        }
        let headers: Vec<(String, NominalHeader)> = abi
            .type_definitions
            .iter()
            .map(|definition| {
                let mut draws = Draws::new(seed ^ definition.name.len() as u64, None);
                (
                    definition.name.clone(),
                    NominalHeader {
                        kind: draws.nominal_kind(),
                        marker: draws.marker(),
                        marker_parameters: draws.markers(),
                    },
                )
            })
            .collect();
        assert_eq!(decode(&encode(&headers)), Some(headers), "seed {}", seed);
    }
}

/// The last field name on the pretty-printed lines of `before` up to where `after` first
/// differs from it, with the type that holds it: `AbiTypeParameter.name`.
fn first_difference(before: &str, after: &str) -> String {
    let before: Vec<&str> = before.lines().collect();
    let after: Vec<&str> = after.lines().collect();
    let line = (0..before.len().min(after.len()))
        .find(|&line| before[line] != after[line])
        .unwrap_or(before.len().min(after.len()));
    let field = before
        .get(line)
        .map(|text| text.trim().split(':').next().unwrap_or_default())
        .unwrap_or_default();
    // The innermost enclosing `Name {` line: the one whose indentation is less than the
    // field's.
    let indentation = |text: &str| text.len() - text.trim_start().len();
    let depth = before.get(line).map_or(0, |text| indentation(text));
    let owner = before[..line]
        .iter()
        .rev()
        .find(|text| indentation(text) < depth && text.trim_end().ends_with('{'))
        .map(|text| text.trim().trim_end_matches('{').trim())
        .unwrap_or_default();
    format!("{}.{}", owner, field)
}

/// An ABI changed at any one draw (a field, a length, a variant; the same seed otherwise) is
/// another value with another encoding, which decodes to it: the codec flattens nothing. Its
/// ABI hash differs too, except for the fields the hash leaves out on purpose.
#[test]
fn every_change_of_a_random_abi_changes_its_encoding_and_hash() {
    let mut compared = 0;
    let mut unhashed = std::collections::BTreeSet::new();
    for seed in 0..200 {
        let (abi_before, count) = abi(seed, None);
        let bytes = encode(&abi_before);
        let hash = abi_before.computed_hash();
        for changed_at in 0..count {
            let (changed, _) = abi(seed, Some(changed_at));
            if changed == abi_before {
                continue;
            }
            compared += 1;
            let changed_bytes = encode(&changed);
            assert_ne!(changed_bytes, bytes, "seed {}, draw {}", seed, changed_at);
            assert_eq!(decode::<FileAbi>(&changed_bytes), Some(changed.clone()));
            if changed.computed_hash() == hash {
                unhashed.insert(first_difference(
                    &format!("{:#?}", abi_before),
                    &format!("{:#?}", changed),
                ));
            }
        }
    }
    assert!(compared > 1000, "{} changes compared", compared);
    assert!(unhashed.is_empty(), "{:#?}", unhashed);
}

/// A byte of an encoding changed never makes the decoder panic: it decodes to nothing or to
/// some value.
#[test]
fn a_changed_byte_never_panics_the_decoder() {
    for seed in 0..60 {
        let (abi, _) = abi(seed, None);
        let bytes = encode(&abi);
        for position in 0..bytes.len() {
            for flip in [1u8, 0x80, 0xFF] {
                let mut changed = bytes.clone();
                changed[position] ^= flip;
                let _ = decode::<FileAbi>(&changed);
            }
        }
    }
}
