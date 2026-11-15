//! The import help of unresolved names (D15 of `packages-and-imports`, D8 of
//! `explicit-library`): which package import would bring a name a file uses without having it
//! in scope, found in the indexes of the library's packages and of the workspace packages the
//! run indexed, on the first diagnostic that needs it, so a program without such a diagnostic
//! never looks.

use prism_ast::{Span, Visibility};
use prism_library::Library;
use prism_parser::{OutlineKind, OutlinedDeclaration};
use prism_resolver::{library_package_index, PackageIndex, SourceOrigin};
use prism_typechecker::{Type, TypeError};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// The packages the help of one file's diagnostics looks in.
pub(crate) struct ImportHelp {
    /// Every package of the library, then the workspace packages the run indexed, in name
    /// order within each.
    packages: Vec<Arc<PackageIndex>>,
    /// Whether the file with the diagnostics is one of the library, which sees the library's
    /// `internal` declarations.
    in_library: bool,
}

impl ImportHelp {
    /// The help for a file of the workspace, or with `in_library` of the library, in a run
    /// whose library is `library` and that indexed the packages `indexed`. A package that
    /// cannot be indexed gives no help: its own error is reported where it is referenced.
    pub(crate) fn new(
        library: &Library,
        indexed: &HashMap<String, Arc<PackageIndex>>,
        in_library: bool,
    ) -> Self {
        // The library's packages are the directories of its files.
        let mut directories: Vec<&str> = library
            .modules()
            .iter()
            .filter_map(|module| module.path.rsplit_once('/'))
            .map(|(directory, _)| directory)
            .collect();
        directories.sort_unstable();
        directories.dedup();
        let mut packages: Vec<Arc<PackageIndex>> = directories
            .into_iter()
            .filter_map(|directory| {
                let segments: Vec<String> = directory.split('/').map(str::to_string).collect();
                library_package_index(library, &segments).ok().flatten()
            })
            .collect();
        let mut workspace: Vec<&Arc<PackageIndex>> = indexed
            .values()
            // A declaration of the root package has no package to import it from.
            .filter(|package| {
                package.origin == SourceOrigin::Workspace && !package.package.is_empty()
            })
            .collect();
        workspace.sort_by(|a, b| a.package.cmp(&b.package));
        packages.extend(workspace.into_iter().cloned());
        Self {
            packages,
            in_library,
        }
    }

    /// Whether a file of this help's origin may use `declaration` of `package` once imported:
    /// a public one, or an `internal` one of its own origin.
    fn usable(&self, package: &PackageIndex, declaration: &OutlinedDeclaration) -> bool {
        match declaration.visibility {
            Visibility::Public => true,
            Visibility::Internal => (package.origin == SourceOrigin::Library) == self.in_library,
            Visibility::Package | Visibility::Private => false,
        }
    }

    /// The package imports (`kotlin.system.exitProcess`) of the declarations named `name` that
    /// `accept` keeps, in package order, each once.
    fn imports(
        &self,
        name: &str,
        accept: impl Fn(&PackageIndex, &OutlinedDeclaration) -> bool,
    ) -> Vec<String> {
        let mut imports = Vec::new();
        for package in &self.packages {
            let declares = package.declarations(name).any(|(_, declaration)| {
                self.usable(package, declaration) && accept(package, declaration)
            });
            if declares {
                imports.push(format!("{}.{}", package.package, name));
            }
        }
        imports
    }

    /// The imports that bring a function, value, struct or enum named `name`.
    pub(crate) fn of_name(&self, name: &str) -> Vec<String> {
        self.imports(name, |_, declaration| {
            declaration.kind != OutlineKind::Extension
        })
    }

    /// The imports that bring a struct or enum named `name`.
    pub(crate) fn of_type(&self, name: &str) -> Vec<String> {
        self.imports(name, |_, declaration| declaration.kind == OutlineKind::Type)
    }

    /// The imports that bring an extension `name` a receiver of `receiver` can call: one
    /// declared on a type whose constructor has the receiver's name. An extension of the
    /// library matches a built-in or a library type only, so that it never extends a file's
    /// own type that is named like a library one.
    pub(crate) fn of_extension(&self, receiver: &Type, name: &str) -> Vec<String> {
        let Some((constructor, of_workspace)) = type_constructor(receiver) else {
            return Vec::new();
        };
        self.imports(name, |package, declaration| {
            declaration.kind == OutlineKind::Extension
                && declaration.receiver.as_deref() == Some(constructor.as_str())
                && !(of_workspace && package.origin == SourceOrigin::Library)
        })
    }
}

/// The name of the type constructor of `ty` after references, `Heap` and `Rc`, as an
/// extension's receiver names it, and whether it is a struct or enum of the workspace; an
/// opaque type by its written name.
fn type_constructor(ty: &Type) -> Option<(String, bool)> {
    let built_in = |name: &str| Some((name.to_string(), false));
    match ty {
        Type::Reference { inner, .. } | Type::Heap(inner) | Type::Rc(inner) => {
            type_constructor(inner)
        }
        Type::Int => built_in("Int"),
        Type::Float => built_in("Double"),
        Type::Bool => built_in("Boolean"),
        Type::Char => built_in("Char"),
        Type::String => built_in("String"),
        Type::Unit => built_in("Unit"),
        Type::Nothing => built_in("Nothing"),
        Type::List(_) => built_in("List"),
        Type::Any => built_in("Any"),
        Type::Struct { id, .. } | Type::Enum { id, .. } => {
            Some((id.name.clone(), !is_library_module(&id.module)))
        }
        Type::Opaque(name) => built_in(name.split('<').next().unwrap_or(name)),
        _ => None,
    }
}

/// Reports `E4001` for each annotation of `unknown` (the checker's opaque type names) naming a
/// type that a package import would bring: a type of the library or of an indexed package
/// named without being in scope, which would otherwise be an opaque type that only a later
/// use could reveal (D15 of `explicit-library`). The `E4006` of a member of such an opaque
/// value goes, being the same mistake. Looks in the indexes only when the file names an
/// unknown type.
pub(crate) fn reject_unimported_types(
    help: impl FnOnce() -> ImportHelp,
    unknown: &[(String, Span)],
    errors: &mut Vec<TypeError>,
) {
    if unknown.is_empty() {
        return;
    }
    let help = help();
    let mut rejected: HashSet<&str> = HashSet::new();
    let mut reported: HashSet<Span> = HashSet::new();
    for (name, span) in unknown {
        let imports = help.of_type(name);
        if imports.is_empty() || !reported.insert(*span) {
            continue;
        }
        errors.push(TypeError::UnresolvedTypeName {
            name: name.clone(),
            span: *span,
            import_suggestions: imports,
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

/// Whether `module` is a file of the library (`androidx/compose/runtime/Runtime`): a
/// workspace file may not declare a package under a reserved root (`E1008`), and a root file
/// of the workspace named like one (`prism.prism`) is the module `prism`, not below it.
pub(crate) fn is_library_module(module: &str) -> bool {
    module
        .split_once('/')
        .is_some_and(|(root, _)| prism_library::is_reserved_root(root))
}

/// Fills the import suggestions of the unresolved names and types (`E4001`), members
/// (`E4006`) and operator functions (`E4002`) of `errors` that a package import would bring,
/// looking in the indexes only when one of them is present. A suggestion the checker made
/// itself, for a type it knows, is kept.
pub(crate) fn suggest_imports(help: impl FnOnce() -> ImportHelp, errors: &mut [TypeError]) {
    let needs_help = errors.iter().any(|error| {
        matches!(
            error,
            TypeError::UnresolvedSymbol { .. }
                | TypeError::UnresolvedTypeName { .. }
                | TypeError::UnknownField { .. }
                | TypeError::MissingOperatorFunction { .. }
        )
    });
    if !needs_help {
        return;
    }
    let help = help();
    for error in errors.iter_mut() {
        match error {
            TypeError::UnresolvedSymbol {
                name,
                import_suggestions,
                ..
            } if import_suggestions.is_empty() => {
                *import_suggestions = help.of_name(name);
            }
            TypeError::UnresolvedTypeName {
                name,
                import_suggestions,
                ..
            } if import_suggestions.is_empty() => {
                *import_suggestions = help.of_type(name);
            }
            TypeError::UnknownField {
                target_type,
                field_name,
                import_suggestions,
                ..
            } => {
                *import_suggestions = help.of_extension(target_type, field_name);
            }
            // An operator function a package declares (D3 of `operator-conventions`).
            TypeError::MissingOperatorFunction {
                receiver,
                function,
                import_suggestions,
                ..
            } => {
                *import_suggestions = help.of_extension(receiver, function);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library_help(library: &Library) -> ImportHelp {
        ImportHelp::new(library, &HashMap::new(), false)
    }

    #[test]
    fn the_help_names_the_package_import_of_each_public_declaration() {
        let help = library_help(Library::bundled());
        assert_eq!(help.of_name("exitProcess"), ["kotlin.system.exitProcess"]);
        assert_eq!(help.of_name("println"), ["kotlin.io.println"]);
        assert_eq!(
            help.of_extension(&Type::List(Box::new(Type::Int)), "sumOf"),
            ["kotlin.collections.sumOf"]
        );
        assert!(help.of_extension(&Type::Int, "sumOf").is_empty());
        assert_eq!(
            help.of_extension(&Type::Int, "dp"),
            ["androidx.compose.ui.unit.dp"]
        );
        assert_eq!(
            help.of_name("Column"),
            ["androidx.compose.foundation.layout.Column"]
        );
        assert_eq!(
            help.of_type("Composition"),
            ["androidx.compose.runtime.Composition"]
        );
        assert!(help.of_name("printn").is_empty());
        // Private and `internal` declarations of the library are not suggested to a program,
        assert!(help.of_name("NodeId").is_empty());
        assert!(help.of_name("LeafNode").is_empty());
        // and the `internal` ones are to a file of the library.
        let inside = ImportHelp::new(Library::bundled(), &HashMap::new(), true);
        assert_eq!(
            inside.of_name("NodeId"),
            ["androidx.compose.ui.node.NodeId"]
        );
    }

    /// An unresolved name that two packages declare gets one suggestion per package, in
    /// package order (a library with an injected test file, which never shares the bundled
    /// library's indexes).
    #[test]
    fn a_name_two_packages_declare_suggests_both() {
        let library = Library::with_modules(vec![(
            "prism/test".to_string(),
            "package prism\n\npublic fun println(n: Int): Unit {}\n".to_string(),
        )]);
        assert!(!library.is_bundled());
        let mut errors = vec![TypeError::UnresolvedSymbol {
            name: "println".to_string(),
            span: prism_ast::Span::dummy(),
            import_suggestions: Vec::new(),
        }];
        suggest_imports(|| library_help(&library), &mut errors);
        let TypeError::UnresolvedSymbol {
            import_suggestions, ..
        } = &errors[0]
        else {
            unreachable!()
        };
        assert_eq!(import_suggestions, &["kotlin.io.println", "prism.println"]);
    }

    /// A missing operator function a package declares suggests its import, as a member does
    /// (D3 of `operator-conventions`), for a receiver of that package's origin.
    #[test]
    fn a_missing_operator_function_suggests_its_import() {
        let library = Library::with_modules(vec![(
            "prism/test".to_string(),
            "package prism\n\npublic struct Vec2 : Copy { val x: Int }\n\n\
             public operator fun Vec2.plus(other: Vec2): Vec2 = Vec2(x + other.x)\n"
                .to_string(),
        )]);
        let operator = |module: &str| {
            let mut errors = vec![TypeError::MissingOperatorFunction {
                message: String::new(),
                receiver: Type::plain_struct(prism_typed_tree::NominalId::new(module, "Vec2")),
                function: "plus".to_string(),
                help: None,
                span: prism_ast::Span::dummy(),
                import_suggestions: Vec::new(),
            }];
            suggest_imports(|| library_help(&library), &mut errors);
            match errors.remove(0) {
                TypeError::MissingOperatorFunction {
                    import_suggestions, ..
                } => import_suggestions,
                _ => unreachable!(),
            }
        };
        assert_eq!(operator("prism/test"), ["prism.plus"]);
        // A file's own `Vec2` is not the library's.
        assert!(operator("app/main").is_empty());
    }

    /// A name of a workspace package the run indexed is suggested too, and one of the root
    /// package, which no package import names, is not.
    #[test]
    fn a_name_of_an_indexed_workspace_package() {
        use prism_resolver::IndexedFile;
        let index = |package: &str, path: &str, source: &str| {
            let file = IndexedFile {
                path: path.into(),
                outline: Arc::new(prism_parser::outline(source).unwrap()),
            };
            let index = PackageIndex::new(package.to_string(), SourceOrigin::Workspace, vec![file]);
            (package.to_string(), Arc::new(index.unwrap()))
        };
        let indexed: HashMap<String, Arc<PackageIndex>> = [
            index(
                "shop",
                "/w/shop/models.prism",
                "package shop\npublic struct Order { val price: Int }\n\
                 public fun Order.total(): Int = price\ninternal fun audit(): Int = 1\n\
                 package fun hidden(): Int = 2\n",
            ),
            index("", "/w/top.prism", "public struct Top { val n: Int }\n"),
        ]
        .into_iter()
        .collect();
        let help = ImportHelp::new(Library::bundled(), &indexed, false);
        assert_eq!(help.of_type("Order"), ["shop.Order"]);
        assert_eq!(help.of_name("audit"), ["shop.audit"]);
        assert!(help.of_name("hidden").is_empty());
        assert!(help.of_type("Top").is_empty());
        let order = Type::plain_struct(prism_typed_tree::NominalId::new("shop/models", "Order"));
        assert_eq!(help.of_extension(&order, "total"), ["shop.total"]);
        // A file of the library is not offered the workspace's `internal` declarations.
        let inside = ImportHelp::new(Library::bundled(), &indexed, true);
        assert!(inside.of_name("audit").is_empty());
    }

    #[test]
    fn unknown_types_a_package_declares_are_rejected() {
        let unknown = vec![
            ("Composition".to_string(), prism_ast::Span::new(0, 1, 1, 1)),
            ("Nowhere".to_string(), prism_ast::Span::new(2, 3, 2, 1)),
        ];
        let mut errors = vec![TypeError::UnknownField {
            target_type: Type::Opaque("Composition".to_string()),
            field_name: "n".to_string(),
            span: prism_ast::Span::new(4, 5, 3, 1),
            help: None,
            import_suggestions: Vec::new(),
        }];
        reject_unimported_types(|| library_help(Library::bundled()), &unknown, &mut errors);
        assert_eq!(errors.len(), 1, "{:?}", errors);
        match &errors[0] {
            TypeError::UnresolvedTypeName {
                name,
                import_suggestions,
                ..
            } => {
                assert_eq!(name, "Composition");
                assert_eq!(
                    import_suggestions,
                    &["androidx.compose.runtime.Composition"]
                );
            }
            other => panic!("{:?}", other),
        }
    }

    #[test]
    fn library_modules_are_told_by_their_reserved_root() {
        for module in [
            "kotlin/io/Console",
            "androidx/compose/ui/Modifier",
            "prism/test",
        ] {
            assert!(is_library_module(module), "{}", module);
        }
        for module in ["prism", "app/main", "main", "kotlinish/x"] {
            assert!(!is_library_module(module), "{}", module);
        }
    }
}
