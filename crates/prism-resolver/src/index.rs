//! The package index (D5 of `packages-and-imports`): the outlines of the files of one package
//! and, for each name one of them declares for other files, the files that declare it.
//!
//! A package is a directory of files (D1): the `.prism` files directly in `<root>/a/b/` for
//! the workspace package `a.b`, or the bundled files of one directory for a package of the
//! library. Resolving a name in a package needs nothing but this index, so a file of the
//! package that no name resolves into is outlined and never parsed.
//!
//! The index maps names to *providers*: the unit that declares the name. Today a provider is a
//! `.prism` file of the workspace or of the library; a directory holding a `Cargo.toml` will
//! provide the items of its binding record, and nothing that reads an index assumes a provider
//! is a Prism file.

use crate::error::ResolveError;
use crate::graph::SourceOrigin;
use prism_ast::Visibility;
use prism_parser::{Outline, OutlineKind, OutlinedDeclaration};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One file of a package: its key in a dependency graph, and its outline.
#[derive(Debug, Clone)]
pub struct IndexedFile {
    /// The file's absolute path, or a library file's key.
    pub path: PathBuf,
    pub outline: Arc<Outline>,
}

/// The kinds of declaration a file gives a name, as a set: a file may declare a struct and its
/// companion value under one name, or a function and extensions named like it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Kinds(u8);

impl Kinds {
    fn bit(kind: OutlineKind) -> u8 {
        match kind {
            OutlineKind::Function => 1,
            OutlineKind::Value => 2,
            OutlineKind::Type => 4,
            OutlineKind::Extension => 8,
        }
    }

    pub fn insert(&mut self, kind: OutlineKind) {
        self.0 |= Self::bit(kind);
    }

    pub fn has(self, kind: OutlineKind) -> bool {
        self.0 & Self::bit(kind) != 0
    }

    /// The set as a byte, for a hash.
    pub fn bits(self) -> u8 {
        self.0
    }
}

/// A file of a package that declares a name for other files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    /// The position of the file in [`PackageIndex::files`].
    pub file: usize,
    /// What the file declares under the name.
    pub kinds: Kinds,
}

/// The index of one package.
#[derive(Debug)]
pub struct PackageIndex {
    /// The package's name with dots, empty for the root package.
    pub package: String,
    pub origin: SourceOrigin,
    /// The package's files, in name order.
    pub files: Vec<IndexedFile>,
    /// The files declaring each name that is not private, in file order.
    names: HashMap<String, Vec<Provider>>,
}

impl PackageIndex {
    /// The index of the package `package` whose files are `files`, in name order. Two files
    /// declaring one name that is not private fail it (`E1009`, D17): a value or a type of
    /// one name, or a function and a value or type of its name. A struct and its companion
    /// value are one file's. Functions of one name, and extensions of one name, receiver type
    /// name and context, are overloads of each other whatever their files (D8 of
    /// `overloads`): those of equal parameter types are found where a call fits both
    /// (`E4012`), since an outline holds no parameter type.
    pub fn new(
        package: String,
        origin: SourceOrigin,
        files: Vec<IndexedFile>,
    ) -> Result<Self, ResolveError> {
        let mut names: HashMap<String, Vec<Provider>> = HashMap::new();
        // What each name's declarations are, to tell a clash from two extensions of
        // different receivers: the file, and the receiver and context of an extension.
        type Declared<'o> = (
            usize,
            Option<(&'o Option<String>, &'o Option<String>)>,
            OutlineKind,
        );
        let mut declared: HashMap<&str, Vec<Declared>> = HashMap::new();
        for (position, file) in files.iter().enumerate() {
            for declaration in &file.outline.declarations {
                if declaration.visibility == Visibility::Private {
                    continue;
                }
                let shape = extension_shape(declaration);
                let known = declared.entry(declaration.name.as_str()).or_default();
                let overloads = |kind: OutlineKind| {
                    kind == declaration.kind
                        && matches!(kind, OutlineKind::Function | OutlineKind::Extension)
                };
                let clash = known.iter().find(|(other, other_shape, kind)| {
                    *other != position && *other_shape == shape && !overloads(*kind)
                });
                if let Some((other, _, _)) = clash {
                    return Err(ResolveError::ConflictingPackageDeclarations {
                        name: declaration.name.clone(),
                        package: package.clone(),
                        extension_of: shape.and_then(|(receiver, _)| receiver.clone()),
                        first: files[*other].path.clone(),
                        second: file.path.clone(),
                    });
                }
                known.push((position, shape, declaration.kind));
                let providers = names.entry(declaration.name.clone()).or_default();
                match providers.last_mut() {
                    Some(provider) if provider.file == position => {
                        provider.kinds.insert(declaration.kind)
                    }
                    _ => {
                        let mut kinds = Kinds::default();
                        kinds.insert(declaration.kind);
                        providers.push(Provider {
                            file: position,
                            kinds,
                        });
                    }
                }
            }
        }
        Ok(Self {
            package,
            origin,
            files,
            names,
        })
    }

    /// The files that declare `name` for other files, in file order: one hash lookup.
    pub fn providers(&self, name: &str) -> &[Provider] {
        self.names.get(name).map_or(&[], Vec::as_slice)
    }

    /// The path of the file of `provider`.
    pub fn path_of(&self, provider: &Provider) -> &Path {
        &self.files[provider.file].path
    }

    /// The file whose declaration of `name` is private, if one has one: for the message of an
    /// import that names it. A scan of the outlines, done on an error path only.
    pub fn private_declaration(&self, name: &str) -> Option<&Path> {
        self.files
            .iter()
            .find(|file| {
                file.outline.declarations.iter().any(|declaration| {
                    declaration.name == name && declaration.visibility == Visibility::Private
                })
            })
            .map(|file| file.path.as_path())
    }

    /// Every name the package declares for other files, in no particular order: for the help
    /// of an unresolved name.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.names.keys().map(String::as_str)
    }

    /// The declarations named `name` that are not private, with the file of each.
    pub fn declarations<'a>(
        &'a self,
        name: &'a str,
    ) -> impl Iterator<Item = (&'a Path, &'a OutlinedDeclaration)> + 'a {
        self.providers(name).iter().flat_map(move |provider| {
            let file = &self.files[provider.file];
            file.outline
                .declarations
                .iter()
                .filter(move |declaration| {
                    declaration.name == name && declaration.visibility != Visibility::Private
                })
                .map(move |declaration| (file.path.as_path(), declaration))
        })
    }
}

/// What two declarations of one name must share to clash: nothing for two that are no
/// extensions, the receiver and context head names for two extensions. A function and an
/// extension of its name never clash.
fn extension_shape(
    declaration: &OutlinedDeclaration,
) -> Option<(&Option<String>, &Option<String>)> {
    (declaration.kind == OutlineKind::Extension)
        .then_some((&declaration.receiver, &declaration.context))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, source: &str) -> IndexedFile {
        IndexedFile {
            path: PathBuf::from(path),
            outline: Arc::new(prism_parser::outline(source).expect("it outlines")),
        }
    }

    fn index(files: Vec<IndexedFile>) -> Result<PackageIndex, ResolveError> {
        PackageIndex::new("app".to_string(), SourceOrigin::Workspace, files)
    }

    #[test]
    fn names_map_to_the_files_declaring_them() {
        let index = index(vec![
            file(
                "app/a.prism",
                "package app\npublic struct Gap : Copy { val n: Int }\npublic val Gap: Int = 0\n\
                 package fun Int.label(): String = \"i\"\nfun secret(): Int = 1\n",
            ),
            file(
                "app/b.prism",
                "package app\npackage fun String.label(): String = \"s\"\nfun secret(): Int = 2\n",
            ),
        ])
        .expect("no clash");
        let gap = index.providers("Gap");
        assert_eq!(gap.len(), 1);
        assert!(gap[0].kinds.has(OutlineKind::Type) && gap[0].kinds.has(OutlineKind::Value));
        assert_eq!(index.providers("label").len(), 2);
        assert!(index.providers("secret").is_empty());
        assert_eq!(
            index.private_declaration("secret"),
            Some(Path::new("app/a.prism"))
        );
        assert_eq!(index.declarations("label").count(), 2);
    }

    #[test]
    fn two_files_declaring_one_name_clash() {
        for (first, second) in [
            ("package val limit: Int = 1", "package val limit: Int = 2"),
            (
                "package struct Gap : Copy { val n: Int }",
                "package val Gap: Int = 0",
            ),
            ("public fun make(): Int = 1", "internal val make: Int = 2"),
            (
                "package struct Gap : Copy { val n: Int }",
                "package fun Gap(a: Int, b: Int): Int = 0",
            ),
        ] {
            let error = index(vec![
                file("app/a.prism", &format!("package app\n{}\n", first)),
                file("app/b.prism", &format!("package app\n{}\n", second)),
            ])
            .expect_err(first);
            assert_eq!(error.code(), "E1009", "{}", first);
        }
        // A function and an extension of its name, and extensions that differ by context, do
        // not. Neither do functions of one name, nor extensions of one name, receiver and
        // context: they are overloads, whose parameter types an outline does not hold, so
        // those of equal parameter types are found where a call fits both (`E4012`, D8 of
        // `overloads`).
        index(vec![
            file(
                "app/a.prism",
                "package app\npackage fun label(): Int = 1\n\
                 package fun helper(x: Int): Int = 1\n\
                 package fun Int.double(): Int = 1\n\
                 context(scope: RowScope) package fun Modifier.weight(w: Double): Modifier = this\n",
            ),
            file(
                "app/b.prism",
                "package app\npackage fun Int.label(): Int = 2\n\
                 package fun helper(x: String): Int = 2\n\
                 package fun Int.double(times: Int): Int = 2\n\
                 context(scope: ColumnScope) package fun Modifier.weight(w: Double): Modifier = this\n",
            ),
        ])
        .expect("no clash");
    }
}
