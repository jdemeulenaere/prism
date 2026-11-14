//! ABI ingestion: what a file's direct imports bring into it.
//!
//! [`TypeChecker::ingest_file_abi`] turns the Phase 1 ABI of one import into the symbols of the
//! import layer, type definitions, extensions, members of the built-in types and the tables
//! of the library's annotations. A file is checked against those alone, never against the
//! source of an import (the single-file compilation unit invariant).

use super::declarations::parameter_types;
use super::extensions::{Extension, ReceiverKey};
use super::names::is_built_in_type;
use super::ownership::{HEAP, RC};
use super::structs::FieldVisibilities;
use super::{operator_declarations, properties, TypeChecker, LIST};
use crate::scope::{Mutability, Symbol};
use crate::types::{type_from_abi, type_parameters_from_abi, NominalId, Type, TypeDef};
use prism_abi::{AbiType, ExportedSymbol, FileAbi, FunctionKind};
use prism_ast::decl::ReceiverMode;
use prism_ast::Span;
use prism_typed_tree::DeclarationPath;

/// The type constructor of an ABI receiver type, as the intrinsic catalog names receivers:
/// `Int`, `String`, `List`, or a struct or enum's name.
fn abi_constructor_name(ty: &AbiType) -> String {
    match ty {
        AbiType::Nominal { name, .. } | AbiType::Unbound { name, .. } => name.clone(),
        AbiType::List(_) => LIST.to_string(),
        AbiType::Heap(_) => HEAP.to_string(),
        AbiType::Rc(_) => RC.to_string(),
        AbiType::Prim(prism_abi::PrimKind::Float) => "Double".to_string(),
        other => other.to_string(),
    }
}

/// Every type recorded in an exported symbol's signature or definition.
fn abi_symbol_types(sym: &ExportedSymbol) -> Vec<&AbiType> {
    match sym {
        ExportedSymbol::Function {
            receiver,
            params,
            return_type,
            ..
        } => receiver
            .iter()
            .map(|r| &r.ty)
            .chain(params.iter().map(|parameter| &parameter.ty))
            .chain(std::iter::once(return_type))
            .collect(),
        ExportedSymbol::Struct { fields, .. } => fields.iter().map(|(_, _, ty)| ty).collect(),
        ExportedSymbol::Enum { variants, .. } => variants.iter().flat_map(|(_, p)| p).collect(),
        ExportedSymbol::Var { ty, .. } => vec![ty],
        ExportedSymbol::ExtensionProperty { receiver, ty, .. } => vec![receiver, ty],
    }
}

impl TypeChecker {
    // Also ownership (markers, receiver modes) and structs (field visibility and defaults).
    /// Ingests exported symbols from an imported file's Phase 1 FileAbi.
    ///
    /// Each exported struct and enum is identified by the exporter's module path. Types in the
    /// exported signatures are already bound to their defining modules by Phase 1, so they are
    /// converted as they are.
    pub fn ingest_file_abi(&mut self, abi: &FileAbi) {
        self.direct_imports.insert(abi.module.clone());
        if abi.in_library {
            self.library_modules.insert(abi.module.clone());
        }
        // The definitions of the types the import's exports reach are recorded for layout only
        // (D4 of `codegen-aggregates`): no name is defined, so a private type stays unnameable,
        // and using a member still needs its module imported (`E4014`).
        for definition in &abi.type_definitions {
            let (id, type_definition, marker) = crate::types::type_definition_from_abi(definition);
            // A type's `equals` operator is part of its definition (D6 of
            // `operator-conventions`).
            if definition.equality {
                self.types.insert_equality_operator(id.clone());
            }
            // So are its hooks (D10 of `drop-and-clone-hooks`).
            if definition.drop_hook {
                self.types.insert_drop_hook(id.clone());
            }
            if definition.clone_hook {
                self.types.insert_clone_hook(id.clone());
            }
            // And whether it is a keeper (D12 of `compose-library-in-prism`).
            if definition.keeper {
                self.types.insert_keeper(id.clone());
            }
            // And which field is embedded (D7 of `library-state`).
            if let Some(index) = definition.embedded {
                self.types.insert_embedded(id.clone(), index);
            }
            self.types
                .insert_marker(id.clone(), marker.marker, marker.parameters);
            self.types.insert_definition(id, type_definition);
        }
        for ty in abi.symbols.iter().flat_map(abi_symbol_types) {
            self.record_nominals(ty);
        }
        for sym in &abi.symbols {
            if let ExportedSymbol::Struct {
                keeper: true, name, ..
            } = sym
            {
                self.types
                    .insert_keeper(NominalId::new(abi.module.clone(), name.clone()));
            }
            if let ExportedSymbol::Struct {
                embedded: Some(index),
                name,
                ..
            } = sym
            {
                self.types
                    .insert_embedded(NominalId::new(abi.module.clone(), name.clone()), *index);
            }
            if let ExportedSymbol::Struct {
                name,
                marker,
                marker_parameters,
                equality,
                drop_hook,
                clone_hook,
                ..
            }
            | ExportedSymbol::Enum {
                name,
                marker,
                marker_parameters,
                equality,
                drop_hook,
                clone_hook,
                ..
            } = sym
            {
                let id = NominalId::new(abi.module.clone(), name.clone());
                // An exported type's `equals` operator is part of its definition, which every
                // `==` of it calls (D6 of `operator-conventions`), and so are its hooks (D10 of
                // `drop-and-clone-hooks`).
                if *equality {
                    self.types.insert_equality_operator(id.clone());
                }
                if *drop_hook {
                    self.types.insert_drop_hook(id.clone());
                }
                if *clone_hook {
                    self.types.insert_clone_hook(id.clone());
                }
                self.types
                    .insert_marker(id.clone(), *marker, marker_parameters.clone());
                self.exported_nominals.insert(id);
            }
            let symbol = match sym {
                ExportedSymbol::Struct {
                    visibility, name, ..
                } => Symbol::struct_decl(
                    NominalId::new(abi.module.clone(), name.clone()),
                    *visibility,
                    abi.package.clone(),
                    Span::dummy(),
                ),
                ExportedSymbol::Enum {
                    visibility, name, ..
                } => Symbol::enum_decl(
                    NominalId::new(abi.module.clone(), name.clone()),
                    *visibility,
                    abi.package.clone(),
                    Span::dummy(),
                ),
                _ => continue,
            };
            self.env.define_import(&abi.module, symbol);
        }
        for sym in &abi.symbols {
            match sym {
                ExportedSymbol::Function {
                    visibility,
                    kind,
                    is_compose,
                    is_operator,
                    drives_composition,
                    track_caller,
                    receiver,
                    context,
                    name,
                    type_parameters,
                    params,
                    return_type,
                } => {
                    let type_parameters = type_parameters_from_abi(type_parameters);
                    let param_types = params
                        .iter()
                        .map(|parameter| type_from_abi(&parameter.ty, &type_parameters))
                        .collect();
                    let param_names = params.iter().map(|p| p.name.clone()).collect();
                    let defaults = params
                        .iter()
                        .map(|p| p.default.is_some().then_some(p.default_inputs))
                        .collect();
                    let fn_ty = Type::Fn {
                        is_compose: *is_compose,
                        receiver: false,
                        params: param_types,
                        kinds: params.iter().map(|p| p.kind).collect(),
                        ret: Box::new(type_from_abi(return_type, &type_parameters)),
                    };
                    let symbol = Symbol::function_with_defaults(
                        name.clone(),
                        fn_ty,
                        param_names,
                        defaults,
                        *visibility,
                        abi.package.clone(),
                        Span::dummy(),
                    )
                    .with_module(abi.module.clone())
                    .with_type_parameters(type_parameters.clone())
                    .with_vararg(params.iter().position(|p| p.is_vararg));
                    // An intrinsic is a declaration the catalog knows (checked in its own
                    // file, D6 of `standard-library`); one it does not know is left out.
                    let intrinsic = (*kind == FunctionKind::Intrinsic).then(|| {
                        let constructor = receiver.as_ref().map(|r| abi_constructor_name(&r.ty));
                        crate::intrinsics::lookup(&abi.module, constructor.as_deref(), name)
                    });
                    match receiver {
                        // An intrinsic extension is a member of its receiver type (D7).
                        Some(receiver) if intrinsic.is_some() => {
                            let Some(Some(entry)) = intrinsic else {
                                continue;
                            };
                            let receiver_ty = type_from_abi(&receiver.ty, &type_parameters);
                            let key = (ReceiverKey::of(&receiver_ty), name.clone());
                            self.members.entry(key).or_insert(Extension {
                                mode: receiver.mode,
                                receiver: receiver_ty,
                                module: abi.module.clone(),
                                symbol,
                                builtin: Some(entry.builtin),
                                property: false,
                                context: None,
                                is_operator: *is_operator,
                            });
                        }
                        // An extension is reached through its receiver, never by its bare name.
                        Some(receiver) => {
                            let receiver_ty = type_from_abi(&receiver.ty, &type_parameters);
                            let context_ty = context
                                .as_ref()
                                .map(|context| type_from_abi(context, &type_parameters));
                            let key = (
                                ReceiverKey::of(&receiver_ty),
                                operator_declarations::extension_name(
                                    name,
                                    receiver.mode,
                                    *is_operator,
                                ),
                            );
                            let extension = Extension {
                                mode: receiver.mode,
                                receiver: receiver_ty,
                                module: abi.module.clone(),
                                symbol: symbol.with_context(context_ty.clone()),
                                builtin: None,
                                property: false,
                                context: context_ty,
                                is_operator: *is_operator,
                            };
                            if *drives_composition {
                                self.drives_composition.insert(extension.path(name));
                            }
                            if *track_caller {
                                self.track_caller.insert(extension.path(name));
                            }
                            self.ingest_extension(&abi.module, key, extension);
                        }
                        None => {
                            match intrinsic {
                                Some(Some(entry)) => {
                                    self.intrinsic_functions
                                        .insert((abi.module.clone(), name.clone()), entry.builtin);
                                }
                                Some(None) => continue,
                                None => {}
                            }
                            if *kind == FunctionKind::External {
                                let path = DeclarationPath::new(abi.module.clone(), name.clone());
                                if !self.externals.contains(&path) {
                                    self.externals.push(path);
                                }
                            }
                            if *drives_composition {
                                self.drives_composition
                                    .insert(DeclarationPath::new(abi.module.clone(), name.clone()));
                            }
                            if *track_caller {
                                self.track_caller
                                    .insert(DeclarationPath::new(abi.module.clone(), name.clone()));
                            }
                            let context_ty = context
                                .as_ref()
                                .map(|context| type_from_abi(context, &type_parameters));
                            self.env
                                .define_import(&abi.module, symbol.with_context(context_ty))
                        }
                    }
                }
                ExportedSymbol::ExtensionProperty {
                    kind,
                    type_parameters,
                    receiver,
                    name,
                    ty,
                    visibility,
                    writable,
                    track_caller,
                    observable_read,
                    compose_getter,
                } => {
                    // An intrinsic property is a member of its receiver type (D7 of
                    // `standard-library`) when the catalog knows it, and left out otherwise.
                    let builtin = if *kind == FunctionKind::Intrinsic {
                        let constructor = abi_constructor_name(receiver);
                        match crate::intrinsics::lookup(&abi.module, Some(&constructor), name) {
                            Some(entry) => Some(entry.builtin),
                            None => continue,
                        }
                    } else {
                        None
                    };
                    let type_parameters = type_parameters_from_abi(type_parameters);
                    let receiver_ty = type_from_abi(receiver, &type_parameters);
                    let property_ty = type_from_abi(ty, &type_parameters);
                    // A composable getter makes a read a composable call (D7 of
                    // `kotlin-spellings`).
                    let symbol = Symbol::function_with_defaults(
                        name.clone(),
                        Type::function(*compose_getter, Vec::new(), property_ty.clone()),
                        Vec::new(),
                        Vec::new(),
                        *visibility,
                        abi.package.clone(),
                        Span::dummy(),
                    )
                    .with_module(abi.module.clone())
                    .with_type_parameters(type_parameters.clone());
                    let key = (ReceiverKey::of(&receiver_ty), name.clone());
                    // The setter of a writable property written in Prism, the extension
                    // `name#set` taking the property's type, or `T` for `&T` (D2 and D8 of
                    // `writable-extension-properties`).
                    if *writable && builtin.is_none() {
                        let parameter = match &property_ty {
                            Type::Reference {
                                mutable: false,
                                inner,
                            } => (**inner).clone(),
                            other => other.clone(),
                        };
                        let setter_name = properties::setter_name(name);
                        let symbol = Symbol::function_with_defaults(
                            setter_name.clone(),
                            Type::function(false, vec![parameter], Type::Unit),
                            vec!["value".to_string()],
                            vec![None],
                            *visibility,
                            abi.package.clone(),
                            Span::dummy(),
                        )
                        .with_module(abi.module.clone())
                        .with_type_parameters(type_parameters);
                        let setter = Extension {
                            mode: ReceiverMode::Shared,
                            receiver: receiver_ty.clone(),
                            module: abi.module.clone(),
                            symbol,
                            builtin: None,
                            property: false,
                            context: None,
                            is_operator: false,
                        };
                        if *track_caller {
                            self.track_caller.insert(setter.path(&setter_name));
                        }
                        let setter_key = (ReceiverKey::of(&receiver_ty), setter_name);
                        self.ingest_extension(&abi.module, setter_key, setter);
                        self.setter_names.insert(name.clone());
                    }
                    let extension = Extension {
                        mode: ReceiverMode::Shared,
                        receiver: receiver_ty,
                        module: abi.module.clone(),
                        symbol,
                        builtin,
                        property: true,
                        context: None,
                        is_operator: false,
                    };
                    if *track_caller {
                        self.track_caller.insert(extension.path(name));
                    }
                    if *observable_read {
                        self.observable_read.insert(extension.path(name));
                    }
                    if builtin.is_some() {
                        self.members.entry(key).or_insert(extension);
                    } else {
                        // A property with a getter is an extension read without parentheses (D6
                        // and D12 of `core-library-in-prism`).
                        self.ingest_extension(&abi.module, key, extension);
                    }
                }
                ExportedSymbol::Struct {
                    visibility,
                    name,
                    type_parameters,
                    fields,
                    field_visibilities,
                    field_defaults,
                    ..
                } => {
                    // An importer binds a construction's arguments as the struct's file does
                    // (D4 of `struct-field-defaults`).
                    if field_defaults.iter().any(Option::is_some) {
                        self.field_defaults
                            .entry(NominalId::new(abi.module.clone(), name.clone()))
                            .or_insert_with(|| {
                                field_defaults
                                    .iter()
                                    .map(|default| default.as_ref().map(|default| default.inputs))
                                    .collect()
                            });
                    }
                    if let Some(visibilities) = FieldVisibilities::of(
                        *visibility,
                        abi.package.clone(),
                        field_visibilities.iter().copied(),
                    ) {
                        self.field_visibilities
                            .entry(NominalId::new(abi.module.clone(), name.clone()))
                            .or_insert(visibilities);
                    }
                    let parameters = type_parameters_from_abi(type_parameters);
                    let fields = fields
                        .iter()
                        .map(|(f_name, is_var, f_ty)| {
                            (f_name.clone(), *is_var, type_from_abi(f_ty, &parameters))
                        })
                        .collect();
                    let id = NominalId::new(abi.module.clone(), name.clone());
                    self.types
                        .insert_definition(id, TypeDef::Struct { parameters, fields });
                }
                ExportedSymbol::Enum {
                    visibility,
                    name,
                    type_parameters,
                    variants,
                    ..
                } => {
                    let parameters = type_parameters_from_abi(type_parameters);
                    let variant_types: Vec<(String, Vec<Type>)> = variants
                        .iter()
                        .map(|(v_name, f_types)| {
                            let payloads = f_types.iter().map(|ty| type_from_abi(ty, &parameters));
                            (v_name.clone(), payloads.collect())
                        })
                        .collect();
                    let id = NominalId::new(abi.module.clone(), name.clone());
                    let enum_ty = Type::Enum {
                        id: id.clone(),
                        arguments: parameter_types(&parameters),
                    };
                    self.types.insert_definition(
                        id,
                        TypeDef::Enum {
                            parameters: parameters.clone(),
                            variants: variant_types.clone(),
                        },
                    );

                    for (v_name, f_types) in &variant_types {
                        let v_sym = if f_types.is_empty() {
                            Symbol::top_level_variable(
                                v_name.clone(),
                                enum_ty.clone(),
                                Mutability::Val,
                                *visibility,
                                abi.package.clone(),
                                Span::dummy(),
                            )
                        } else {
                            Symbol::function(
                                v_name.clone(),
                                Type::function(false, f_types.clone(), enum_ty.clone()),
                                *visibility,
                                abi.package.clone(),
                                Span::dummy(),
                            )
                            .with_type_parameters(parameters.clone())
                        }
                        .with_module(abi.module.clone());
                        self.define_variant(name, v_sym).ok();
                    }
                }
                ExportedSymbol::Var {
                    visibility,
                    name,
                    ty,
                    is_const,
                } => {
                    if *is_const {
                        self.constants
                            .insert(DeclarationPath::new(abi.module.clone(), name.clone()));
                    }
                    let symbol = Symbol::top_level_variable(
                        name.clone(),
                        type_from_abi(ty, &[]),
                        Mutability::Val,
                        *visibility,
                        abi.package.clone(),
                        Span::dummy(),
                    )
                    .with_module(abi.module.clone());
                    self.env.define_import(&abi.module, symbol);
                }
            }
        }
    }

    /// Adds the imported extension function or property `extension` of `module`, keyed by
    /// `key`: a member of its receiver type when `/prism/core` declares it on a built-in type
    /// (D3 of `core-library-in-prism`), an imported extension otherwise.
    fn ingest_extension(&mut self, module: &str, key: (ReceiverKey, String), extension: Extension) {
        if module == crate::intrinsics::MEMBER_MODULE && is_built_in_type(&extension.receiver) {
            self.members.entry(key).or_insert(extension);
        } else {
            self.imported_extensions
                .entry(key)
                .or_default()
                .insert(module, extension);
        }
    }
}
