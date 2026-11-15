//! ABI ingestion: what a file's scope brings into it.
//!
//! A file is given, level by level (D3 of `packages-and-imports`), the declarations that the
//! names it mentions resolve to, from the Phase 1 ABIs of their files:
//! [`TypeChecker::ingest_candidates`] turns the symbols of one ABI declared under some names
//! into the symbols of one level, with their extensions, members of the built-in types and
//! the tables of the library's annotations, and [`TypeChecker::ingest_file_abi`] does it for
//! every symbol of a file imported by its path. The type definitions an ABI records come with
//! either. A file is checked against those alone, never against the source of another file
//! (the single-file compilation unit invariant), and it cannot see what it was not given, so
//! the key that covers what it is given covers everything its check reads (D8).

use super::declarations::parameter_types;
use super::extensions::{Extension, ReceiverKey};
use super::names::is_built_in_type;
use super::ownership::{HEAP, RC};
use super::structs::FieldVisibilities;
use super::{operator_declarations, properties, TypeChecker, LIST};
use crate::scope::{ImportLevel, Mutability, Symbol};
use crate::types::{type_from_abi, type_parameters_from_abi, NominalId, Type, TypeDef};
use prism_abi::{AbiType, ExportedSymbol, FileAbi, FunctionKind};
use prism_ast::decl::ReceiverMode;
use prism_ast::{Span, Visibility};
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
        ExportedSymbol::Class { class, .. } => class.types(),
    }
}

impl TypeChecker {
    /// Ingests every exported symbol of a file imported by a root-anchored or sibling import,
    /// at the level of star imports, with the bare names of its enums' variants (D20 of
    /// `packages-and-imports`).
    ///
    /// Each exported struct and enum is identified by the exporter's module path. Types in the
    /// exported signatures are already bound to their defining modules by Phase 1, so they are
    /// converted as they are.
    pub fn ingest_file_abi(&mut self, abi: &FileAbi) {
        self.ingest_types(abi);
        for symbol in &abi.symbols {
            self.ingest_symbol(ImportLevel::Star, abi, symbol, symbol.name(), true);
        }
    }

    /// Ingests, at `level`, the symbols that `abi` declares under the names of `names`, each a
    /// pair of the declared name and the name the file sees it under (the same but for an
    /// aliased import), and every type definition the ABI records (D7 of
    /// `packages-and-imports`). Nothing else of the file is brought: no other name, and no bare
    /// name of a variant. Its cost is that of the symbols named, after the ABI's types, which
    /// are recorded once per file.
    pub fn ingest_candidates(&mut self, level: ImportLevel, abi: &FileAbi, names: &[(&str, &str)]) {
        self.ingest_types(abi);
        for (declared, visible) in names {
            for symbol in abi.symbols_named(declared) {
                self.ingest_symbol(level, abi, symbol, visible, false);
            }
        }
    }

    /// [`Self::ingest_file_abi`], bringing only the symbols of `abi` that `mentions` name, and
    /// the bare variants of the enums one of whose variants they name: what a file imported by
    /// its path gives when the importer is given exactly what it mentions, as a file reached
    /// through its package or a star import is. The fixture corpus is checked this way too, so
    /// that a name an operator or a convention calls without writing it is found missing from
    /// the mentions there (D6 of `packages-and-imports`), and not in a user's program.
    #[doc(hidden)]
    pub fn ingest_mentioned(&mut self, abi: &FileAbi, mentions: &[String]) {
        self.ingest_types(abi);
        for mention in mentions {
            for symbol in abi.symbols_named(mention) {
                let bare = matches!(symbol, ExportedSymbol::Enum { .. });
                self.ingest_symbol(ImportLevel::Star, abi, symbol, mention, bare);
            }
        }
        for symbol in &abi.symbols {
            if let ExportedSymbol::Enum { name, variants, .. } = symbol {
                let named = variants
                    .iter()
                    .any(|(variant, _)| mentions.binary_search(variant).is_ok());
                if named {
                    self.ingest_symbol(ImportLevel::Star, abi, symbol, name, true);
                }
            }
        }
    }

    // Also ownership (markers) and structs (field visibility and defaults).
    /// Records what `abi` says of types, once per ABI: the definitions of the types its exports
    /// reach, and of its own exported structs and enums with their markers, hooks, field
    /// visibilities and field defaults. No name is defined: a type is named only when the
    /// file's scope gives its name ([`Self::ingest_symbol`]).
    fn ingest_types(&mut self, abi: &FileAbi) {
        if !self.direct_imports.insert(abi.module.clone()) {
            return;
        }
        if abi.in_library {
            self.library_modules.insert(abi.module.clone());
        }
        // The definitions of the types the file's exports reach (D4 of `codegen-aggregates`):
        // no name is defined, so naming such a type still needs it in scope. The definition of
        // a type this file can see also gives its fields and variants, under each field's own
        // visibility; that of a type hidden from it serves layout alone (D7 of
        // `packages-and-imports`).
        for definition in &abi.type_definitions {
            let (id, type_definition, marker) = crate::types::type_definition_from_abi(definition);
            let known = self.seen_nominals.entry(id.name.clone()).or_default();
            if !known.contains(&id) {
                known.push(id.clone());
            }
            if self.sees_type(
                definition.visibility,
                &definition.package(),
                definition.in_library,
            ) {
                self.exported_nominals.insert(id.clone());
                if let Some(visibilities) = FieldVisibilities::of(
                    definition.visibility,
                    Some(definition.package()).filter(|package| !package.is_empty()),
                    definition.field_visibilities.iter().copied(),
                ) {
                    self.field_visibilities
                        .entry(id.clone())
                        .or_insert(visibilities);
                }
            }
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
            // A class's contents as this file sees them (D18 of `classes`); its entry's
            // members are this file's to use when it can see the class.
            if let prism_abi::AbiTypeMembers::Class(class) = &definition.members {
                self.ingest_class(
                    &id,
                    definition.visibility,
                    &definition.package(),
                    definition.in_library,
                    class,
                );
                continue;
            }
            self.note_field_names(&type_definition);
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
                // Its fields and variants are this file's to use when it can see the type.
                let package = abi.package.as_deref().unwrap_or("");
                if self.sees_type(*visibility, package, abi.in_library) {
                    self.exported_nominals.insert(id);
                }
            }
            match sym {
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
                    name,
                    type_parameters,
                    variants,
                    ..
                } => {
                    let parameters = type_parameters_from_abi(type_parameters);
                    let variants = variants
                        .iter()
                        .map(|(v_name, f_types)| {
                            let payloads = f_types.iter().map(|ty| type_from_abi(ty, &parameters));
                            (v_name.clone(), payloads.collect())
                        })
                        .collect();
                    let id = NominalId::new(abi.module.clone(), name.clone());
                    self.types.insert_definition(
                        id,
                        TypeDef::Enum {
                            parameters,
                            variants,
                        },
                    );
                }
                _ => {}
            }
        }
    }

    /// Whether this file can see a type declared with `visibility` in the package `package`
    /// (with dots) of the workspace or, with `in_library`, of the bundled library: a public
    /// type; an `internal` one of this file's origin; a `package` one of this file's package.
    /// A private type is seen in its own file only. A type the file cannot see gives it no
    /// field and no variant: its definition serves layout alone (D7 of
    /// `packages-and-imports`).
    fn sees_type(&self, visibility: Visibility, package: &str, in_library: bool) -> bool {
        match visibility {
            Visibility::Public => true,
            Visibility::Internal => in_library == self.in_library,
            Visibility::Package => package == self.current_package.as_deref().unwrap_or(""),
            Visibility::Private => false,
        }
    }

    // Also ownership (receiver modes).
    /// Brings the symbol `sym` of `abi` into the level `level` of the file's scope under the
    /// name `visible`: a type or a value by that name, an extension or a member under it for
    /// its receiver. With `bare_variants`, an enum also brings the bare names of its variants.
    fn ingest_symbol(
        &mut self,
        level: ImportLevel,
        abi: &FileAbi,
        sym: &ExportedSymbol,
        visible: &str,
        bare_variants: bool,
    ) {
        // The name the symbol is declared under, when the file sees it under another one.
        let alias_of = |declared: &str| (declared != visible).then(|| declared.to_string());
        match sym {
            ExportedSymbol::Struct {
                visibility, name, ..
            } => {
                let symbol = Symbol::struct_decl(
                    NominalId::new(abi.module.clone(), name.clone()),
                    *visibility,
                    abi.package.clone(),
                    Span::dummy(),
                );
                self.env
                    .define_import_at(level, &abi.module, visible, symbol);
            }
            ExportedSymbol::Function {
                visibility,
                kind,
                is_compose,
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
                .with_vararg(params.iter().position(|p| p.is_vararg))
                // The exported functions of its name say whether its path carries its
                // parameter types (D13 of `overloads`).
                .with_signature(abi_overloaded(abi, sym));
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
                            return;
                        };
                        let receiver_ty = type_from_abi(&receiver.ty, &type_parameters);
                        let key = (ReceiverKey::of(&receiver_ty), visible.to_string());
                        self.note_receiver_name(visible);
                        self.members.entry(key).or_insert(Extension {
                            mode: receiver.mode,
                            receiver: receiver_ty,
                            module: abi.module.clone(),
                            symbol,
                            builtin: Some(entry.builtin),
                            property: false,
                            context: None,
                            is_operator: *is_operator,
                            alias_of: alias_of(name),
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
                                visible,
                                receiver.mode,
                                *is_operator,
                            ),
                        );
                        let extension = Extension {
                            // An extension on a class receives the object (D5 of
                            // `classes`).
                            mode: match receiver_ty {
                                Type::Class { .. } => prism_ast::ReceiverMode::Consuming,
                                _ => receiver.mode,
                            },
                            receiver: receiver_ty,
                            module: abi.module.clone(),
                            symbol: symbol.with_context(context_ty.clone()),
                            builtin: None,
                            property: false,
                            context: context_ty,
                            is_operator: *is_operator,
                            alias_of: alias_of(name),
                        };
                        if *drives_composition {
                            self.drives_composition.insert(extension.path(name));
                        }
                        self.register_fact_function(extension.path(name), *asserts, *true_for_null);
                        if *track_caller {
                            self.track_caller.insert(extension.path(name));
                        }
                        self.ingest_extension(level, &abi.module, key, extension);
                    }
                    None => {
                        match intrinsic {
                            Some(Some(entry)) => {
                                self.intrinsic_functions
                                    .insert((abi.module.clone(), name.clone()), entry.builtin);
                            }
                            Some(None) => return,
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
                        self.env.define_import_at(
                            level,
                            &abi.module,
                            visible,
                            symbol.with_context(context_ty),
                        )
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
                        None => return,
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
                let key = (ReceiverKey::of(&receiver_ty), visible.to_string());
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
                        alias_of: alias_of(name).map(|_| setter_name.clone()),
                    };
                    if *track_caller {
                        self.track_caller.insert(setter.path(&setter_name));
                    }
                    let setter_key = (
                        ReceiverKey::of(&receiver_ty),
                        properties::setter_name(visible),
                    );
                    self.ingest_extension(level, &abi.module, setter_key, setter);
                    self.setter_names.insert(visible.to_string());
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
                    alias_of: alias_of(name),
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
                    self.ingest_extension(level, &abi.module, key, extension);
                }
            }
            ExportedSymbol::Enum {
                visibility,
                name,
                type_parameters,
                variants,
                ..
            } => {
                let id = NominalId::new(abi.module.clone(), name.clone());
                let symbol =
                    Symbol::enum_decl(id.clone(), *visibility, abi.package.clone(), Span::dummy());
                self.env
                    .define_import_at(level, &abi.module, visible, symbol);
                if !bare_variants {
                    return;
                }
                let parameters = type_parameters_from_abi(type_parameters);
                let enum_ty = Type::Enum {
                    id,
                    arguments: parameter_types(&parameters),
                };
                for (v_name, f_types) in variants {
                    let f_types: Vec<Type> = f_types
                        .iter()
                        .map(|ty| type_from_abi(ty, &parameters))
                        .collect();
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
                            Type::function(false, f_types, enum_ty.clone()),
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
            // A class is named as a type, and as its constructor where it is called; its
            // members come with its entry ([`Self::ingest_class`]). A nested class is named
            // through the class around it.
            ExportedSymbol::Class {
                visibility, name, ..
            } => {
                if name.contains('.') {
                    return;
                }
                let symbol = Symbol::class_decl(
                    NominalId::new(abi.module.clone(), name.clone()),
                    *visibility,
                    abi.package.clone(),
                    Span::dummy(),
                );
                self.env
                    .define_import_at(level, &abi.module, visible, symbol);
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
                self.env
                    .define_import_at(level, &abi.module, visible, symbol);
            }
        }
    }

    /// Adds the extension function or property `extension` of `module` to the level `level`,
    /// keyed by `key`: a member of its receiver type when a member file declares it on a
    /// built-in type (D3 of `core-library-in-prism`, D13 of `packages-and-imports`), whatever
    /// the level, and an extension of that level otherwise.
    fn ingest_extension(
        &mut self,
        level: ImportLevel,
        module: &str,
        key: (ReceiverKey, String),
        extension: Extension,
    ) {
        if crate::intrinsics::MEMBER_FILES.contains(&module)
            && is_built_in_type(&extension.receiver)
        {
            self.note_receiver_name(&key.1);
            self.members.entry(key).or_insert(extension);
        } else {
            // A declaration another level gives already is no second extension of the name.
            let elsewhere = self.extension_keys.contains(&key)
                && self.imported_elsewhere(level as usize, module, &key, &extension);
            let layer = self.imported_extensions[level as usize]
                .entry(key.clone())
                .or_default();
            let first_of_layer = layer.count() == 0;
            if layer.insert(module, extension) && !elsewhere {
                self.note_extension(&key, first_of_layer);
            }
        }
    }
}

/// Whether the exported function `symbol` of `abi` shares its name with another exported
/// function of its file, and its receiver type constructor, receiver mode and context for an
/// extension: its path then carries its parameter types (D13 of `overloads`). One lookup in
/// the ABI's index of names, which holds every exported function of the name.
fn abi_overloaded(abi: &FileAbi, symbol: &ExportedSymbol) -> bool {
    let ExportedSymbol::Function {
        name,
        receiver,
        context,
        is_operator,
        ..
    } = symbol
    else {
        return false;
    };
    let key = |receiver: &Option<prism_abi::AbiReceiver>, is_operator: bool| {
        receiver.as_ref().map(|receiver| {
            (
                abi_constructor_name(&receiver.ty),
                operator_declarations::extension_name(name, receiver.mode, is_operator),
            )
        })
    };
    let own = key(receiver, *is_operator);
    // A function named like an exported struct overloads its constructor.
    let constructor = receiver.is_none()
        && abi
            .symbols_named(name)
            .any(|other| matches!(other, ExportedSymbol::Struct { .. }));
    constructor
        || abi
            .symbols_named(name)
            .filter(|other| match other {
                ExportedSymbol::Function {
                    receiver: other_receiver,
                    context: other_context,
                    is_operator: other_operator,
                    ..
                } => key(other_receiver, *other_operator) == own && other_context == context,
                _ => false,
            })
            .nth(1)
            .is_some()
}
