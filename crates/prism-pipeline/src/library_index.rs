//! The library index behind the import help of unresolved names (D8 of `explicit-library`):
//! which library modules declare each public name, built from the library's own sources on the
//! first diagnostic that needs it, so a program without such a diagnostic never builds it.

use prism_ast::{Declaration, Span, Type as AstType, TypeKind, Visibility};
use prism_library::Library;
use prism_typechecker::{Type, TypeError};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

/// The receiver of a library extension, as the index matches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReceiverName {
    /// A type constructor named this (`List`, `Int`, `RecomposeScope`).
    Named(String),
    /// A type parameter of the extension: any receiver.
    Any,
}

/// The public declarations of every library module, by name.
#[derive(Debug, Default)]
pub(crate) struct LibraryIndex {
    /// Functions without a receiver, top-level values, structs and enums: the module paths
    /// (`prism/core`) declaring each name.
    names: HashMap<String, Vec<String>>,
    /// Structs and enums, intrinsic structs included: the module paths declaring each name, for
    /// an annotation naming a type (D15).
    types: HashMap<String, Vec<String>>,
    /// Extension functions and properties: each declaring module with its receiver.
    extensions: HashMap<String, Vec<(ReceiverName, String)>>,
}

impl LibraryIndex {
    /// The index of `library`: built once per process for the bundled library, afresh for a
    /// library with injected test modules.
    pub(crate) fn of(library: &Library) -> Arc<LibraryIndex> {
        static BUNDLED: OnceLock<Arc<LibraryIndex>> = OnceLock::new();
        if library.is_bundled() {
            Arc::clone(BUNDLED.get_or_init(|| Arc::new(Self::build(Library::bundled()))))
        } else {
            Arc::new(Self::build(library))
        }
    }

    /// Parses every module of `library` and walks its public top-level declarations. A module
    /// that does not parse adds nothing (its own error is reported where it is imported).
    fn build(library: &Library) -> LibraryIndex {
        let mut index = LibraryIndex::default();
        for module in library.modules() {
            let Ok(file) = prism_parser::parse_source(&module.source) else {
                continue;
            };
            for declaration in &file.declarations {
                if declaration.visibility() != Visibility::Public {
                    continue;
                }
                match declaration {
                    Declaration::Function(function) => match &function.receiver {
                        Some(receiver) => {
                            let parameters: Vec<&str> = function
                                .type_parameters
                                .iter()
                                .map(|parameter| parameter.name.as_str())
                                .collect();
                            index.add_extension(
                                &function.name,
                                receiver_name(&receiver.ty, &parameters),
                                &module.path,
                            )
                        }
                        None => index.add_name(&function.name, &module.path),
                    },
                    Declaration::ExtensionProperty(property) => {
                        let parameters: Vec<&str> = property
                            .type_parameters
                            .iter()
                            .map(|parameter| parameter.name.as_str())
                            .collect();
                        index.add_extension(
                            &property.name,
                            receiver_name(&property.receiver, &parameters),
                            &module.path,
                        )
                    }
                    Declaration::Struct(structure) => {
                        index.add_name(&structure.name, &module.path);
                        index.add_type(&structure.name, &module.path);
                    }
                    Declaration::Enum(enumeration) => {
                        index.add_name(&enumeration.name, &module.path);
                        index.add_type(&enumeration.name, &module.path);
                    }
                    // A class is named as a type and called as its constructor.
                    Declaration::Class(class) => {
                        index.add_name(&class.name, &module.path);
                        index.add_type(&class.name, &module.path);
                    }
                    Declaration::Var(value) => index.add_name(&value.name, &module.path),
                }
            }
        }
        index
    }

    fn add_name(&mut self, name: &str, module: &str) {
        let modules = self.names.entry(name.to_string()).or_default();
        if !modules.iter().any(|known| known == module) {
            modules.push(module.to_string());
        }
    }

    fn add_type(&mut self, name: &str, module: &str) {
        let modules = self.types.entry(name.to_string()).or_default();
        if !modules.iter().any(|known| known == module) {
            modules.push(module.to_string());
        }
    }

    fn add_extension(&mut self, name: &str, receiver: ReceiverName, module: &str) {
        let entries = self.extensions.entry(name.to_string()).or_default();
        let entry = (receiver, module.to_string());
        if !entries.contains(&entry) {
            entries.push(entry);
        }
    }

    /// The modules declaring a function, value, struct or enum named `name`.
    pub(crate) fn modules_declaring(&self, name: &str) -> Vec<String> {
        self.names.get(name).cloned().unwrap_or_default()
    }

    /// The modules declaring a struct or enum named `name`.
    pub(crate) fn modules_declaring_type(&self, name: &str) -> Vec<String> {
        self.types.get(name).cloned().unwrap_or_default()
    }

    /// The modules declaring an extension `name` that a receiver whose type constructor is
    /// named `receiver` (`None` for a receiver without one, such as a function type) can call.
    pub(crate) fn modules_extending(&self, receiver: Option<&str>, name: &str) -> Vec<String> {
        let mut modules: Vec<String> = Vec::new();
        for (entry, module) in self.extensions.get(name).into_iter().flatten() {
            let matches = match entry {
                ReceiverName::Any => true,
                ReceiverName::Named(named) => {
                    Some(named.as_str()) == receiver
                        || receiver.is_some_and(|receiver| {
                            collection_supertypes(receiver).contains(&named.as_str())
                        })
                }
            };
            if matches && !modules.contains(module) {
                modules.push(module.clone());
            }
        }
        modules
    }
}

/// The library's collection interfaces a value of the library type `name` also is, whose
/// extensions it calls (`Iterable<T>.map` on a `List<Int>`, D8 of `kotlin-collections`).
fn collection_supertypes(name: &str) -> &'static [&'static str] {
    match name {
        "List" | "Set" => &["Collection", "Iterable"],
        "MutableList" | "ArrayList" => &[
            "List",
            "MutableCollection",
            "Collection",
            "MutableIterable",
            "Iterable",
        ],
        "MutableSet" | "HashSet" | "LinkedHashSet" => &[
            "Set",
            "MutableCollection",
            "Collection",
            "MutableIterable",
            "Iterable",
        ],
        "Collection" | "MutableIterable" => &["Iterable"],
        "MutableCollection" => &["Collection", "MutableIterable", "Iterable"],
        "MutableMap" | "HashMap" | "LinkedHashMap" => &["Map"],
        "MutableState" => &["State"],
        "SnapshotMutableState" => &["MutableState", "State"],
        _ => &[],
    }
}

/// The name an extension's receiver type matches by: its type constructor after references
/// and `Heap`, or any receiver for a type parameter of the extension.
fn receiver_name(ty: &AstType, type_parameters: &[&str]) -> ReceiverName {
    match &ty.kind {
        TypeKind::Reference { inner, .. } => receiver_name(inner, type_parameters),
        TypeKind::Named { name, type_args } if name == "Heap" && type_args.len() == 1 => {
            receiver_name(&type_args[0], type_parameters)
        }
        TypeKind::Named { name, .. } if type_parameters.contains(&name.as_str()) => {
            ReceiverName::Any
        }
        TypeKind::Named { name, .. } => {
            ReceiverName::Named(prism_ast::canonical_type_name(name).to_string())
        }
        TypeKind::Nullable(_) => ReceiverName::Named("?".to_string()),
        TypeKind::Unit => ReceiverName::Named("Unit".to_string()),
        TypeKind::Function { .. } => ReceiverName::Named("->".to_string()),
        TypeKind::Star => ReceiverName::Any,
    }
}

/// The name of the type constructor of `ty` after references and `Heap`, as a library
/// extension's receiver names it; an opaque type by its written name. A struct or enum of the
/// workspace has none: a library extension never extends it, even one named like a library
/// type (a file's own `struct Composition`).
fn type_constructor_name(ty: &Type) -> Option<String> {
    match ty {
        Type::Reference { inner, .. } | Type::Heap(inner) | Type::Rc(inner) => {
            type_constructor_name(inner)
        }
        Type::Byte => Some("Byte".to_string()),
        Type::Short => Some("Short".to_string()),
        Type::Int => Some("Int".to_string()),
        Type::Long => Some("Long".to_string()),
        Type::Float => Some("Float".to_string()),
        Type::Double => Some("Double".to_string()),
        Type::Bool => Some("Boolean".to_string()),
        Type::Char => Some("Char".to_string()),
        Type::String => Some("String".to_string()),
        Type::Unit => Some("Unit".to_string()),
        Type::Nothing => Some("Nothing".to_string()),
        Type::Class { id, .. } | Type::Interface { id, .. } if is_library_module(&id.module) => {
            Some(id.name.clone())
        }
        Type::Any => Some("Any".to_string()),
        Type::Struct { id, .. } | Type::Enum { id, .. } if is_library_module(&id.module) => {
            Some(id.name.clone())
        }
        Type::Opaque(name) => Some(name.split('<').next().unwrap_or(name).to_string()),
        _ => None,
    }
}

/// Reports `E4001` for each annotation of `unknown` (the checker's opaque type names) naming a
/// type that a library module declares publicly: a library type named without its import,
/// which would otherwise be an opaque type that only a later use could reveal (D15). The
/// `E4006` of a member of such an opaque value goes, being the same mistake. Builds the index
/// only when the file names an unknown type.
pub(crate) fn reject_unimported_library_types(
    library: &Library,
    unknown: &[(String, Span)],
    errors: &mut Vec<TypeError>,
) {
    if unknown.is_empty() {
        return;
    }
    let index = LibraryIndex::of(library);
    let mut rejected: HashSet<&str> = HashSet::new();
    let mut reported: HashSet<Span> = HashSet::new();
    for (name, span) in unknown {
        if index.modules_declaring_type(name).is_empty() || !reported.insert(*span) {
            continue;
        }
        errors.push(TypeError::UnresolvedTypeName {
            name: name.clone(),
            span: *span,
            import_suggestions: Vec::new(),
        });
        rejected.insert(name);
    }
    if rejected.is_empty() {
        return;
    }
    errors.retain(|error| match error {
        TypeError::UnknownField { target_type, .. } => {
            !opaque_name(target_type).is_some_and(|name| rejected.contains(name))
        }
        TypeError::NotAThrowable { found, .. } => {
            !opaque_name(found).is_some_and(|name| rejected.contains(name))
        }
        _ => true,
    });
    errors.sort_by_key(|error| {
        let span = error.span();
        (span.line, span.column)
    });
}

/// The name of the opaque type `ty` is, after references, boxes and nullables.
fn opaque_name(ty: &Type) -> Option<&str> {
    match ty {
        Type::Reference { inner, .. }
        | Type::Heap(inner)
        | Type::Rc(inner)
        | Type::Nullable(inner) => opaque_name(inner),
        Type::Opaque(name) => Some(name.as_str()),
        _ => None,
    }
}

/// Whether `module` is a library module (`prism/compose/runtime`): a workspace file may not
/// declare a package below `prism` (`E1008`), and a workspace's root file `prism.prism` is the
/// module `prism`, not below it.
fn is_library_module(module: &str) -> bool {
    module.starts_with("prism/")
}

/// Fills the import suggestions of the unresolved names and types (`E4001`) and members
/// (`E4006`) of `errors` that a library module declares publicly, building the index of
/// `library` only when one of them is present. A module the file already imports never declares such a name, or it
/// would have resolved.
pub(crate) fn suggest_library_imports(library: &Library, errors: &mut [TypeError]) {
    let needs_index = errors.iter().any(|error| {
        matches!(
            error,
            TypeError::UnresolvedSymbol { .. }
                | TypeError::UnresolvedTypeName { .. }
                | TypeError::UnknownField { .. }
                | TypeError::MissingOperatorFunction { .. }
        )
    });
    if !needs_index {
        return;
    }
    let index = LibraryIndex::of(library);
    for error in errors.iter_mut() {
        match error {
            TypeError::UnresolvedSymbol {
                name,
                import_suggestions,
                receiver,
                ..
            } => {
                *import_suggestions = index.modules_declaring(name);
                // A bare name may call an extension of the implicit receiver.
                if let Some(receiver) = receiver.as_ref().and_then(type_constructor_name) {
                    for module in index.modules_extending(Some(&receiver), name) {
                        if !import_suggestions.contains(&module) {
                            import_suggestions.push(module);
                        }
                    }
                }
            }
            TypeError::UnresolvedTypeName {
                name,
                import_suggestions,
                ..
            } => {
                *import_suggestions = index.modules_declaring_type(name);
            }
            TypeError::UnknownField {
                target_type,
                field_name,
                import_suggestions,
                ..
            } => {
                let receiver = type_constructor_name(target_type);
                *import_suggestions = index.modules_extending(receiver.as_deref(), field_name);
                // `a to b` and `r.use { ... }` call the functions `to` and `use` when the
                // receiver has no member/extension of that name (`/prism/core/pair`,
                // `/prism/core/preconditions`, until bare type parameters can be receivers).
                if field_name == "to" || field_name == "use" {
                    for module in index.modules_declaring(field_name) {
                        if !import_suggestions.contains(&module) {
                            import_suggestions.push(module);
                        }
                    }
                }
            }
            // An operator function a library module declares (D3 of `operator-conventions`).
            TypeError::MissingOperatorFunction {
                receiver,
                function,
                import_suggestions,
                ..
            } => {
                let receiver = type_constructor_name(receiver);
                *import_suggestions = index.modules_extending(receiver.as_deref(), function);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_index_holds_the_public_declarations_of_each_module() {
        let index = LibraryIndex::of(Library::bundled());
        assert_eq!(index.modules_declaring("println"), vec!["prism/core"]);
        assert_eq!(
            index.modules_extending(Some("List"), "sumOf"),
            vec!["prism/collections/sum_of"]
        );
        assert!(index.modules_extending(Some("Int"), "sumOf").is_empty());
        assert_eq!(
            index.modules_extending(Some("Int"), "dp"),
            vec!["prism/compose/ui/dp"]
        );
        assert_eq!(
            index.modules_declaring("Column"),
            vec!["prism/compose/layout/column"]
        );
        assert!(index.modules_declaring("printn").is_empty());
        // Private and `package` declarations are not suggested.
        assert!(index.modules_declaring("NodeId").is_empty());
        assert!(index.modules_declaring("LeafNode").is_empty());
    }

    /// An unresolved name that two library modules declare gets one suggestion per module, in
    /// the library's order (a library with an injected test module, which never shares the
    /// bundled library's index).
    #[test]
    fn a_name_two_modules_declare_suggests_both() {
        let library = Library::with_modules(vec![(
            "prism/test".to_string(),
            "package prism\n\npublic fun println(n: Int): Unit {}\n".to_string(),
        )]);
        assert!(!library.is_bundled());
        let mut errors = vec![TypeError::UnresolvedSymbol {
            name: "println".to_string(),
            span: prism_ast::Span::dummy(),
            import_suggestions: Vec::new(),
            receiver: None,
        }];
        suggest_library_imports(&library, &mut errors);
        let TypeError::UnresolvedSymbol {
            import_suggestions, ..
        } = &errors[0]
        else {
            unreachable!()
        };
        assert_eq!(import_suggestions, &["prism/core", "prism/test"]);
    }

    /// A missing operator function a library module declares suggests its import, as a member
    /// does (D3 of `operator-conventions`).
    #[test]
    fn a_missing_operator_function_suggests_its_module() {
        let library = Library::with_modules(vec![(
            "prism/test".to_string(),
            "package prism\n\npublic struct Vec2 : Copy { val x: Int }\n\npublic operator fun Vec2.plus(other: Vec2): Vec2 = other\n".to_string(),
        )]);
        let mut errors = vec![TypeError::MissingOperatorFunction {
            message: "operator '+' cannot be applied to 'Vec2' and 'Vec2'".to_string(),
            receiver: Type::plain_struct(prism_typed_tree::NominalId::new("prism/test", "Vec2")),
            function: "plus".to_string(),
            help: None,
            span: prism_ast::Span::dummy(),
            import_suggestions: Vec::new(),
        }];
        suggest_library_imports(&library, &mut errors);
        let TypeError::MissingOperatorFunction {
            import_suggestions, ..
        } = &errors[0]
        else {
            unreachable!()
        };
        assert_eq!(import_suggestions, &["prism/test"]);
    }

    #[test]
    fn suggestions_fill_unresolved_names_and_members_only() {
        let span = prism_ast::Span::dummy();
        let mut errors = vec![
            TypeError::UnresolvedSymbol {
                name: "println".to_string(),
                span,
                import_suggestions: Vec::new(),
                receiver: None,
            },
            TypeError::UnresolvedSymbol {
                name: "printn".to_string(),
                span,
                import_suggestions: Vec::new(),
                receiver: None,
            },
            TypeError::UnknownField {
                target_type: Type::Reference {
                    mutable: false,
                    inner: Box::new(Type::list_of(Type::Int)),
                },
                field_name: "sumOf".to_string(),
                span,
                help: None,
                import_suggestions: Vec::new(),
            },
            TypeError::UnknownField {
                target_type: Type::Int,
                field_name: "sumOf".to_string(),
                span,
                help: None,
                import_suggestions: Vec::new(),
            },
            TypeError::UnknownField {
                target_type: Type::Opaque("RecomposeScope".to_string()),
                field_name: "invalidate".to_string(),
                span,
                help: None,
                import_suggestions: Vec::new(),
            },
        ];
        suggest_library_imports(Library::bundled(), &mut errors);
        let suggestions: Vec<Vec<String>> = errors
            .iter()
            .map(|error| match error {
                TypeError::UnresolvedSymbol {
                    import_suggestions, ..
                }
                | TypeError::UnknownField {
                    import_suggestions, ..
                } => import_suggestions.clone(),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(
            suggestions,
            vec![
                vec!["prism/core".to_string()],
                vec![],
                vec!["prism/collections/sum_of".to_string()],
                vec![],
                vec!["prism/compose/runtime/recompose_scope".to_string()],
            ]
        );
    }

    /// Types are indexed apart from functions: `Composition` is a struct of the compose runtime,
    /// `Column` a function of the layout module and no type.
    #[test]
    fn the_index_holds_the_public_types_of_each_module() {
        let index = LibraryIndex::of(Library::bundled());
        assert_eq!(
            index.modules_declaring_type("Composition"),
            vec!["prism/compose/runtime/composition"]
        );
        assert_eq!(
            index.modules_declaring_type("Modifier"),
            vec!["prism/compose/ui/modifier"]
        );
        assert!(index.modules_declaring_type("Column").is_empty());
        assert!(index.modules_declaring_type("Missing").is_empty());
        assert_eq!(
            index.modules_declaring_type("Closeable"),
            vec!["prism/core/preconditions"]
        );
        assert_eq!(
            index.modules_declaring_type("KProperty"),
            vec!["prism/core/k_property"]
        );
        assert_eq!(
            index.modules_declaring_type("Lazy"),
            vec!["prism/core/lazy"]
        );
        assert_eq!(index.modules_declaring("lazy"), vec!["prism/core/lazy"]);
        assert_eq!(
            index.modules_declaring_type("WeakReference"),
            vec!["prism/core/weak_reference"]
        );
        assert_eq!(
            index.modules_declaring("WeakReference"),
            vec!["prism/core/weak_reference"]
        );
        for name in [
            "require",
            "requireNotNull",
            "check",
            "checkNotNull",
            "error",
            "TODO",
            "Closeable",
            "use",
        ] {
            assert_eq!(
                index.modules_declaring(name),
                vec!["prism/core/preconditions"],
                "expected /prism/core/preconditions for {}",
                name
            );
        }
    }

    /// An opaque name the library declares as a type becomes `E4001`, and the `E4006` of a
    /// member of a value of that opaque type goes; other opaque names stay (D15).
    #[test]
    fn unimported_library_types_are_rejected() {
        let at = |line: u32, column: u32| prism_ast::Span {
            line,
            column,
            ..prism_ast::Span::dummy()
        };
        let unknown = vec![
            ("RecomposeScope".to_string(), at(1, 14)),
            ("Missing".to_string(), at(2, 10)),
        ];
        let member_of = |name: &str, line: u32| TypeError::UnknownField {
            target_type: Type::Reference {
                mutable: false,
                inner: Box::new(Type::Opaque(name.to_string())),
            },
            field_name: "invalidate".to_string(),
            span: at(line, 40),
            help: None,
            import_suggestions: Vec::new(),
        };
        let mut errors = vec![member_of("RecomposeScope", 1), member_of("Missing", 2)];
        reject_unimported_library_types(Library::bundled(), &unknown, &mut errors);
        assert_eq!(
            errors,
            vec![
                TypeError::UnresolvedTypeName {
                    name: "RecomposeScope".to_string(),
                    span: at(1, 14),
                    import_suggestions: Vec::new(),
                },
                member_of("Missing", 2),
            ]
        );
    }
}
