//! The canonical binary encoding of a file's ABI (D8 of `precompiled-library`), in the style of
//! [`crate::codec`]: what the precompiled library ships of each library file so that a program
//! takes its Phase 1 from the image instead of parsing the file.
//!
//! A wrong ABI from the image is a miscompiled program, so every value round-trips exactly:
//! each [`Codec`] implementation destructures its struct or matches its enum exhaustively,
//! without `..` and without a wildcard arm, so that a field or variant added to `prism-abi` is a
//! compile error here until it is encoded. The bytes are a function of the value alone.

use crate::codec::{Codec, Decoder, Encoder};
use prism_abi::{
    AbiClass, AbiFieldDefault, AbiMember, AbiModifiers, AbiParameter, AbiProperty, AbiReceiver,
    AbiType, AbiTypeDefinition, AbiTypeMembers, AbiTypeParameter, ContentHash, ExportedSymbol,
    FileAbi, FunctionKind, NominalHeader, NominalKind, PrimKind,
};
use prism_ast::{ClassKind, DefaultInputs, InlineModifier, ReceiverMode, Variance, Visibility};

impl Codec for ContentHash {
    fn encode(&self, encoder: &mut Encoder) {
        self.0.encode(encoder);
    }
    fn decode(decoder: &mut Decoder) -> Option<Self> {
        Some(ContentHash(decoder.decode()?))
    }
}

impl Codec for DefaultInputs {
    fn encode(&self, encoder: &mut Encoder) {
        let DefaultInputs(bits) = self;
        encoder.u64(*bits);
    }
    fn decode(decoder: &mut Decoder) -> Option<Self> {
        Some(DefaultInputs(decoder.u64()?))
    }
}

/// Implements [`Codec`] for a field-less enum as one tag byte, its variants in the order given.
macro_rules! tag_codec {
    ($type:ty { $($variant:path = $tag:literal),* $(,)? }) => {
        impl Codec for $type {
            fn encode(&self, encoder: &mut Encoder) {
                encoder.u8(match self {
                    $($variant => $tag,)*
                });
            }
            fn decode(decoder: &mut Decoder) -> Option<Self> {
                Some(match decoder.u8()? {
                    $($tag => $variant,)*
                    _ => return None,
                })
            }
        }
    };
}

tag_codec!(Visibility {
    Visibility::Private = 0,
    Visibility::Package = 1,
    Visibility::Internal = 2,
    Visibility::Public = 3,
    Visibility::Protected = 4,
});

tag_codec!(ReceiverMode {
    ReceiverMode::Shared = 0,
    ReceiverMode::Mutable = 1,
    ReceiverMode::Consuming = 2,
});

tag_codec!(Variance {
    Variance::Invariant = 0,
    Variance::Out = 1,
    Variance::In = 2,
});

tag_codec!(ClassKind {
    ClassKind::Class = 0,
    ClassKind::Interface = 1,
    ClassKind::FunInterface = 2,
});

tag_codec!(FunctionKind {
    FunctionKind::Prism = 0,
    FunctionKind::Intrinsic = 1,
    FunctionKind::External = 2,
});

tag_codec!(NominalKind {
    NominalKind::Struct = 0,
    NominalKind::Enum = 1,
    NominalKind::Class = 2,
    NominalKind::Interface = 3,
    NominalKind::EnumClass = 4,
});

tag_codec!(PrimKind {
    PrimKind::Byte = 0,
    PrimKind::Short = 1,
    PrimKind::Int = 2,
    PrimKind::Long = 3,
    PrimKind::Float = 4,
    PrimKind::Double = 5,
    PrimKind::Bool = 6,
    PrimKind::Char = 7,
    PrimKind::String = 8,
    PrimKind::Nothing = 9,
    PrimKind::Any = 10,
    PrimKind::WordArray = 11,
    PrimKind::IntArray = 12,
});

impl Codec for NominalHeader {
    fn encode(&self, encoder: &mut Encoder) {
        let NominalHeader {
            kind,
            marker,
            marker_parameters,
        } = self;
        kind.encode(encoder);
        marker.encode(encoder);
        marker_parameters.encode(encoder);
    }
    fn decode(decoder: &mut Decoder) -> Option<Self> {
        Some(NominalHeader {
            kind: decoder.decode()?,
            marker: decoder.decode()?,
            marker_parameters: decoder.decode()?,
        })
    }
}

impl Codec for AbiTypeParameter {
    fn encode(&self, encoder: &mut Encoder) {
        let AbiTypeParameter {
            name,
            bound,
            variance,
            upper_bound,
        } = self;
        name.encode(encoder);
        bound.encode(encoder);
        variance.encode(encoder);
        upper_bound.encode(encoder);
    }
    fn decode(decoder: &mut Decoder) -> Option<Self> {
        Some(AbiTypeParameter {
            name: decoder.decode()?,
            bound: decoder.decode()?,
            variance: decoder.decode()?,
            upper_bound: decoder.decode()?,
        })
    }
}

impl Codec for AbiType {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            AbiType::Prim(kind) => {
                encoder.u8(0);
                kind.encode(encoder);
            }
            AbiType::Unit => encoder.u8(1),
            AbiType::Nominal {
                kind,
                marker,
                marker_parameters,
                module,
                name,
                args,
            } => {
                encoder.u8(2);
                kind.encode(encoder);
                marker.encode(encoder);
                marker_parameters.encode(encoder);
                module.encode(encoder);
                name.encode(encoder);
                args.encode(encoder);
            }
            AbiType::Range => encoder.u8(3),
            AbiType::Parameter { index, name } => {
                encoder.u8(4);
                index.encode(encoder);
                name.encode(encoder);
            }
            AbiType::Unbound { name, args } => {
                encoder.u8(5);
                name.encode(encoder);
                args.encode(encoder);
            }
            AbiType::Nullable(inner) => {
                encoder.u8(6);
                inner.encode(encoder);
            }
            AbiType::Ref { mutable, inner } => {
                encoder.u8(7);
                mutable.encode(encoder);
                inner.encode(encoder);
            }
            AbiType::Heap(inner) => {
                encoder.u8(8);
                inner.encode(encoder);
            }
            AbiType::Rc(inner) => {
                encoder.u8(9);
                inner.encode(encoder);
            }
            // Tag 10 was the built-in list ABI type, retired by `kotlin-collections`.
            AbiType::Fn {
                compose,
                receiver,
                params,
                kinds,
                ret,
            } => {
                encoder.u8(11);
                compose.encode(encoder);
                receiver.encode(encoder);
                params.encode(encoder);
                kinds.encode(encoder);
                ret.encode(encoder);
            }
            AbiType::Star => encoder.u8(12),
        }
    }
    fn decode(decoder: &mut Decoder) -> Option<Self> {
        Some(match decoder.u8()? {
            0 => AbiType::Prim(decoder.decode()?),
            1 => AbiType::Unit,
            2 => AbiType::Nominal {
                kind: decoder.decode()?,
                marker: decoder.decode()?,
                marker_parameters: decoder.decode()?,
                module: decoder.decode()?,
                name: decoder.decode()?,
                args: decoder.decode()?,
            },
            3 => AbiType::Range,
            4 => AbiType::Parameter {
                index: decoder.decode()?,
                name: decoder.decode()?,
            },
            5 => AbiType::Unbound {
                name: decoder.decode()?,
                args: decoder.decode()?,
            },
            6 => AbiType::Nullable(decoder.decode()?),
            7 => AbiType::Ref {
                mutable: decoder.decode()?,
                inner: decoder.decode()?,
            },
            8 => AbiType::Heap(decoder.decode()?),
            9 => AbiType::Rc(decoder.decode()?),
            // Tag 10 was the built-in list ABI type, retired by `kotlin-collections`.
            11 => AbiType::Fn {
                compose: decoder.decode()?,
                receiver: decoder.decode()?,
                params: decoder.decode()?,
                kinds: decoder.decode()?,
                ret: decoder.decode()?,
            },
            12 => AbiType::Star,
            _ => return None,
        })
    }
}

impl Codec for AbiReceiver {
    fn encode(&self, encoder: &mut Encoder) {
        let AbiReceiver { mode, ty } = self;
        mode.encode(encoder);
        ty.encode(encoder);
    }
    fn decode(decoder: &mut Decoder) -> Option<Self> {
        Some(AbiReceiver {
            mode: decoder.decode()?,
            ty: decoder.decode()?,
        })
    }
}

tag_codec!(InlineModifier {
    InlineModifier::None = 0,
    InlineModifier::Noinline = 1,
    InlineModifier::Crossinline = 2,
});

impl Codec for AbiParameter {
    fn encode(&self, encoder: &mut Encoder) {
        let AbiParameter {
            name,
            ty,
            kind,
            inline_modifier,
            default,
            default_inputs,
            is_vararg,
        } = self;
        name.encode(encoder);
        ty.encode(encoder);
        kind.encode(encoder);
        inline_modifier.encode(encoder);
        default.encode(encoder);
        default_inputs.encode(encoder);
        is_vararg.encode(encoder);
    }
    fn decode(decoder: &mut Decoder) -> Option<Self> {
        Some(AbiParameter {
            name: decoder.decode()?,
            ty: decoder.decode()?,
            kind: decoder.decode()?,
            inline_modifier: decoder.decode()?,
            default: decoder.decode()?,
            default_inputs: decoder.decode()?,
            is_vararg: decoder.decode()?,
        })
    }
}

impl Codec for AbiFieldDefault {
    fn encode(&self, encoder: &mut Encoder) {
        let AbiFieldDefault { syntax, inputs } = self;
        syntax.encode(encoder);
        inputs.encode(encoder);
    }
    fn decode(decoder: &mut Decoder) -> Option<Self> {
        Some(AbiFieldDefault {
            syntax: decoder.decode()?,
            inputs: decoder.decode()?,
        })
    }
}

impl Codec for AbiModifiers {
    fn encode(&self, encoder: &mut Encoder) {
        let AbiModifiers {
            is_open,
            is_abstract,
            is_override,
            is_final,
            has_body,
            tracks_caller,
            gives_iteration_list,
        } = self;
        is_open.encode(encoder);
        is_abstract.encode(encoder);
        is_override.encode(encoder);
        is_final.encode(encoder);
        has_body.encode(encoder);
        tracks_caller.encode(encoder);
        gives_iteration_list.encode(encoder);
    }
    fn decode(decoder: &mut Decoder) -> Option<Self> {
        Some(AbiModifiers {
            is_open: decoder.decode()?,
            is_abstract: decoder.decode()?,
            is_override: decoder.decode()?,
            is_final: decoder.decode()?,
            has_body: decoder.decode()?,
            tracks_caller: decoder.decode()?,
            gives_iteration_list: decoder.decode()?,
        })
    }
}

impl Codec for AbiMember {
    fn encode(&self, encoder: &mut Encoder) {
        let AbiMember {
            visibility,
            modifiers,
            name,
            is_compose,
            is_inline,
            is_operator,
            params,
            return_type,
            generated,
        } = self;
        visibility.encode(encoder);
        modifiers.encode(encoder);
        name.encode(encoder);
        is_compose.encode(encoder);
        is_inline.encode(encoder);
        is_operator.encode(encoder);
        params.encode(encoder);
        return_type.encode(encoder);
        generated.encode(encoder);
    }
    fn decode(decoder: &mut Decoder) -> Option<Self> {
        Some(AbiMember {
            visibility: decoder.decode()?,
            modifiers: decoder.decode()?,
            name: decoder.decode()?,
            is_compose: decoder.decode()?,
            is_inline: decoder.decode()?,
            is_operator: decoder.decode()?,
            params: decoder.decode()?,
            return_type: decoder.decode()?,
            generated: decoder.decode()?,
        })
    }
}

impl Codec for AbiProperty {
    fn encode(&self, encoder: &mut Encoder) {
        let AbiProperty {
            visibility,
            modifiers,
            name,
            is_var,
            ty,
            setter_visibility,
            default_getter,
            default_setter,
            compose_getter,
        } = self;
        visibility.encode(encoder);
        modifiers.encode(encoder);
        name.encode(encoder);
        is_var.encode(encoder);
        ty.encode(encoder);
        setter_visibility.encode(encoder);
        default_getter.encode(encoder);
        default_setter.encode(encoder);
        compose_getter.encode(encoder);
    }
    fn decode(decoder: &mut Decoder) -> Option<Self> {
        Some(AbiProperty {
            visibility: decoder.decode()?,
            modifiers: decoder.decode()?,
            name: decoder.decode()?,
            is_var: decoder.decode()?,
            ty: decoder.decode()?,
            setter_visibility: decoder.decode()?,
            default_getter: decoder.decode()?,
            default_setter: decoder.decode()?,
            compose_getter: decoder.decode()?,
        })
    }
}

impl Codec for AbiClass {
    fn encode(&self, encoder: &mut Encoder) {
        let AbiClass {
            kind,
            is_open,
            is_abstract,
            superclass,
            interfaces,
            constructors,
            functions,
            properties,
            nested,
            type_parameters,
            is_data,
            only_val_properties,
            is_object,
            is_companion,
            is_sealed,
            sealed_subtypes,
            hidden_sealed_subtypes,
        } = self;
        kind.encode(encoder);
        is_open.encode(encoder);
        is_abstract.encode(encoder);
        superclass.encode(encoder);
        interfaces.encode(encoder);
        constructors.encode(encoder);
        functions.encode(encoder);
        properties.encode(encoder);
        nested.encode(encoder);
        type_parameters.encode(encoder);
        is_data.encode(encoder);
        only_val_properties.encode(encoder);
        is_object.encode(encoder);
        is_companion.encode(encoder);
        is_sealed.encode(encoder);
        sealed_subtypes.encode(encoder);
        hidden_sealed_subtypes.encode(encoder);
    }
    fn decode(decoder: &mut Decoder) -> Option<Self> {
        Some(AbiClass {
            kind: decoder.decode()?,
            is_open: decoder.decode()?,
            is_abstract: decoder.decode()?,
            superclass: decoder.decode()?,
            interfaces: decoder.decode()?,
            constructors: decoder.decode()?,
            functions: decoder.decode()?,
            properties: decoder.decode()?,
            nested: decoder.decode()?,
            type_parameters: decoder.decode()?,
            is_data: decoder.decode()?,
            only_val_properties: decoder.decode()?,
            is_object: decoder.decode()?,
            is_companion: decoder.decode()?,
            is_sealed: decoder.decode()?,
            sealed_subtypes: decoder.decode()?,
            hidden_sealed_subtypes: decoder.decode()?,
        })
    }
}

impl Codec for AbiTypeMembers {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            AbiTypeMembers::Fields(fields) => {
                encoder.u8(0);
                encode_fields(fields, encoder);
            }
            AbiTypeMembers::Variants(variants) => {
                encoder.u8(1);
                variants.encode(encoder);
            }
            AbiTypeMembers::Class(class) => {
                encoder.u8(2);
                class.encode(encoder);
            }
            AbiTypeMembers::PrivateClass { kind, superclass } => {
                encoder.u8(3);
                kind.encode(encoder);
                superclass.encode(encoder);
            }
        }
    }
    fn decode(decoder: &mut Decoder) -> Option<Self> {
        Some(match decoder.u8()? {
            0 => AbiTypeMembers::Fields(decode_fields(decoder)?),
            1 => AbiTypeMembers::Variants(decoder.decode()?),
            2 => AbiTypeMembers::Class(decoder.decode()?),
            3 => AbiTypeMembers::PrivateClass {
                kind: decoder.decode()?,
                superclass: decoder.decode()?,
            },
            _ => return None,
        })
    }
}

/// A struct's fields as `(name, is_var, type)`, after their number.
fn encode_fields(fields: &[(String, bool, AbiType)], encoder: &mut Encoder) {
    encoder.length(fields.len());
    for (name, is_var, ty) in fields {
        name.encode(encoder);
        is_var.encode(encoder);
        ty.encode(encoder);
    }
}

fn decode_fields(decoder: &mut Decoder) -> Option<Vec<(String, bool, AbiType)>> {
    let length = decoder.sequence_length()?;
    let mut fields = Vec::with_capacity(length);
    for _ in 0..length {
        fields.push((decoder.decode()?, decoder.decode()?, decoder.decode()?));
    }
    Some(fields)
}

impl Codec for AbiTypeDefinition {
    fn encode(&self, encoder: &mut Encoder) {
        let AbiTypeDefinition {
            module,
            name,
            type_parameters,
            marker,
            marker_parameters,
            members,
            equality,
            drop_hook,
            clone_hook,
            keeper,
            embedded,
            enum_class,
        } = self;
        module.encode(encoder);
        name.encode(encoder);
        type_parameters.encode(encoder);
        marker.encode(encoder);
        marker_parameters.encode(encoder);
        members.encode(encoder);
        equality.encode(encoder);
        drop_hook.encode(encoder);
        clone_hook.encode(encoder);
        keeper.encode(encoder);
        embedded.encode(encoder);
        enum_class.encode(encoder);
    }
    fn decode(decoder: &mut Decoder) -> Option<Self> {
        Some(AbiTypeDefinition {
            module: decoder.decode()?,
            name: decoder.decode()?,
            type_parameters: decoder.decode()?,
            marker: decoder.decode()?,
            marker_parameters: decoder.decode()?,
            members: decoder.decode()?,
            equality: decoder.decode()?,
            drop_hook: decoder.decode()?,
            clone_hook: decoder.decode()?,
            keeper: decoder.decode()?,
            embedded: decoder.decode()?,
            enum_class: decoder.decode()?,
        })
    }
}

impl Codec for ExportedSymbol {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            ExportedSymbol::Function {
                visibility,
                kind,
                is_compose,
                is_inline,
                is_operator,
                drives_composition,
                track_caller,
                asserts,
                true_for_null,
                receiver,
                context,
                name,
                type_parameters,
                params,
                return_type,
            } => {
                encoder.u8(0);
                visibility.encode(encoder);
                kind.encode(encoder);
                is_compose.encode(encoder);
                is_inline.encode(encoder);
                is_operator.encode(encoder);
                drives_composition.encode(encoder);
                track_caller.encode(encoder);
                asserts.encode(encoder);
                true_for_null.encode(encoder);
                receiver.encode(encoder);
                context.encode(encoder);
                name.encode(encoder);
                type_parameters.encode(encoder);
                params.encode(encoder);
                return_type.encode(encoder);
            }
            ExportedSymbol::Struct {
                visibility,
                name,
                type_parameters,
                marker,
                marker_parameters,
                fields,
                field_visibilities,
                field_defaults,
                equality,
                drop_hook,
                clone_hook,
                keeper,
                embedded,
            } => {
                encoder.u8(1);
                visibility.encode(encoder);
                name.encode(encoder);
                type_parameters.encode(encoder);
                marker.encode(encoder);
                marker_parameters.encode(encoder);
                encode_fields(fields, encoder);
                field_visibilities.encode(encoder);
                field_defaults.encode(encoder);
                equality.encode(encoder);
                drop_hook.encode(encoder);
                clone_hook.encode(encoder);
                keeper.encode(encoder);
                embedded.encode(encoder);
            }
            ExportedSymbol::Enum {
                visibility,
                name,
                type_parameters,
                marker,
                marker_parameters,
                variants,
                equality,
                drop_hook,
                clone_hook,
                enum_class,
            } => {
                encoder.u8(2);
                visibility.encode(encoder);
                name.encode(encoder);
                type_parameters.encode(encoder);
                marker.encode(encoder);
                marker_parameters.encode(encoder);
                variants.encode(encoder);
                equality.encode(encoder);
                drop_hook.encode(encoder);
                clone_hook.encode(encoder);
                enum_class.encode(encoder);
            }
            ExportedSymbol::Var {
                visibility,
                name,
                ty,
                is_const,
            } => {
                encoder.u8(3);
                visibility.encode(encoder);
                name.encode(encoder);
                ty.encode(encoder);
                is_const.encode(encoder);
            }
            ExportedSymbol::Class {
                visibility,
                name,
                class,
            } => {
                encoder.u8(4);
                visibility.encode(encoder);
                name.encode(encoder);
                class.encode(encoder);
            }
            ExportedSymbol::ExtensionProperty {
                visibility,
                kind,
                type_parameters,
                receiver,
                name,
                ty,
                writable,
                track_caller,
                observable_read,
                compose_getter,
            } => {
                encoder.u8(5);
                visibility.encode(encoder);
                kind.encode(encoder);
                type_parameters.encode(encoder);
                receiver.encode(encoder);
                name.encode(encoder);
                ty.encode(encoder);
                writable.encode(encoder);
                track_caller.encode(encoder);
                observable_read.encode(encoder);
                compose_getter.encode(encoder);
            }
        }
    }
    fn decode(decoder: &mut Decoder) -> Option<Self> {
        Some(match decoder.u8()? {
            0 => ExportedSymbol::Function {
                visibility: decoder.decode()?,
                kind: decoder.decode()?,
                is_compose: decoder.decode()?,
                is_inline: decoder.decode()?,
                is_operator: decoder.decode()?,
                drives_composition: decoder.decode()?,
                track_caller: decoder.decode()?,
                asserts: decoder.decode()?,
                true_for_null: decoder.decode()?,
                receiver: decoder.decode()?,
                context: decoder.decode()?,
                name: decoder.decode()?,
                type_parameters: decoder.decode()?,
                params: decoder.decode()?,
                return_type: decoder.decode()?,
            },
            1 => ExportedSymbol::Struct {
                visibility: decoder.decode()?,
                name: decoder.decode()?,
                type_parameters: decoder.decode()?,
                marker: decoder.decode()?,
                marker_parameters: decoder.decode()?,
                fields: decode_fields(decoder)?,
                field_visibilities: decoder.decode()?,
                field_defaults: decoder.decode()?,
                equality: decoder.decode()?,
                drop_hook: decoder.decode()?,
                clone_hook: decoder.decode()?,
                keeper: decoder.decode()?,
                embedded: decoder.decode()?,
            },
            2 => ExportedSymbol::Enum {
                visibility: decoder.decode()?,
                name: decoder.decode()?,
                type_parameters: decoder.decode()?,
                marker: decoder.decode()?,
                marker_parameters: decoder.decode()?,
                variants: decoder.decode()?,
                equality: decoder.decode()?,
                drop_hook: decoder.decode()?,
                clone_hook: decoder.decode()?,
                enum_class: decoder.decode()?,
            },
            3 => ExportedSymbol::Var {
                visibility: decoder.decode()?,
                name: decoder.decode()?,
                ty: decoder.decode()?,
                is_const: decoder.decode()?,
            },
            4 => ExportedSymbol::Class {
                visibility: decoder.decode()?,
                name: decoder.decode()?,
                class: decoder.decode()?,
            },
            5 => ExportedSymbol::ExtensionProperty {
                visibility: decoder.decode()?,
                kind: decoder.decode()?,
                type_parameters: decoder.decode()?,
                receiver: decoder.decode()?,
                name: decoder.decode()?,
                ty: decoder.decode()?,
                writable: decoder.decode()?,
                track_caller: decoder.decode()?,
                observable_read: decoder.decode()?,
                compose_getter: decoder.decode()?,
            },
            _ => return None,
        })
    }
}

impl Codec for FileAbi {
    fn encode(&self, encoder: &mut Encoder) {
        let FileAbi {
            package,
            module,
            in_library,
            symbols,
            type_definitions,
            abi_hash,
        } = self;
        package.encode(encoder);
        module.encode(encoder);
        in_library.encode(encoder);
        symbols.encode(encoder);
        type_definitions.encode(encoder);
        abi_hash.encode(encoder);
    }
    fn decode(decoder: &mut Decoder) -> Option<Self> {
        Some(FileAbi {
            package: decoder.decode()?,
            module: decoder.decode()?,
            in_library: decoder.decode()?,
            symbols: decoder.decode()?,
            type_definitions: decoder.decode()?,
            abi_hash: decoder.decode()?,
        })
    }
}

#[cfg(test)]
#[path = "abi_codec_fuzz.rs"]
mod fuzz;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{decode, encode};
    use prism_ast::{ParameterKind, TypeMarker};

    fn nominal(module: &str, name: &str, args: Vec<AbiType>) -> AbiType {
        AbiType::Nominal {
            kind: NominalKind::Class,
            marker: Some(TypeMarker::Clone),
            marker_parameters: vec![0, 2],
            module: module.to_string(),
            name: name.to_string(),
            args,
        }
    }

    /// Every variant of every type the codec covers, with fields that differ from their
    /// defaults: a value the round trip must give back exactly.
    fn every_variant() -> FileAbi {
        let parameter = AbiTypeParameter {
            name: "T".to_string(),
            bound: Some(TypeMarker::Copy),
            variance: Variance::Out,
            upper_bound: Some(AbiType::Star),
        };
        let types = vec![
            AbiType::Prim(PrimKind::IntArray),
            AbiType::Unit,
            nominal("prism/a", "A", vec![AbiType::Range]),
            AbiType::Parameter {
                index: 3,
                name: "E".to_string(),
            },
            AbiType::Unbound {
                name: "Gone".to_string(),
                args: vec![AbiType::Unit],
            },
            AbiType::Nullable(Box::new(AbiType::Heap(Box::new(AbiType::Rc(Box::new(
                AbiType::list_of(AbiType::Prim(PrimKind::Char)),
            )))))),
            AbiType::Ref {
                mutable: true,
                inner: Box::new(AbiType::Prim(PrimKind::Any)),
            },
            AbiType::Fn {
                compose: true,
                receiver: true,
                params: vec![AbiType::Prim(PrimKind::Byte)],
                kinds: vec![ParameterKind::Escaping],
                ret: Box::new(AbiType::Star),
            },
        ];
        let parameters = vec![AbiParameter {
            name: "x".to_string(),
            ty: AbiType::list_of(AbiType::Prim(PrimKind::Double)),
            kind: ParameterKind::Escaping,
            inline_modifier: InlineModifier::Noinline,
            default: Some("1 + 2".to_string()),
            default_inputs: DefaultInputs(5),
            is_vararg: true,
        }];
        let modifiers = AbiModifiers {
            is_open: true,
            is_abstract: false,
            is_override: true,
            is_final: false,
            has_body: true,
            tracks_caller: true,
            gives_iteration_list: true,
        };
        let class = AbiClass {
            kind: ClassKind::FunInterface,
            is_open: true,
            is_abstract: true,
            superclass: Some(nominal("prism/b", "B", vec![])),
            interfaces: types.clone(),
            constructors: vec![AbiMember {
                visibility: Visibility::Protected,
                modifiers,
                name: "C".to_string(),
                is_compose: true,
                is_inline: false,
                is_operator: true,
                params: parameters.clone(),
                return_type: None,
                generated: true,
            }],
            functions: vec![AbiMember {
                visibility: Visibility::Internal,
                modifiers: AbiModifiers::default(),
                name: "f".to_string(),
                is_compose: false,
                is_inline: true,
                is_operator: false,
                params: Vec::new(),
                return_type: Some(AbiType::Unit),
                generated: false,
            }],
            properties: vec![AbiProperty {
                visibility: Visibility::Package,
                modifiers,
                name: "p".to_string(),
                is_var: true,
                ty: Some(AbiType::Prim(PrimKind::Long)),
                setter_visibility: Visibility::Private,
                default_getter: true,
                default_setter: false,
                compose_getter: true,
            }],
            nested: vec!["C.D".to_string()],
            type_parameters: vec![parameter.clone()],
            is_data: true,
            only_val_properties: true,
            is_object: true,
            is_companion: true,
            is_sealed: true,
            sealed_subtypes: vec!["C.E".to_string(), "F".to_string()],
            hidden_sealed_subtypes: 2,
        };
        let symbols = vec![
            ExportedSymbol::Function {
                visibility: Visibility::Public,
                kind: FunctionKind::External,
                is_compose: true,
                is_inline: true,
                is_operator: true,
                drives_composition: true,
                track_caller: true,
                asserts: true,
                true_for_null: true,
                receiver: Some(AbiReceiver {
                    mode: ReceiverMode::Consuming,
                    ty: AbiType::Prim(PrimKind::String),
                }),
                context: Some(AbiType::Prim(PrimKind::Short)),
                name: "g".to_string(),
                type_parameters: vec![parameter.clone()],
                params: parameters,
                return_type: AbiType::Prim(PrimKind::Nothing),
            },
            ExportedSymbol::Struct {
                visibility: Visibility::Package,
                name: "S".to_string(),
                type_parameters: vec![parameter.clone()],
                marker: Some(TypeMarker::Copy),
                marker_parameters: vec![1],
                fields: vec![("a".to_string(), true, AbiType::Prim(PrimKind::Float))],
                field_visibilities: vec![Visibility::Internal],
                field_defaults: vec![
                    Some(AbiFieldDefault {
                        syntax: "0".to_string(),
                        inputs: DefaultInputs::ALL,
                    }),
                    None,
                ],
                equality: true,
                drop_hook: true,
                clone_hook: true,
                keeper: true,
                embedded: Some(0),
            },
            ExportedSymbol::Enum {
                visibility: Visibility::Internal,
                name: "E".to_string(),
                type_parameters: Vec::new(),
                marker: None,
                marker_parameters: Vec::new(),
                variants: vec![("V".to_string(), types.clone())],
                equality: true,
                drop_hook: false,
                clone_hook: true,
                enum_class: Some("E".to_string()),
            },
            ExportedSymbol::Var {
                visibility: Visibility::Public,
                name: "v".to_string(),
                ty: AbiType::Prim(PrimKind::Bool),
                is_const: true,
            },
            ExportedSymbol::Class {
                visibility: Visibility::Public,
                name: "C".to_string(),
                class: class.clone(),
            },
            ExportedSymbol::ExtensionProperty {
                visibility: Visibility::Public,
                kind: FunctionKind::Intrinsic,
                type_parameters: vec![parameter.clone()],
                receiver: AbiType::Prim(PrimKind::WordArray),
                name: "size".to_string(),
                ty: AbiType::Prim(PrimKind::Int),
                writable: true,
                track_caller: true,
                observable_read: true,
                compose_getter: true,
            },
        ];
        let definition = |members| AbiTypeDefinition {
            module: "prism/d".to_string(),
            name: "D".to_string(),
            type_parameters: vec![parameter.clone()],
            marker: Some(TypeMarker::Clone),
            marker_parameters: vec![0],
            members,
            equality: true,
            drop_hook: true,
            clone_hook: true,
            keeper: true,
            embedded: Some(1),
            enum_class: Some("D".to_string()),
        };
        FileAbi {
            package: Some("prism.d".to_string()),
            module: "prism/d".to_string(),
            in_library: true,
            symbols,
            type_definitions: vec![
                definition(AbiTypeMembers::Fields(vec![(
                    "f".to_string(),
                    false,
                    AbiType::Unit,
                )])),
                definition(AbiTypeMembers::Variants(vec![("V".to_string(), types)])),
                definition(AbiTypeMembers::Class(Box::new(class))),
                definition(AbiTypeMembers::PrivateClass {
                    kind: prism_ast::ClassKind::Class,
                    superclass: Some(AbiType::Nominal {
                        kind: NominalKind::Class,
                        marker: None,
                        marker_parameters: Vec::new(),
                        module: "prism/d".to_string(),
                        name: "Base".to_string(),
                        args: Vec::new(),
                    }),
                }),
                definition(AbiTypeMembers::PrivateClass {
                    kind: prism_ast::ClassKind::Interface,
                    superclass: None,
                }),
            ],
            abi_hash: ContentHash::of(b"abi"),
        }
    }

    #[test]
    fn every_variant_round_trips() {
        let abi = every_variant();
        let bytes = encode(&abi);
        assert_eq!(decode::<FileAbi>(&bytes), Some(abi.clone()));
        // Canonical: the decoded value encodes to the same bytes.
        assert_eq!(encode(&decode::<FileAbi>(&bytes).unwrap()), bytes);
        let headers = vec![NominalHeader {
            kind: NominalKind::EnumClass,
            marker: Some(TypeMarker::Copy),
            marker_parameters: vec![4],
        }];
        assert_eq!(
            decode::<Vec<NominalHeader>>(&encode(&headers)),
            Some(headers)
        );
    }

    /// A sealed type's entry with its subtypes, and an object's (D10 and D11 of
    /// `data-enum-sealed`), round-trip through the codec.
    #[test]
    fn a_sealed_entry_with_its_subtypes_round_trips() {
        let sealed = AbiClass {
            kind: ClassKind::Interface,
            is_sealed: true,
            sealed_subtypes: vec!["State.Busy".to_string(), "State.Idle".to_string()],
            hidden_sealed_subtypes: 1,
            nested: vec!["State.Busy".to_string(), "State.Idle".to_string()],
            ..AbiClass::default()
        };
        let object = AbiClass {
            is_object: true,
            interfaces: vec![nominal("prism/s", "State", vec![])],
            ..AbiClass::default()
        };
        for class in [sealed, object] {
            assert_eq!(decode::<AbiClass>(&encode(&class)), Some(class));
        }
    }

    #[test]
    fn a_truncated_encoding_is_rejected() {
        let bytes = encode(&every_variant());
        for length in 0..bytes.len() {
            assert_eq!(decode::<FileAbi>(&bytes[..length]), None, "{}", length);
        }
    }
}
