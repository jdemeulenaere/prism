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
use super::{operator_declarations, properties, TypeChecker};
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
        AbiType::Heap(_) => HEAP.to_string(),
        AbiType::Rc(_) => RC.to_string(),
        AbiType::Prim(prism_abi::PrimKind::Double) => "Double".to_string(),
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
        ExportedSymbol::Class { class, .. } => class.types(),
    }
}

/// The package and the root of the module `module`, which a type reached through an import's
/// signature records nowhere else: the package is the module's directory (the zero-marker
/// invariant matches the two), and the bundled library is the reserved root `prism`.
fn reached_origin(module: &str) -> (String, bool) {
    let package = module
        .rsplit_once('/')
        .map(|(directory, _)| directory.replace('/', "."))
        .unwrap_or_default();
    let in_library = module == "prism" || module.starts_with("prism/");
    (package, in_library)
}

impl TypeChecker {
    /// Records as known by name alone each class ([`prism_typed_tree::ClassDef::opaque`]) and
    /// interface ([`prism_typed_tree::InterfaceDef::opaque`]) in `ty` that this file knows
    /// nothing else of: the types a field no code of this file reads holds, whose entries the
    /// import's ABI does not carry (`reachable_definitions` of `prism-abi`). Their values are
    /// words, compared, hashed, dropped and traced through their objects' descriptors. A struct
    /// or enum such a field holds is laid out, so the import's ABI carries its definition. The
    /// match names every kind, so that a kind added to `NominalKind` must say what an importer
    /// knows of it here.
    fn note_named_only_types(&mut self, ty: &AbiType) {
        match ty {
            AbiType::Nominal {
                kind,
                module,
                name,
                args,
                ..
            } => {
                let id = || NominalId::new(module.clone(), name.clone());
                match kind {
                    prism_abi::NominalKind::Class => {
                        let id = id();
                        if !self.types.is_class(&id) && !self.classes.contains_key(&id) {
                            self.types
                                .insert_class(id, prism_typed_tree::ClassDef::opaque());
                        }
                    }
                    prism_abi::NominalKind::Interface => {
                        let id = id();
                        if !self.types.is_interface(&id) && !self.classes.contains_key(&id) {
                            self.types
                                .insert_interface(id, prism_typed_tree::InterfaceDef::opaque());
                        }
                    }
                    prism_abi::NominalKind::Struct
                    | prism_abi::NominalKind::Enum
                    | prism_abi::NominalKind::EnumClass => {}
                }
                args.iter().for_each(|arg| self.note_named_only_types(arg));
            }
            AbiType::Unbound { args, .. } => {
                args.iter().for_each(|arg| self.note_named_only_types(arg))
            }
            AbiType::Nullable(inner)
            | AbiType::Heap(inner)
            | AbiType::Rc(inner)
            | AbiType::Ref { inner, .. } => self.note_named_only_types(inner),
            AbiType::Fn { params, ret, .. } => {
                params
                    .iter()
                    .for_each(|param| self.note_named_only_types(param));
                self.note_named_only_types(ret);
            }
            AbiType::Prim(_)
            | AbiType::Unit
            | AbiType::Range
            | AbiType::Star
            | AbiType::Parameter { .. } => {}
        }
    }

    /// Whether the class or interface `module::name` is known with its record and its marker:
    /// a definition of it that an import's ABI records is then skipped by
    /// [`Self::ingest_class`], which records such a definition as a private type's, and which
    /// keeps the first record of a class.
    fn knows_class_for_its_members(&self, module: &str, name: &str) -> bool {
        let id = NominalId::new(module.to_string(), name.to_string());
        self.classes.contains_key(&id) && self.types.marker_entry(&id).is_some()
    }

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
            // A class or interface this file already knows from a declaration it may see (a
            // shared table's, or an earlier import's entry, D26 of `kotlin-collections`) gives
            // nothing more: its record stays, and so do its marker and its flags when the
            // definition sets none. Its conversion is skipped.
            if matches!(
                definition.members,
                prism_abi::AbiTypeMembers::Class(_)
                    | prism_abi::AbiTypeMembers::PrivateClass { .. }
            ) && !definition.equality
                && !definition.drop_hook
                && !definition.clone_hook
                && !definition.keeper
                && definition.embedded.is_none()
                && definition.enum_class.is_none()
                && self.knows_class_for_its_members(&definition.module, &definition.name)
            {
                continue;
            }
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
            // And whether it is an enum class (D9 of `data-enum-sealed`).
            if let Some(qualified_name) = &definition.enum_class {
                self.types.insert_enum_class(
                    id.clone(),
                    prism_typed_tree::EnumClassDef {
                        qualified_name: qualified_name.clone(),
                    },
                );
            }
            self.types
                .insert_marker(id.clone(), marker.marker, marker.parameters);
            // A class's contents as this file sees them (D18 of `classes`). A class reached
            // through a signature is known for its contents: its members are what a subtype the
            // file imports inherits, and a value of the class itself needs its file imported to
            // use them ([`Self::ingest_class`], `E4014`; owner's decision 6 of
            // `kotlin-collections`).
            match &definition.members {
                prism_abi::AbiTypeMembers::Class(class) => {
                    let (package, in_library) = reached_origin(&id.module);
                    self.ingest_class(
                        &id,
                        prism_ast::Visibility::Private,
                        &package,
                        in_library,
                        class,
                    );
                    continue;
                }
                prism_abi::AbiTypeMembers::PrivateClass { kind, .. } => {
                    let (package, in_library) = reached_origin(&id.module);
                    let opaque = prism_abi::AbiClass {
                        kind: *kind,
                        ..prism_abi::AbiClass::default()
                    };
                    self.ingest_class(
                        &id,
                        prism_ast::Visibility::Private,
                        &package,
                        in_library,
                        &opaque,
                    );
                    continue;
                }
                _ => {}
            }
            self.note_field_names(&type_definition);
            self.types.insert_definition(id, type_definition);
        }
        for ty in abi.symbols.iter().flat_map(abi_symbol_types) {
            self.record_nominals(ty);
        }
        // The classes that only a field no code of this file reads holds, which the import's
        // ABI names without their entries (`reachable_definitions` of `prism-abi`): known by
        // name, so that their values lay out and drop as references to objects.
        let laid_out =
            abi.type_definitions
                .iter()
                .filter_map(|definition| match &definition.members {
                    prism_abi::AbiTypeMembers::Class(_)
                    | prism_abi::AbiTypeMembers::PrivateClass { .. } => None,
                    _ => Some(definition.member_types()),
                });
        for ty in abi
            .symbols
            .iter()
            .filter(|symbol| matches!(symbol, ExportedSymbol::Struct { .. }))
            .flat_map(abi_symbol_types)
            .chain(laid_out.flatten())
        {
            self.note_named_only_types(ty);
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
                visibility,
                name,
                marker,
                marker_parameters,
                equality,
                drop_hook,
                clone_hook,
                ..
            }
            | ExportedSymbol::Enum {
                visibility,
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
                // Its fields and variants are this file's to use when it may name the type. A
                // `package` type of another package, or an `internal` one of the other root,
                // stays known for layout alone, as a private type an export reaches does: a
                // value of it that a public function gives keeps its members hidden.
                let visible = match visibility {
                    prism_ast::Visibility::Public => true,
                    prism_ast::Visibility::Internal => abi.in_library == self.in_library,
                    prism_ast::Visibility::Package => abi.package == self.current_package,
                    prism_ast::Visibility::Private | prism_ast::Visibility::Protected => false,
                };
                if visible {
                    self.exported_nominals.insert(id);
                }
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
                    visibility,
                    name,
                    enum_class,
                    ..
                } => Symbol::enum_decl(
                    NominalId::new(abi.module.clone(), name.clone()),
                    *visibility,
                    abi.package.clone(),
                    Span::dummy(),
                )
                .with_enum_class(enum_class.is_some()),
                // A class is named as a type, and as its constructor where it is called; its
                // members come with its entry ([`Self::ingest_class`]). A nested class is named
                // through the class around it.
                ExportedSymbol::Class {
                    visibility,
                    name,
                    class,
                } if !name.contains('.') => {
                    let symbol = Symbol::class_decl(
                        NominalId::new(abi.module.clone(), name.clone()),
                        *visibility,
                        abi.package.clone(),
                        Span::dummy(),
                    );
                    if class.kind.is_interface() {
                        symbol.as_interface()
                    } else {
                        symbol
                    }
                }
                _ => continue,
            };
            self.env.define_import(&abi.module, symbol);
        }
        // The exported functions that share their name with another export of the file, whose
        // paths carry their parameter types (D13 of `overloads`): one pass over the symbols.
        let overloaded = abi_overloads(abi);
        for (position, sym) in abi.symbols.iter().enumerate() {
            match sym {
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
                    let type_parameters = crate::types::function_type_parameters_from_abi(
                        type_parameters,
                        params.iter().map(|parameter| &parameter.ty).chain(
                            receiver
                                .iter()
                                .map(|receiver| &receiver.ty)
                                .chain([return_type]),
                        ),
                    );
                    let param_types: Vec<Type> = params
                        .iter()
                        .map(|parameter| type_from_abi(&parameter.ty, &type_parameters))
                        .collect();
                    let vararg = params.iter().position(|p| p.is_vararg);
                    let inline_parameters = crate::scope::inline_parameters_of(
                        *is_inline,
                        &param_types,
                        params.iter().map(|p| p.inline_modifier),
                        vararg,
                    );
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
                    .with_vararg(vararg)
                    .with_inline_parameters(inline_parameters)
                    // The exported functions of its name say whether its path carries its
                    // parameter types (D13 of `overloads`).
                    .with_signature(overloaded.contains(&position));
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
                            self.note_receiver_name(name);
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
                                // An extension on a class receives the object (D5 of
                                // `classes`).
                                mode: match receiver_ty {
                                    Type::Class { .. } | Type::Interface { .. } => {
                                        prism_ast::ReceiverMode::Consuming
                                    }
                                    _ => receiver.mode,
                                },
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
                            self.register_fact_function(
                                extension.path(name),
                                *asserts,
                                *true_for_null,
                            );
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
                            let path = DeclarationPath::new(abi.module.clone(), name.clone())
                                .with_signature(symbol.signature());
                            if *kind == FunctionKind::External && !self.externals.contains(&path) {
                                self.externals.push(path.clone());
                            }
                            if *drives_composition {
                                self.drives_composition.insert(path.clone());
                            }
                            self.register_fact_function(path.clone(), *asserts, *true_for_null);
                            if *track_caller {
                                self.track_caller.insert(path);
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
                        self.note_receiver_name(&key.1);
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
                    let definition = TypeDef::Struct { parameters, fields };
                    self.note_field_names(&definition);
                    self.types.insert_definition(id, definition);
                }
                ExportedSymbol::Enum {
                    visibility,
                    name,
                    type_parameters,
                    variants,
                    enum_class,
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
                    let enum_ty = match enum_class {
                        Some(qualified_name) => {
                            self.types.insert_enum_class(
                                id.clone(),
                                prism_typed_tree::EnumClassDef {
                                    qualified_name: qualified_name.clone(),
                                },
                            );
                            Type::EnumClass(id.clone())
                        }
                        None => Type::Enum {
                            id: id.clone(),
                            arguments: parameter_types(&parameters),
                        },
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
                // An exported class, with its entry (D17 of `classes`).
                ExportedSymbol::Class {
                    visibility,
                    name,
                    class,
                } => {
                    let id = NominalId::new(abi.module.clone(), name.clone());
                    let package = abi.package.clone().unwrap_or_default();
                    self.ingest_class(&id, *visibility, &package, abi.in_library, class);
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
        if crate::intrinsics::MEMBER_MODULES.contains(&module)
            && is_built_in_type(&extension.receiver)
        {
            self.note_receiver_name(&key.1);
            self.members.entry(key).or_insert(extension);
        } else {
            let layer = self.imported_extensions.entry(key.clone()).or_default();
            let first_of_layer = layer.count() == 0;
            if layer.insert(module, extension) {
                self.note_extension(&key, first_of_layer);
            }
        }
    }
}

/// The positions, among the symbols of `abi`, of the exported functions that share their name
/// with another exported function of the file, and their receiver type constructor, receiver
/// mode and context for an extension, or that are named like an exported struct, whose
/// constructor they overload: the path of each carries its parameter types (D13 of
/// `overloads`). One pass over the ABI's symbols, and nothing for an ABI that declares no name
/// twice.
fn abi_overloads(abi: &FileAbi) -> std::collections::HashSet<usize> {
    use std::collections::HashMap;
    type Key<'a> = (&'a str, Option<(String, String)>, Option<&'a AbiType>);
    let mut functions: HashMap<Key<'_>, Vec<usize>> = HashMap::new();
    let mut structs: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for (position, symbol) in abi.symbols.iter().enumerate() {
        match symbol {
            ExportedSymbol::Function {
                name,
                receiver,
                context,
                is_operator,
                ..
            } => {
                let receiver = receiver.as_ref().map(|receiver| {
                    (
                        abi_constructor_name(&receiver.ty),
                        operator_declarations::extension_name(name, receiver.mode, *is_operator),
                    )
                });
                functions
                    .entry((name.as_str(), receiver, context.as_ref()))
                    .or_default()
                    .push(position);
            }
            ExportedSymbol::Struct { name, .. } => {
                structs.insert(name.as_str());
            }
            _ => {}
        }
    }
    functions
        .into_iter()
        .filter(|((name, receiver, _), positions)| {
            positions.len() > 1 || (receiver.is_none() && structs.contains(name))
        })
        .flat_map(|(_, positions)| positions)
        .collect()
}
