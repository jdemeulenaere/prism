//! Pass 1: the registration of a file's own declarations.
//!
//! [`TypeChecker::register_module_declarations`] declares every struct, enum, function,
//! extension and top-level value of the file before any body is checked, so a declaration
//! may refer to a later one. The checks of a declaration that need no body are here too:
//! annotations, the intrinsic and external declarations of library files, type parameter
//! names and infinitely sized types (`E4023`). Operator and hook declarations are checked
//! in `operators`, markers in `ownership`.

use super::extensions::{Extension, ReceiverKey};
use super::ownership::{HEAP, RC};
use super::structs::FieldVisibilities;
use super::{operator_declarations, TypeChecker};
use crate::error::TypeError;
use crate::scope::{ImportLookup, Mutability, Symbol, SymbolKind};
use crate::types::{NominalId, Type, TypeDef, TypeParameter};
use prism_ast::decl::{Declaration, FunctionBody, FunctionDecl, ReceiverMode};
use prism_ast::module::SourceFile;
use prism_ast::{Span, Visibility};
use prism_typed_tree::DeclarationPath;
use std::collections::HashSet;

impl TypeChecker {
    /// Reports `E4001` for each annotation of `source_file` whose name does not exist (D8 of
    /// `kotlin-spellings`): one that is neither `Composable`, which the parser turned into the
    /// flag of what it marks, ignored, nor one of the library's. The parser lists every
    /// annotation of the file, wherever it stands, so this is one name match per annotation
    /// and no walk of the tree.
    fn check_annotation_uses(&mut self, source_file: &SourceFile) {
        for annotation in &source_file.annotation_uses {
            let name = annotation.name.as_str();
            if !prism_ast::is_ignored_annotation(name)
                && !prism_ast::is_library_annotation(name)
                && name != prism_ast::COMPOSABLE_ANNOTATION
                && name != prism_ast::UNSAFE_VARIANCE_ANNOTATION
            {
                self.errors.push(TypeError::UnresolvedAnnotation {
                    name: name.to_string(),
                    span: annotation.span,
                });
            }
        }
    }

    // Also compose: several of these rules are those of the compose library's annotations.
    /// Reports `E4029` for each of the library's annotations in `source_file` that breaks a
    /// rule of its own (D2 of `compose-library-in-prism`): a declaration of a kind it does not
    /// apply to, a repeat, and `@DrivesComposition` on a composable. The parser lets them stand
    /// before declarations and fields only, and only library files reach the checker with them
    /// (a workspace file's are `E3002`). Any other annotation is ignored here: whether its name
    /// exists is [`Self::check_annotation_uses`]'s question.
    fn check_annotations(&mut self, source_file: &SourceFile) {
        self.check_annotation_uses(source_file);
        const HELP: &str = "the library's annotations are '@ExplicitGroupsComposable' on a composable function, '@Keeper' on a struct, '@DrivesComposition' and '@TrackCaller' on a function that is not composable, '@TrackCaller' and '@ObservableRead' on an extension property, and '@Embedded' on a struct's 'val' field; a member function of a final class takes '@IterationList'";
        let mut problems: Vec<(String, Span)> = Vec::new();
        for declaration in &source_file.declarations {
            let annotations = declaration.annotations();
            for (index, annotation) in annotations.iter().enumerate() {
                let name = annotation.name.as_str();
                if !prism_ast::is_library_annotation(name) {
                    continue;
                }
                let repeated = annotations[..index]
                    .iter()
                    .any(|earlier| earlier.name == name);
                let compose_function =
                    matches!(declaration, Declaration::Function(f) if f.is_compose);
                let function = matches!(declaration, Declaration::Function(_));
                let property = matches!(declaration, Declaration::ExtensionProperty(_));
                let reference_property = matches!(
                    declaration,
                    Declaration::ExtensionProperty(p)
                        if matches!(p.ty.kind, prism_ast::types::TypeKind::Reference { .. })
                );
                let problem = match name {
                    _ if repeated => Some(format!("'@{}' is written twice", name)),
                    prism_ast::EXPLICIT_GROUPS_ANNOTATION if !compose_function => Some(format!(
                        "'@{}' applies only to a composable function ('@Composable fun')",
                        name
                    )),
                    prism_ast::KEEPER_ANNOTATION
                        if !matches!(declaration, Declaration::Struct(_)) =>
                    {
                        Some(format!("'@{}' applies only to a struct", name))
                    }
                    prism_ast::DRIVES_COMPOSITION_ANNOTATION if !function || compose_function => {
                        Some(format!(
                            "'@{}' applies only to a function that is not composable: a composable always runs during a pass",
                            name
                        ))
                    }
                    // A composable's calls are rewritten by the compose transform, which passes no
                    // location (D6 of `library-state`).
                    prism_ast::TRACK_CALLER_ANNOTATION
                        if !(function || property) || compose_function =>
                    {
                        Some(format!(
                            "'@{}' applies only to a function that is not composable, an external or an extension property",
                            name
                        ))
                    }
                    prism_ast::OBSERVABLE_READ_ANNOTATION if !reference_property => {
                        Some(format!(
                            "'@{}' applies only to an extension property whose type is a reference ('&T'): its getter lends what it reads",
                            name
                        ))
                    }
                    prism_ast::EMBEDDED_ANNOTATION => Some(format!(
                        "'@{}' applies only to a struct's 'val' field",
                        name
                    )),
                    // A member of a final class only (`state-objects` D11), which the class's
                    // registration checks.
                    prism_ast::ITERATION_LIST_ANNOTATION => Some(format!(
                        "'@{}' applies only to a member function of a final class",
                        name
                    )),
                    // The fact annotations of `smart-casts` (D11).
                    prism_ast::ASSERTS_ANNOTATION | prism_ast::TRUE_FOR_NULL_ANNOTATION => {
                        super::smart_casts::fact_annotation_problem(name, declaration)
                    }
                    _ => None,
                };
                if let Some(message) = problem {
                    problems.push((message, annotation.span));
                }
            }
            // A field takes `@Embedded` alone, on a `val` field, once per struct (D7 of
            // `library-state`).
            if let Declaration::Struct(structure) = declaration {
                let mut embedded = 0;
                for field in &structure.fields {
                    for (index, annotation) in field.annotations.iter().enumerate() {
                        let name = annotation.name.as_str();
                        if !prism_ast::is_library_annotation(name) {
                            continue;
                        }
                        let repeated = field.annotations[..index]
                            .iter()
                            .any(|earlier| earlier.name == name);
                        let problem = match name {
                            _ if repeated => Some(format!("'@{}' is written twice", name)),
                            prism_ast::EMBEDDED_ANNOTATION if field.is_var => Some(format!(
                                "'@{}' applies only to a 'val' field: the borrows it converts to point at the field",
                                name
                            )),
                            prism_ast::EMBEDDED_ANNOTATION => {
                                embedded += 1;
                                (embedded > 1).then(|| {
                                    format!(
                                        "'{}' embeds another field already: a struct embeds at most one",
                                        structure.name
                                    )
                                })
                            }
                            _ => Some(format!(
                                "'@{}' does not apply to a struct field; a field takes '@Embedded' only",
                                name
                            )),
                        };
                        if let Some(message) = problem {
                            problems.push((message, annotation.span));
                        }
                    }
                }
            }
        }
        for (message, span) in problems {
            self.errors.push(TypeError::InvalidLibraryDeclaration {
                message,
                help: Some(HELP.to_string()),
                span,
            });
        }
    }

    /// Reports a duplicate type parameter of one declaration, and one named like a built-in
    /// type the lowering fixes, with `E4010` (D12 of `generics`).
    pub(super) fn check_type_parameter_names(&mut self, parameters: &[prism_ast::TypeParameter]) {
        const BUILT_IN: &[&str] = &[
            "Byte", "Short", "Int", "Long", "Float", "Double", "Bool", "Boolean", "Char", "String",
            "Unit", "Nothing", "Heap", "Rc", "Any",
        ];
        let mut seen = HashSet::new();
        for parameter in parameters {
            if BUILT_IN.contains(&parameter.name.as_str()) {
                self.errors.push(TypeError::InvalidTypeParameterName {
                    message: format!(
                        "type parameter '{}' would hide the built-in type '{}'; choose another name",
                        parameter.name, parameter.name
                    ),
                    span: parameter.span,
                });
            } else if !seen.insert(parameter.name.as_str()) {
                self.errors.push(TypeError::InvalidTypeParameterName {
                    message: format!(
                        "type parameter '{}' is declared twice in one list",
                        parameter.name
                    ),
                    span: parameter.span,
                });
            }
        }
    }

    /// Binds the bare name of a variant of `enum_name` at module level.
    ///
    /// Variants are namespaced by their enum, so when two enums declare the same variant name the
    /// bare name is unbound and recorded as ambiguous rather than reported as a duplicate. Any
    /// other clash is a duplicate symbol, returned as `E4010`.
    #[allow(clippy::result_large_err)]
    pub(super) fn define_variant(
        &mut self,
        enum_name: &str,
        symbol: Symbol,
    ) -> Result<(), TypeError> {
        let name = symbol.name.clone();
        if self.ambiguous_variants.contains(&name) {
            return Ok(());
        }
        if let Some(owner) = self.variant_owners.get(&name) {
            if owner != enum_name {
                self.env.remove(&name);
                self.variant_owners.remove(&name);
                self.ambiguous_variants.insert(name);
                return Ok(());
            }
        }
        self.env.define(symbol)?;
        self.variant_owners.insert(name, enum_name.to_string());
        Ok(())
    }

    /// Reports `E4023` for each struct or enum of the file that contains itself by value (D20 of
    /// `codegen-aggregates`): through its fields or payloads, nullables and other structs and
    /// enums with their type arguments substituted, but not through `Heap<T>`, references or
    /// function types, which hold their values elsewhere.
    pub(super) fn check_finite_sizes(&mut self, source_file: &SourceFile) {
        for decl in &source_file.declarations {
            let (name, name_span, type_parameters) = match decl {
                Declaration::Struct(s) => (&s.name, s.name_span, &s.type_parameters),
                Declaration::Enum(e) => (&e.name, e.name_span, &e.type_parameters),
                _ => continue,
            };
            let id = NominalId::new(self.module_path.clone(), name.clone());
            let Some(definition) = self.types.definition(&id) else {
                continue;
            };
            let arguments = parameter_types(&type_parameters_of(type_parameters));
            let declared = match definition {
                TypeDef::Struct { .. } => Type::Struct {
                    id: id.clone(),
                    arguments,
                },
                TypeDef::Enum { .. } => Type::Enum {
                    id: id.clone(),
                    arguments,
                },
            };
            let mut stack = vec![declared.clone()];
            let mut path = Vec::new();
            if self.contains_by_value(&declared, &id, &mut stack, &mut path) {
                let steps: Vec<String> = path.iter().map(|ty| format!("'{}'", ty)).collect();
                self.errors.push(TypeError::InfinitelySizedType {
                    type_name: name.clone(),
                    path: format!("'{}' contains {}", name, steps.join(", which contains ")),
                    span: name_span,
                });
            }
        }
    }

    /// Whether a value of the struct or enum `ty` contains a value of the struct or enum `target`
    /// by value, leaving in `path` the member types leading to it. `stack` holds the types being
    /// expanded: a type already on it, other than `target`, is on a cycle `target` is not on, and
    /// is not expanded again. Neither is a type deeper than [`MAXIMUM_EXPANSION_DEPTH`] or larger
    /// than [`MAXIMUM_EXPANDED_TYPE_SIZE`], which only a generic type growing its own arguments
    /// reaches; that type's own declaration reaches itself at once, so it is reported there.
    fn contains_by_value(
        &self,
        ty: &Type,
        target: &NominalId,
        stack: &mut Vec<Type>,
        path: &mut Vec<Type>,
    ) -> bool {
        let members: Vec<Type> = match ty {
            Type::Struct { id, arguments } => self
                .types
                .instantiated_fields(id, arguments)
                .unwrap_or_default()
                .into_iter()
                .map(|(_, _, ty)| ty)
                .collect(),
            Type::Enum { id, arguments } => self
                .types
                .instantiated_variants(id, arguments)
                .unwrap_or_default()
                .into_iter()
                .flat_map(|(_, payloads)| payloads)
                .collect(),
            _ => return false,
        };
        for member in members {
            // A nullable holds its payload inline; `Heap<T>`, references and functions do not.
            let mut held = &member;
            while let Type::Nullable(inner) = held {
                held = inner;
            }
            let Some(id) = held.nominal_id() else {
                continue;
            };
            path.push(member.clone());
            if id == target {
                return true;
            }
            let expandable = stack.len() <= MAXIMUM_EXPANSION_DEPTH
                && type_size(held) <= MAXIMUM_EXPANDED_TYPE_SIZE;
            if expandable && !stack.contains(held) {
                stack.push(held.clone());
                let found = self.contains_by_value(held, target, stack, path);
                stack.pop();
                if found {
                    return true;
                }
            }
            path.pop();
        }
        false
    }

    // Also ownership (markers, hooks) and structs (field visibility and defaults).
    /// Pass 1: Registers all top-level symbols (functions, structs, enums, variables) in module scope.
    ///
    /// Enables forward references so functions can call sibling functions declared later in the file.
    /// Every struct and enum name is declared before any annotation is lowered, so field and
    /// signature types may name types declared later in the file.
    pub fn register_module_declarations(&mut self, source_file: &SourceFile) {
        self.check_annotations(source_file);
        // `Heap(...)` always constructs a box, so a top-level declaration named `Heap` could
        // never be called or named (D2 of `heap-boxes`), and `List` is the built-in list type
        // (D2 of `collections`). An extension is named by its receiver.
        for decl in &source_file.declarations {
            let (name, span) = match decl {
                Declaration::Function(f) if f.receiver.is_none() => (&f.name, f.span),
                Declaration::Struct(s) => (&s.name, s.span),
                Declaration::Enum(e) => (&e.name, e.span),
                Declaration::Var(v) => (&v.name, v.span),
                Declaration::Class(c) => (&c.name, c.span),
                Declaration::Function(_) | Declaration::ExtensionProperty(_) => continue,
            };
            // The number types are built in too (D1 of `numeric-tower`).
            let number = matches!(
                name.as_str(),
                "Byte" | "Short" | "Int" | "Long" | "Float" | "Double"
            );
            if name == HEAP || name == RC || name == "Any" || number {
                self.errors.push(TypeError::BuiltinNameDeclared {
                    name: name.clone(),
                    span,
                });
            }
        }
        for decl in &source_file.declarations {
            let symbol = match decl {
                Declaration::Struct(s) => {
                    let mut seen_fields = HashSet::new();
                    for f in &s.fields {
                        if !seen_fields.insert(f.name.clone()) {
                            self.errors.push(TypeError::DuplicateSymbol {
                                name: format!(
                                    "duplicate field '{}' in struct '{}'",
                                    f.name, s.name
                                ),
                                span: f.span,
                            });
                        }
                    }
                    self.check_type_parameter_names(&s.type_parameters);
                    let id = NominalId::new(self.module_path.clone(), s.name.clone());
                    let members: Vec<&prism_ast::types::Type> =
                        s.fields.iter().map(|f| &f.ty).collect();
                    let marker_parameters =
                        prism_abi::marker_parameters(&s.type_parameters, &members);
                    self.types
                        .insert_marker(id.clone(), s.marker, marker_parameters);
                    // The parameters are known before any annotation is lowered; the fields
                    // follow below.
                    self.types.insert_definition(
                        id.clone(),
                        TypeDef::Struct {
                            parameters: type_parameters_of(&s.type_parameters),
                            fields: Vec::new(),
                        },
                    );
                    Symbol::struct_decl(id, s.visibility, self.current_package.clone(), s.span)
                }
                Declaration::Enum(e) => {
                    let mut seen_variants = HashSet::new();
                    for v in &e.variants {
                        if !seen_variants.insert(v.name.clone()) {
                            self.errors.push(TypeError::DuplicateSymbol {
                                name: format!(
                                    "duplicate variant '{}' in enum '{}'",
                                    v.name, e.name
                                ),
                                span: v.span,
                            });
                        }
                    }
                    self.check_type_parameter_names(&e.type_parameters);
                    let id = NominalId::new(self.module_path.clone(), e.name.clone());
                    let members: Vec<&prism_ast::types::Type> =
                        e.variants.iter().flat_map(|v| &v.fields).collect();
                    let marker_parameters =
                        prism_abi::marker_parameters(&e.type_parameters, &members);
                    self.types
                        .insert_marker(id.clone(), e.marker, marker_parameters);
                    self.types.insert_definition(
                        id.clone(),
                        TypeDef::Enum {
                            parameters: type_parameters_of(&e.type_parameters),
                            variants: Vec::new(),
                        },
                    );
                    if e.is_class() {
                        self.types.insert_enum_class(
                            id.clone(),
                            prism_typed_tree::EnumClassDef::default(),
                        );
                        // `name` and `ordinal` read through an implicit `this`.
                        self.note_receiver_name("name");
                        self.note_receiver_name("ordinal");
                    }
                    Symbol::enum_decl(id, e.visibility, self.current_package.clone(), e.span)
                        .with_enum_class(e.is_class())
                }
                _ => continue,
            };
            self.define_top_level(symbol);
        }
        // So are the classes, nested ones included (D2 of `classes`).
        self.register_class_names(source_file);
        // Their bounds and supertypes, before any signature is lowered: a type argument
        // written in one is checked against its bound through the hierarchy (D6 of
        // `generic-classes`).
        self.register_class_bounds(source_file);
        self.register_supertypes(source_file);
        // A type's hooks are part of its definition, known before any body or extension is
        // checked (D10 of `drop-and-clone-hooks`); their shapes are checked with the extensions.
        let hooks = prism_abi::hook_types(source_file);
        for name in hooks.drop {
            let id = NominalId::new(self.module_path.clone(), name.to_string());
            self.types.insert_drop_hook(id);
        }
        for name in hooks.clone {
            let id = NominalId::new(self.module_path.clone(), name.to_string());
            self.types.insert_clone_hook(id);
        }
        // So is the keeper annotation (D6 of `compose-library-in-prism`).
        for decl in &source_file.declarations {
            if let Declaration::Struct(s) = decl {
                if s.is_keeper() {
                    let id = NominalId::new(self.module_path.clone(), s.name.clone());
                    self.types.insert_keeper(id);
                }
                if let Some(index) = s.fields.iter().position(|field| field.is_embedded()) {
                    let id = NominalId::new(self.module_path.clone(), s.name.clone());
                    self.types.insert_embedded(id, index);
                }
            }
        }

        for decl in &source_file.declarations {
            match decl {
                Declaration::Struct(s) => {
                    let parameters = self.struct_type_parameters(s);
                    // Its parameters' word forms are known before its fields are lowered.
                    let id = NominalId::new(self.module_path.clone(), s.name.clone());
                    self.types
                        .set_struct_type_parameters(&id, parameters.clone());
                    let fields = self.with_type_parameters(parameters.clone(), |c| {
                        for f in &s.fields {
                            c.check_annotation_names(&f.ty);
                        }
                        s.fields
                            .iter()
                            .map(|f| (f.name.clone(), f.is_var, c.lower_type(&f.ty)))
                            .collect()
                    });
                    let id = NominalId::new(self.module_path.clone(), s.name.clone());
                    if let Some(visibilities) = FieldVisibilities::of(
                        s.visibility,
                        self.current_package.clone(),
                        s.fields
                            .iter()
                            .map(|f| f.visibility.unwrap_or(Visibility::Public)),
                    ) {
                        self.field_visibilities.insert(id.clone(), visibilities);
                    }
                    let defaults = prism_ast::field_default_inputs(&s.fields);
                    if defaults.iter().any(Option::is_some) {
                        self.field_defaults.insert(id.clone(), defaults);
                    } else {
                        self.field_defaults.remove(&id);
                    }
                    let definition = TypeDef::Struct { parameters, fields };
                    self.note_field_names(&definition);
                    self.types.replace_definition(id, definition);
                }
                Declaration::Enum(e) => {
                    let parameters = type_parameters_of(&e.type_parameters);
                    let variants: Vec<(String, Vec<Type>)> =
                        self.with_type_parameters(parameters.clone(), |c| {
                            for payload in e.variants.iter().flat_map(|v| &v.fields) {
                                c.check_annotation_names(payload);
                            }
                            e.variants
                                .iter()
                                .map(|v| {
                                    (
                                        v.name.clone(),
                                        v.fields.iter().map(|f| c.lower_type(f)).collect(),
                                    )
                                })
                                .collect()
                        });
                    let id = NominalId::new(self.module_path.clone(), e.name.clone());
                    // Inside the declaration, the enum is applied to its own parameters. An
                    // enum class's values are ordinals (D9 of `data-enum-sealed`).
                    let enum_ty = if e.is_class() {
                        self.types.insert_enum_class(
                            id.clone(),
                            prism_typed_tree::EnumClassDef {
                                qualified_name: match &self.current_package {
                                    Some(package) if !package.is_empty() => {
                                        format!("{}.{}", package, e.name)
                                    }
                                    _ => e.name.clone(),
                                },
                            },
                        );
                        Type::EnumClass(id.clone())
                    } else {
                        Type::Enum {
                            id: id.clone(),
                            arguments: parameter_types(&parameters),
                        }
                    };
                    self.types.replace_definition(
                        id,
                        TypeDef::Enum {
                            parameters: parameters.clone(),
                            variants: variants.clone(),
                        },
                    );

                    for (v_name, f_types) in &variants {
                        let v_sym = if f_types.is_empty() {
                            Symbol::top_level_variable(
                                v_name.clone(),
                                enum_ty.clone(),
                                Mutability::Val,
                                e.visibility,
                                self.current_package.clone(),
                                e.span,
                            )
                            .with_module(self.module_path.clone())
                        } else {
                            Symbol::function_with_defaults(
                                v_name.clone(),
                                Type::function(false, f_types.clone(), enum_ty.clone()),
                                vec![String::new(); f_types.len()],
                                vec![None; f_types.len()],
                                e.visibility,
                                self.current_package.clone(),
                                e.span,
                            )
                            .with_module(self.module_path.clone())
                            .with_type_parameters(parameters.clone())
                        };
                        if let Err(err) = self.define_variant(&e.name, v_sym) {
                            self.errors.push(err);
                        }
                    }
                }
                // A class's members are registered once every type name is known (below).
                Declaration::Class(_) => {}
                // Extensions are registered once every struct's fields are known (below).
                Declaration::Function(f) if f.receiver.is_some() => {}
                Declaration::ExtensionProperty(_) => {}
                Declaration::Function(f) => {
                    self.register_function_decl(f);
                }
                Declaration::Var(v) => {
                    let ty = if let Some(annot) = &v.ty {
                        self.check_annotation_names(annot);
                        self.lower_type(annot)
                    } else if v.visibility != Visibility::Private {
                        self.errors.push(TypeError::TypeMismatch {
                            expected: Type::Error,
                            found: Type::Error,
                            span: v.span,
                            help: None,
                        });
                        Type::Error
                    } else {
                        Type::Error
                    };

                    let sym = Symbol::top_level_variable(
                        v.name.clone(),
                        ty,
                        Mutability::Val,
                        v.visibility,
                        self.current_package.clone(),
                        v.span,
                    )
                    .with_module(self.module_path.clone());
                    self.define_value(sym);
                    if v.is_const {
                        self.constants
                            .insert(DeclarationPath::new(self.module_path.clone(), &v.name));
                    }
                }
            }
        }

        // The members and constructors of the classes, before the extensions: a member
        // takes precedence over an extension of its name (D9 of `classes`).
        self.register_class_members(source_file);

        // The library's intrinsic members first, so that an extension named like one is
        // reported (D7 of `standard-library`).
        for decl in &source_file.declarations {
            match decl {
                Declaration::Function(f) if f.receiver.is_some() && f.is_intrinsic() => {
                    self.register_intrinsic_extension(f);
                }
                Declaration::ExtensionProperty(p) if p.is_intrinsic() => {
                    self.register_intrinsic_property(p)
                }
                _ => {}
            }
        }
        for decl in &source_file.declarations {
            match decl {
                Declaration::Function(f) if f.receiver.is_some() && !f.is_intrinsic() => {
                    self.register_extension_decl(f, false);
                }
                // A property with a getter is an extension read without parentheses, in the
                // table extension functions use (D6 of `core-library-in-prism`).
                Declaration::ExtensionProperty(p) => {
                    if let Some(getter) = p.getter_function() {
                        self.register_extension_decl(&getter, true);
                    }
                    // A setter is the extension `name#set` (D8 of
                    // `writable-extension-properties`).
                    if let Some(setter) = p.setter_function() {
                        self.register_extension_decl(&setter, false);
                        self.setter_names.insert(p.name.clone());
                    }
                }
                _ => {}
            }
        }
        self.check_unpaired_accessors();
        self.assign_signatures(source_file);
    }

    /// Checks the intrinsic declaration whose path is `module::receiver.name` and whose text
    /// is `text` against the catalog (D6 of `standard-library`), returning its entry, or
    /// reporting `E4029` for a path the catalog does not have or a different signature.
    fn check_intrinsic(
        &mut self,
        receiver: Option<&str>,
        name: &str,
        text: &str,
        span: Span,
    ) -> Option<&'static crate::intrinsics::Intrinsic> {
        let Some(entry) = crate::intrinsics::lookup(&self.module_path, receiver, name) else {
            let on = receiver.map_or(String::new(), |receiver| format!(" on '{}'", receiver));
            self.errors.push(TypeError::InvalidLibraryDeclaration {
                message: format!(
                    "the compiler provides no intrinsic '{}'{} in '/{}'",
                    name, on, self.module_path
                ),
                help: Some(
                    "an intrinsic declares a function the compiler lowers itself; write a function with a body instead".to_string(),
                ),
                span,
            });
            return None;
        };
        if entry.signature != text {
            let message = format!(
                "the intrinsic '{}' is declared as '{}', but the compiler provides '{}'",
                name, text, entry.signature
            );
            self.errors.push(TypeError::InvalidLibraryDeclaration {
                message,
                help: Some(format!("declare it as '{}'", entry.signature)),
                span,
            });
        }
        Some(entry)
    }

    /// Reports `E4029` for each rule of external functions `f` breaks (D5 of
    /// `standard-library`): an external is not `public`, generic, an extension or `compose`, has
    /// no default values, and returns no type holding a reference.
    fn check_external(&mut self, f: &FunctionDecl) {
        let mut broken = Vec::new();
        if f.visibility == Visibility::Public {
            broken.push((
                "is 'public'",
                "make it private and call it from a public function of the library",
            ));
        }
        if !f.type_parameters.is_empty() {
            broken.push((
                "is generic",
                "one runtime symbol has one machine signature: declare one external per type",
            ));
        }
        if f.receiver.is_some() {
            broken.push((
                "is an extension",
                "declare a plain external and an extension calling it",
            ));
        }
        if f.is_compose {
            broken.push((
                "is composable",
                "declare a plain external and a composable calling it",
            ));
        }
        if f.params.iter().any(|p| p.default_value.is_some()) {
            broken.push((
                "has default values",
                "give the defaults to a function calling it",
            ));
        }
        let result = f.return_type.as_ref().map(|ty| self.lower_type(ty));
        if result
            .as_ref()
            .is_some_and(|ty| ty.reference_outside_functions().is_some())
        {
            broken.push((
                "returns a type holding a reference",
                "no elision rule can make the runtime's answer safe: return an owned value",
            ));
        }
        for (rule, help) in broken {
            self.errors.push(TypeError::InvalidLibraryDeclaration {
                message: format!("the external function '{}' {}", f.name, rule),
                help: Some(help.to_string()),
                span: f.span,
            });
        }
    }

    /// Registers the intrinsic extension `f` of a library file as a member of its receiver
    /// type, once the catalog accepts it (D6 and D7 of `standard-library`).
    fn register_intrinsic_extension(&mut self, f: &FunctionDecl) {
        let receiver = f.receiver.as_ref().expect("an extension has a receiver");
        let text = crate::intrinsics::declaration_text(f);
        let constructor = crate::intrinsics::constructor_name(&receiver.ty);
        let Some(entry) = self.check_intrinsic(constructor, &f.name, &text, f.span) else {
            return;
        };
        let receiver_ty = self.with_type_parameters(self.function_type_parameters(f), |c| {
            c.check_annotation_names(&receiver.ty);
            c.lower_type(&receiver.ty)
        });
        let symbol = self.function_symbol(f);
        let key = (ReceiverKey::of(&receiver_ty), f.name.clone());
        self.note_receiver_name(&f.name);
        self.members.insert(
            key,
            Extension {
                mode: receiver.mode,
                receiver: receiver_ty,
                module: self.module_path.clone(),
                symbol,
                builtin: Some(entry.builtin),
                property: false,
                context: None,
                is_operator: f.is_operator,
            },
        );
    }

    /// Registers the intrinsic property `p` of a library file as a member of its receiver type
    /// (D6 and D7 of `standard-library`).
    fn register_intrinsic_property(&mut self, p: &prism_ast::decl::ExtensionPropertyDecl) {
        let text = crate::intrinsics::property_text(p);
        let constructor = crate::intrinsics::constructor_name(&p.receiver);
        let Some(entry) = self.check_intrinsic(constructor, &p.name, &text, p.span) else {
            return;
        };
        let parameters = type_parameters_of(&p.type_parameters);
        let (receiver_ty, property_ty) = self.with_type_parameters(parameters.clone(), |c| {
            c.check_annotation_names(&p.receiver);
            c.check_annotation_names(&p.ty);
            (c.lower_type(&p.receiver), c.lower_type(&p.ty))
        });
        let symbol = Symbol::function_with_defaults(
            p.name.clone(),
            Type::function(false, Vec::new(), property_ty),
            Vec::new(),
            Vec::new(),
            p.visibility,
            self.current_package.clone(),
            p.span,
        )
        .with_module(self.module_path.clone())
        .with_type_parameters(parameters);
        let key = (ReceiverKey::of(&receiver_ty), p.name.clone());
        self.note_receiver_name(&p.name);
        self.members.insert(
            key,
            Extension {
                mode: ReceiverMode::Shared,
                receiver: receiver_ty,
                module: self.module_path.clone(),
                symbol,
                builtin: Some(entry.builtin),
                property: true,
                context: None,
                is_operator: false,
            },
        );
    }

    /// Defines a top-level declaration in module scope. A declaration with the same name as an
    /// imported symbol shadows the import: lookups check module scope before the import layer.
    fn define_top_level(&mut self, symbol: Symbol) {
        if let Err(err) = self.env.define(symbol) {
            self.errors.push(err);
        }
    }

    /// Defines the top-level `val` `symbol`: the companion value of the file's struct or
    /// non-object class (without a `companion object`) of its name, if there is one (D4 of
    /// `ui-toolkit`, extended to classes for `Modifier`). A value named like an imported
    /// struct or class is `E4010`, since it would otherwise change what the imported name means.
    fn define_value(&mut self, symbol: Symbol) {
        let own_companion_type = self.env.resolves_at_module_level(&symbol.name)
            && self
                .env
                .lookup_type(&symbol.name)
                .is_some_and(|sym| match &sym.kind {
                    SymbolKind::Struct { .. } => true,
                    SymbolKind::Class { id, .. } => self.classes.get(id).is_some_and(|info| {
                        !info.is_interface()
                            && info.object.is_none()
                            && self.companion_of(id).is_none()
                    }),
                    _ => false,
                });
        if !own_companion_type
            && !matches!(
                self.env.lookup_import(&symbol.name, |sym| matches!(
                    sym.kind,
                    SymbolKind::Struct { .. } | SymbolKind::Class { .. }
                )),
                ImportLookup::None
            )
        {
            self.errors.push(TypeError::DuplicateSymbol {
                name: symbol.name.clone(),
                span: symbol.span,
            });
            // Defined all the same, so that its uses do not report the type as a value.
            self.define_top_level(symbol);
            return;
        }
        if own_companion_type {
            if let Err(err) = self.env.define_companion(symbol) {
                self.errors.push(err);
            }
        } else if let Err(err) = self.env.define(symbol) {
            self.errors.push(err);
        }
    }

    fn register_function_decl(&mut self, f: &FunctionDecl) {
        if f.is_operator {
            self.check_operator_declaration(f, None, false);
        }
        if f.is_intrinsic() {
            let text = crate::intrinsics::declaration_text(f);
            if let Some(entry) = self.check_intrinsic(None, &f.name, &text, f.span) {
                self.intrinsic_functions
                    .insert((self.module_path.clone(), f.name.clone()), entry.builtin);
            }
        } else if f.is_external() {
            self.check_external(f);
        }
        let sym = self.function_symbol(f);
        // A bare variant's constructor is no overload of a function (D1 of `overloads`).
        if self.variant_owners.contains_key(&f.name) || self.ambiguous_variants.contains(&f.name) {
            self.errors.push(TypeError::DuplicateSymbol {
                name: f.name.clone(),
                span: f.span,
            });
            return;
        }
        if let Err(err) = self.env.define_function(sym) {
            self.errors.push(err);
        }
    }

    /// Gives the file's own functions and extensions that share their name the parameter
    /// types their paths carry (D13 of `overloads`), then records each annotated or external
    /// function under its path. A function other files can see carries its signature when
    /// another such function shares its name (and, for an extension, its receiver type
    /// constructor and context); a private one when any other function does. So the symbol
    /// of an exported function depends on exported declarations alone, and an importer finds
    /// it from the ABI. A name declared once costs nothing here.
    fn assign_signatures(&mut self, source_file: &SourceFile) {
        let exported = |symbol: &Symbol| symbol.visibility() != Visibility::Private;
        for name in self.env.own_overload_names() {
            let visible = self
                .env
                .own_functions(&name)
                .filter(|s| exported(s))
                .count();
            let spans: Vec<Span> = self.env.own_functions(&name).map(|s| s.span).collect();
            for span in spans {
                if let Some(symbol) = self.env.own_function_mut(&name, span) {
                    let overloaded = !exported(symbol) || visible > 1;
                    symbol.set_signature(overloaded);
                }
            }
        }
        let keys: Vec<(ReceiverKey, String)> = self
            .own_extensions
            .keys()
            .filter(|key| self.overloaded_extensions.contains(*key))
            .cloned()
            .collect();
        for key in keys {
            let Some(extensions) = self.own_extensions.get_mut(&key) else {
                continue;
            };
            // Each context's extensions are a set of their own: linear in the extensions,
            // however many contexts the name has.
            for declared in extensions.contexts_mut() {
                let all = declared.len();
                let visible = declared
                    .iter()
                    .filter(|(_, extension)| exported(&extension.symbol))
                    .count();
                for (_, extension) in declared.iter_mut() {
                    let overloaded = all > 1 && (!exported(&extension.symbol) || visible > 1);
                    let before = extension.path(&key.1);
                    extension.symbol.set_signature(overloaded);
                    // A caller-tracking extension was recorded under its path when it was
                    // declared, before its name was known to be overloaded: it is recorded
                    // again under the path its calls name (the library's `first()` beside
                    // `first(predicate)`).
                    if overloaded
                        && self
                            .tracked_extension_spans
                            .contains(&extension.symbol.span)
                    {
                        self.track_caller.remove(&before);
                        self.track_caller.insert(extension.path(&key.1));
                    }
                }
            }
        }
        // An extension on a class of the file named like one of its member functions, which
        // is reached when no member accepts a call (D3 of
        // `class-constructors-and-overloads`), has a symbol apart from the member's.
        let beside_members: Vec<(ReceiverKey, String)> = self
            .own_extensions
            .keys()
            .filter(|(receiver, name)| match receiver {
                ReceiverKey::Nominal(id) => {
                    self.classes.get(id).is_some_and(|info| info.own)
                        && !self.member_functions(id, name).is_empty()
                }
                _ => false,
            })
            .cloned()
            .collect();
        for key in beside_members {
            if let Some(extensions) = self.own_extensions.get_mut(&key) {
                for declared in extensions.contexts_mut() {
                    for (_, extension) in declared.iter_mut() {
                        extension.symbol.set_signature(true);
                    }
                }
            }
            self.overloaded_extensions.insert(key);
        }
        for decl in &source_file.declarations {
            let Declaration::Function(f) = decl else {
                continue;
            };
            if f.receiver.is_some() {
                continue;
            }
            // A class's constructors are its name's one overload set (`classes`, "A Function
            // Named Like a Class of Its File"): a function of that name would share the
            // constructor's symbol, and the backend reads a function of a class's name in its
            // file as a constructor, owning its arguments.
            if self
                .classes
                .contains_key(&NominalId::new(self.module_path.as_str(), f.name.as_str()))
            {
                self.errors.push(TypeError::DuplicateSymbol {
                    name: f.name.clone(),
                    span: f.span,
                });
                continue;
            }
            // A function named like a struct of the file makes the name an overload set.
            if self.env.is_overloaded(&f.name) {
                self.check_constructor_overload(f);
            }
            let annotated = f.is_external()
                || f.drives_composition()
                || f.asserts()
                || f.is_true_for_null()
                || f.tracks_caller();
            if !annotated || f.is_intrinsic() {
                continue;
            }
            let path = self.own_function_path(f);
            if f.is_external() && !self.externals.contains(&path) {
                self.externals.push(path.clone());
            }
            if f.drives_composition() {
                self.drives_composition.insert(path.clone());
            }
            if f.asserts() || f.is_true_for_null() {
                self.register_fact_function(path.clone(), f.asserts(), f.is_true_for_null());
            }
            if f.tracks_caller() {
                self.track_caller.insert(path);
            }
        }
    }

    /// Reports `E4010` for the function `f` when it is named like a struct of the file and
    /// takes the types of the struct's fields: it would be the constructor's duplicate (D1 of
    /// `overloads`). Checked once every struct's fields are known.
    fn check_constructor_overload(&mut self, f: &FunctionDecl) {
        let Some(structure) = self.env.lookup_constructor(&f.name).cloned() else {
            return;
        };
        if !matches!(&structure.kind, SymbolKind::Struct { id, .. } if id.module == self.module_path)
        {
            return;
        }
        // The constructor's path is `<module>::<Struct>`, which names the generators of the
        // field defaults, so a function named like the struct always carries its parameter
        // types (D13 of `overloads`). An importer knows it from the exported struct, so the
        // function must be no more visible than the struct.
        if let Some(symbol) = self.env.own_function_mut(&f.name, f.span) {
            symbol.set_signature(true);
        }
        if f.visibility != Visibility::Private && structure.visibility() == Visibility::Private {
            self.errors.push(TypeError::MoreVisibleThanStruct {
                name: f.name.clone(),
                span: f.span,
            });
        }
        let Some(constructor) = self.constructor_signature(&structure) else {
            return;
        };
        let duplicate = self
            .env
            .own_functions(&f.name)
            .find(|symbol| symbol.span == f.span)
            .is_some_and(|symbol| symbol.same_parameter_types(&constructor));
        if duplicate {
            self.errors.push(TypeError::DuplicateOverload {
                declared: constructor.overload_text(),
                earlier: constructor.overload_text(),
                constructor: true,
                span: f.span,
            });
        }
    }

    /// The path of the file's own plain function `f`: with its parameter types when its name
    /// is overloaded (D13 of `overloads`).
    pub(super) fn own_function_path(&self, f: &FunctionDecl) -> DeclarationPath {
        let path = DeclarationPath::new(self.module_path.clone(), &f.name);
        // Only a name that binds a set has a function with a signature.
        if !self.env.is_overloaded(&f.name) {
            return path;
        }
        let signature = self
            .env
            .own_functions(&f.name)
            .find(|symbol| symbol.span == f.span)
            .and_then(Symbol::signature);
        path.with_signature(signature)
    }

    /// The symbol of function `f`: its signature, parameter names, defaults and visibility. An
    /// unannotated private expression body gets the error type as a provisional return type.
    pub(super) fn function_symbol(&mut self, f: &FunctionDecl) -> Symbol {
        self.check_type_parameter_names(&f.type_parameters);
        self.check_function_bounds(f);
        let type_parameters = self.function_type_parameters(f);
        let symbol =
            self.with_type_parameters(type_parameters.clone(), |c| c.function_signature_symbol(f));
        symbol.with_type_parameters(type_parameters)
    }

    /// [`Self::function_symbol`] with the function's type parameters in scope.
    fn function_signature_symbol(&mut self, f: &FunctionDecl) -> Symbol {
        for annot in f
            .params
            .iter()
            .map(|p| &p.ty)
            .chain(&f.return_type)
            .chain(f.context.as_ref().map(|c| &c.ty))
        {
            self.check_annotation_names(annot);
        }
        let context = f
            .context
            .as_ref()
            .map(|c| self.lower_type(&c.ty))
            .filter(|ty| ty != &Type::Error);
        let params: Vec<Type> = f.params.iter().map(|p| self.parameter_type(p)).collect();
        let param_names: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();
        let defaults = declared_default_inputs(f);

        // A block body, or a library declaration's missing one, returns `Unit` at every
        // visibility (D1 and D5 of `unit-return-inference`); only an expression body's type
        // comes from the body, which an exported function must declare instead.
        let ret = if let Some(annot) = &f.return_type {
            self.lower_type(annot)
        } else if matches!(f.body, Some(FunctionBody::Block(_)) | None) {
            Type::Unit
        } else if f.visibility != Visibility::Private && !self.member_registration {
            self.errors.push(TypeError::MissingReturnType {
                function_name: f.name.clone(),
                span: f.span,
            });
            Type::Error
        } else {
            self.unannotated_private_fns.push(f.name.clone());
            Type::Error
        };

        let vararg = f.params.iter().position(|p| p.is_vararg);
        let inline_parameters = crate::scope::inline_parameters_of(
            f.is_inline,
            &params,
            f.params.iter().map(|p| p.inline_modifier),
            vararg,
        );
        let fn_ty = Type::Fn {
            is_compose: f.is_compose,
            receiver: false,
            params,
            kinds: f.params.iter().map(|p| p.kind).collect(),
            ret: Box::new(ret),
        };

        Symbol::function_with_defaults(
            f.name.clone(),
            fn_ty,
            param_names,
            defaults,
            f.visibility,
            self.current_package.clone(),
            f.span,
        )
        .with_module(self.module_path.clone())
        .with_context(context)
        .with_vararg(vararg)
        .with_inline_parameters(inline_parameters)
    }

    /// The type of parameter `p` in its function's type and body: its written type, or the
    /// `List<E>` of a vararg's element type `E` (D2 of `vararg`).
    pub(super) fn parameter_type(&mut self, p: &prism_ast::Param) -> Type {
        let ty = self.lower_type(&p.ty);
        if p.is_vararg && ty != Type::Error {
            Type::list_of(ty)
        } else {
            ty
        }
    }

    // Also operators (`operator` declarations) and ownership (receiver modes, hooks).
    /// Registers the extension function `f` in the file's extension table (D7 of
    /// `extension-methods`). Its receiver type follows the rules of annotations. Two extensions
    /// with the same receiver, name and context (D8 of `receiver-lambdas`), an extension named
    /// like a field of its receiver struct,
    /// an extension named `clone` on a `Clone` type, and one named like a built-in member
    /// (`toString` on `Int`, `Double`, `Bool` or `Char`, `length` on `String`) are rejected with
    /// `E4010`: all but the first could never be called, because members take precedence.
    /// `property` says that `f` is the getter of an extension property, read without
    /// parentheses (D6 of `core-library-in-prism`), which shares the table, and so the checks,
    /// of extension functions.
    fn register_extension_decl(&mut self, f: &FunctionDecl, property: bool) {
        // An extension on a class receives the object (D5 of `classes`).
        let written = f;
        let on_class = self.class_receiver_declaration(f);
        let f = on_class.as_ref().unwrap_or(f);
        let receiver = f.receiver.as_ref().expect("an extension has a receiver");
        if f.is_external() {
            self.check_external(f);
        }
        let receiver_ty = self.with_type_parameters(self.function_type_parameters(f), |c| {
            c.check_annotation_names(&receiver.ty);
            c.lower_type(&receiver.ty)
        });
        let symbol = self.function_symbol(f);
        if receiver_ty == Type::Error {
            return;
        }
        if let Type::Class { id, .. } = &receiver_ty {
            if !self.check_class_extension(written, id) {
                return;
            }
        }
        // An operator declaration of the wrong shape is reported once, and not registered.
        if f.is_operator && !self.check_operator_declaration(f, Some(&receiver_ty), false) {
            return;
        }
        // The file's own type's `equals` operator is part of its definition (D6 of
        // `operator-conventions`).
        if f.is_operator && f.name == "equals" {
            if let Some(id) = receiver_ty.nominal_id() {
                self.types.insert_equality_operator(id.clone());
            }
        }
        let key = (
            ReceiverKey::of(&receiver_ty),
            operator_declarations::extension_name(&f.name, receiver.mode, f.is_operator),
        );
        // Only a field visible in this file takes precedence, so only it makes the extension
        // uncallable (D5 of `field-visibility`).
        let field_clash = match &receiver_ty {
            Type::Struct { id, .. } => self.visible_field_index(id, &f.name).map(|index| {
                if self.field_is_marked(id, index) {
                    " in this file"
                } else {
                    ""
                }
            }),
            _ => None,
        };
        // A read of a variant's name on an enum value names the variant, so a property of that
        // name could never be read (a call is not a variant, so a function may share it).
        let variant_clash = property
            && match &receiver_ty {
                Type::Enum { id, .. } => self.variant_index(id, &f.name).is_some(),
                _ => false,
            };
        // An intrinsic member of the library always takes precedence (D7 of
        // `standard-library`).
        // A member of a class another file declares takes precedence too, silently: the
        // extension is accepted and never chosen for a class value, as in Kotlin (D9 of
        // `classes`).
        let member_clash = match &receiver_ty {
            Type::Class { .. } => None,
            // An interface's member functions are a level before its extensions, as a
            // class's are (D3 of `class-constructors-and-overloads`): only one of the
            // extension's parameter types, in the interface's own file, hides it.
            Type::Interface { id, .. } if !self.member_functions(id, &f.name).is_empty() => {
                let own = self.classes.get(id).is_some_and(|info| info.own);
                let parameters: Vec<Type> =
                    f.params.iter().map(|p| self.parameter_type(p)).collect();
                let hidden = own
                    && self
                        .member_functions(id, &f.name)
                        .iter()
                        .any(|(owner, key)| {
                            self.member_function_with_key(owner, key)
                                .is_some_and(|function| {
                                    function.parameters.parameters == parameters
                                })
                        });
                hidden
                    .then(|| self.member(&receiver_ty, &f.name).map(|m| m.module.clone()))
                    .flatten()
            }
            _ => self.member(&receiver_ty, &f.name).map(|m| m.module.clone()),
        };
        let context = symbol.context().cloned();
        let extension = Extension {
            mode: receiver.mode,
            receiver: receiver_ty.clone(),
            module: self.module_path.clone(),
            symbol,
            builtin: None,
            property,
            context: context.clone(),
            is_operator: f.is_operator,
        };
        let module = self.module_path.clone();
        let duplicate = self
            .own_extensions
            .get(&key)
            .and_then(|extensions| extensions.duplicate(&module, &extension))
            .map(|earlier| (earlier.property, earlier.symbol.overload_text()));
        if let Some((earlier_property, earlier)) = duplicate {
            // Extensions are keyed by the receiver's type constructor (D10 of `generics`), so
            // `Box<Int>.size` and `Box<T>.size` are one name.
            let constructor = match &key.0 {
                ReceiverKey::Nominal(id) => id.name.clone(),
                ReceiverKey::Other(ty) => ty.to_string(),
            };
            let context = context.map_or(String::new(), |c| format!(" with the context '{}'", c));
            // Two functions of equal parameter types show both (D1 of `overloads`); a
            // property has no parameter to differ by.
            let has_parameters = !f.params.is_empty();
            self.errors
                .push(if property || earlier_property || !has_parameters {
                    TypeError::DuplicateSymbol {
                        name: format!("{}.{}{}", constructor, f.name, context),
                        span: f.span,
                    }
                } else {
                    TypeError::DuplicateOverload {
                        declared: format!(
                            "{}.{}{}",
                            constructor,
                            extension.symbol.overload_text(),
                            context
                        ),
                        earlier: format!("{}.{}", constructor, earlier),
                        constructor: false,
                        span: f.span,
                    }
                });
            return;
        }
        let symbol = extension.symbol.clone();
        let (what, used) = if property {
            ("extension property", "read")
        } else {
            ("extension", "called")
        };
        if let Some(where_visible) = field_clash {
            self.errors.push(TypeError::UncallableExtension {
                message: format!(
                    "{} '{}.{}' can never be {}: the field '{}' of '{}' always takes precedence{}",
                    what, receiver_ty, f.name, used, f.name, receiver_ty, where_visible
                ),
                span: f.span,
            });
        } else if variant_clash {
            self.errors.push(TypeError::UncallableExtension {
                message: format!(
                    "extension property '{}.{}' can never be read: the variant '{}' of '{}' always takes precedence",
                    receiver_ty, f.name, f.name, receiver_ty
                ),
                span: f.span,
            });
        } else if f.name == "drop"
            && !f.is_operator
            && receiver_ty
                .nominal_id()
                .is_some_and(|id| self.types.has_drop_hook(id))
        {
            self.errors.push(TypeError::UncallableExtension {
                message: format!(
                    "extension '{}.drop' can never be called: the drop hook of '{}' always takes precedence, and a drop hook is never called by name",
                    receiver_ty, receiver_ty
                ),
                span: f.span,
            });
        } else if f.name == "clone" && !f.is_operator && self.is_clone(&receiver_ty) {
            self.errors.push(TypeError::UncallableExtension {
                message: format!(
                    "extension '{}.clone' can never be called: '{}' is 'Clone', and the built-in 'clone()' always takes precedence",
                    receiver_ty, receiver_ty
                ),
                span: f.span,
            });
        } else if let Some(module) = member_clash {
            self.errors.push(TypeError::UncallableExtension {
                message: format!(
                    "{} '{}.{}' can never be {}: the member '{}' of '{}' that '/{}' declares always takes precedence",
                    what, receiver_ty, f.name, used, f.name, receiver_ty, module
                ),
                span: f.span,
            });
        } else if f.is_operator && operator_declarations::Hook::named(&f.name).is_none() {
            if let SymbolKind::Function {
                fn_type: Type::Fn { params, .. },
                ..
            } = &symbol.kind
            {
                let params = params.clone();
                self.check_builtin_operator_clash(f, &receiver_ty, &params);
            }
        }
        if let SymbolKind::Function { fn_type, .. } = &symbol.kind {
            let fn_type = fn_type.clone();
            self.check_accessor_pair(f, &key, &extension.context, &fn_type);
        }
        // The library's annotated extensions are not overloaded: their paths carry no
        // signature, so they are recorded here (the bundled library's own overloads come
        // with `stdlib-core`).
        if f.drives_composition() {
            self.drives_composition.insert(extension.path(&f.name));
        }
        if f.asserts() || f.is_true_for_null() {
            let path = extension.path(&f.name);
            self.register_fact_function(path, f.asserts(), f.is_true_for_null());
        }
        if f.tracks_caller() {
            self.track_caller.insert(extension.path(&f.name));
            self.tracked_extension_spans.insert(extension.symbol.span);
        }
        // A getter of a property annotated `@ObservableRead` (D13 of `library-state`).
        if prism_ast::has_annotation(&f.annotations, prism_ast::OBSERVABLE_READ_ANNOTATION) {
            self.observable_read.insert(extension.path(&f.name));
        }
        let first_of_layer = !self.own_extensions.contains_key(&key);
        self.note_extension(&key, first_of_layer);
        self.own_extensions
            .entry(key)
            .or_default()
            .insert(&module, extension);
    }
}

/// How many structs and enums deep [`TypeChecker::check_finite_sizes`] expands a type: only a
/// generic type growing its own arguments (`struct W<T> { val w: W<Pair<T, T>>? }`) gets there.
const MAXIMUM_EXPANSION_DEPTH: usize = 64;

/// The largest type, in nodes, [`TypeChecker::check_finite_sizes`] expands: a type growing its
/// own arguments can double at each step, so the depth alone does not bound the work.
const MAXIMUM_EXPANDED_TYPE_SIZE: usize = 256;

/// The number of nodes of `ty`.
fn type_size(ty: &Type) -> usize {
    1 + match ty {
        Type::Reference { inner, .. }
        | Type::Nullable(inner)
        | Type::Heap(inner)
        | Type::Rc(inner) => type_size(inner),
        Type::Struct { arguments, .. } | Type::Enum { arguments, .. } => {
            arguments.iter().map(type_size).sum()
        }
        Type::Fn { params, ret, .. } => {
            params.iter().map(type_size).sum::<usize>() + type_size(ret)
        }
        _ => 0,
    }
}

impl TypeChecker {
    /// The type parameters of the function `f` (D4 and D6 of `generic-classes`): each bounded
    /// by its marker or by its lowered type bound, which may mention the function's parameters
    /// (`T : Comparable<T>`), and a word when it has a type bound or when the signature gives it
    /// to a class or interface (`fun <T> wrap(x: T): Box<T>`). An invalid bound is dropped;
    /// [`Self::check_function_bounds`] reports it.
    pub(super) fn function_type_parameters(&self, f: &FunctionDecl) -> Vec<TypeParameter> {
        let mut parameters = type_parameters_of(&f.type_parameters);
        if parameters.is_empty() {
            return parameters;
        }
        for (parameter, written) in parameters.iter_mut().zip(&f.type_parameters) {
            parameter.is_word = written.upper_bound.is_some();
        }
        let written: Vec<&prism_ast::types::Type> = f
            .params
            .iter()
            .map(|parameter| &parameter.ty)
            .chain(f.receiver.iter().map(|receiver| &receiver.ty))
            .chain(f.return_type.iter())
            .collect();
        for parameter in &mut parameters {
            parameter.is_word = parameter.is_word
                || written
                    .iter()
                    .any(|ty| self.gives_to_object(ty, &parameter.name))
                // A vararg's elements are a `List`'s (D12 of `kotlin-collections`).
                || f.params.iter().any(|param| {
                    param.is_vararg
                        && matches!(
                            &(match &param.ty.kind {
                                prism_ast::types::TypeKind::Nullable(inner) => inner.as_ref(),
                                _ => &param.ty,
                            })
                            .kind,
                            prism_ast::types::TypeKind::Named { name, type_args }
                                if *name == parameter.name && type_args.is_empty()
                        )
                });
        }
        if f.type_parameters
            .iter()
            .any(|parameter| parameter.upper_bound.is_some())
        {
            let unbounded = parameters.clone();
            let bounds: Vec<Option<Type>> = f
                .type_parameters
                .iter()
                .map(|written| {
                    written.upper_bound.as_ref().map(|bound| {
                        // `lower_type` reads the scope only, so a clone of the checker's
                        // scope is not needed: the bound is lowered with the unbounded
                        // parameters in scope.
                        self.lower_type_with_parameters(bound, &unbounded)
                    })
                })
                .collect();
            for (parameter, bound) in parameters.iter_mut().zip(bounds) {
                let Some(bound) = bound else {
                    continue;
                };
                let payload = match &bound {
                    Type::Nullable(inner) => inner.as_ref(),
                    other => other,
                };
                if matches!(
                    payload,
                    Type::Class { .. } | Type::Interface { .. } | Type::Any
                ) {
                    parameter.upper_bound = Some(Box::new(bound));
                    parameter.is_word = true;
                }
            }
        }
        parameters
    }

    /// Reports a type bound of `f`'s type parameters that is not a class, an interface, `Any`
    /// or `Any?` (`E4044`), and the names its bounds write.
    pub(super) fn check_function_bounds(&mut self, f: &FunctionDecl) {
        let mut unbounded = type_parameters_of(&f.type_parameters);
        // A parameter bounded by a type is a word, also inside the bounds (`T : Comparable<T>`).
        for (parameter, written) in unbounded.iter_mut().zip(&f.type_parameters) {
            parameter.is_word = written.upper_bound.is_some();
        }
        for written in &f.type_parameters {
            let Some(bound) = &written.upper_bound else {
                continue;
            };
            let outer = std::mem::replace(&mut self.type_parameter_scope, unbounded.clone());
            self.check_annotation_names(bound);
            let lowered = self.lower_type(bound);
            self.type_parameter_scope = outer;
            self.is_valid_bound(&lowered, bound.span);
        }
    }

    /// The type parameters of the struct `s`, each a word when a field's type gives it to a
    /// class or an interface, directly or through another generic struct (D4 of
    /// `generic-classes`).
    pub(super) fn struct_type_parameters(&self, s: &prism_ast::StructDecl) -> Vec<TypeParameter> {
        let mut parameters = type_parameters_of(&s.type_parameters);
        for parameter in &mut parameters {
            parameter.is_word = s
                .fields
                .iter()
                .any(|field| self.gives_to_object(&field.ty, &parameter.name));
        }
        parameters
    }

    /// Whether the written type `ty` gives the type parameter `name` to a class or an
    /// interface: as one of its type arguments, bare or nullable, at any depth, or as the
    /// argument of a generic struct's parameter that is a word.
    fn gives_to_object(&self, ty: &prism_ast::types::Type, name: &str) -> bool {
        use prism_ast::types::TypeKind;
        let bare = |argument: &prism_ast::types::Type| {
            let argument = match &argument.kind {
                TypeKind::Nullable(inner) => inner.as_ref(),
                _ => argument,
            };
            matches!(&argument.kind, TypeKind::Named { name: written, type_args } if written == name && type_args.is_empty())
        };
        match &ty.kind {
            TypeKind::Named {
                name: written,
                type_args,
            } => {
                let named = self
                    .class_type_named(written)
                    .map(|id| self.object_type(&id))
                    .or_else(|| self.env.lookup_type(written).map(|symbol| symbol.ty()));
                if !type_args.is_empty()
                    && matches!(named, Some(Type::Class { .. } | Type::Interface { .. }))
                    && type_args.iter().any(bare)
                {
                    return true;
                }
                if let Some(Type::Struct { id, .. }) = &named {
                    let parameters = self.types.parameters(id);
                    if type_args
                        .iter()
                        .zip(parameters)
                        .any(|(argument, parameter)| parameter.is_word && bare(argument))
                    {
                        return true;
                    }
                }
                type_args
                    .iter()
                    .any(|argument| self.gives_to_object(argument, name))
            }
            TypeKind::Nullable(inner) | TypeKind::Reference { inner, .. } => {
                self.gives_to_object(inner, name)
            }
            TypeKind::Function {
                receiver,
                params,
                return_type,
                ..
            } => {
                receiver
                    .iter()
                    .any(|receiver| self.gives_to_object(&receiver.ty, name))
                    || params.iter().any(|param| self.gives_to_object(param, name))
                    || self.gives_to_object(return_type, name)
            }
            TypeKind::Unit | TypeKind::Star => false,
        }
    }
}

/// The semantic type parameters of a declaration's written ones, by position.
pub(super) fn type_parameters_of(parameters: &[prism_ast::TypeParameter]) -> Vec<TypeParameter> {
    parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| TypeParameter {
            index: index as u32,
            name: parameter.name.clone(),
            bound: parameter.bound,
            variance: parameter.variance,
            ..Default::default()
        })
        .collect()
}

/// The type parameters of a declaration as types, the arguments of its own generic type
/// (`Box<T>` inside `struct Box<T>`).
pub(super) fn parameter_types(parameters: &[TypeParameter]) -> Vec<Type> {
    parameters.iter().map(TypeParameter::as_type).collect()
}

/// For each parameter of `f`, what its default value reads of its generator's inputs, or
/// `None` without a default: the same answer as the ABI's (D26 of `ui-toolkit`), so that a
/// caller and the generator agree on what is passed.
pub(super) fn declared_default_inputs(f: &FunctionDecl) -> Vec<Option<prism_ast::DefaultInputs>> {
    let names: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();
    let context = f.context.as_ref().map(|c| c.name.as_str());
    f.params
        .iter()
        .enumerate()
        .map(|(index, p)| {
            p.default_value.as_ref().map(|default| {
                prism_ast::default_inputs(default, context, f.receiver.is_some(), &names[..index])
            })
        })
        .collect()
}
