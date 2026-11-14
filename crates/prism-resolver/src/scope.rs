//! The scope of one file (D3 of `packages-and-imports`): the four levels a name that no local
//! scope declares resolves through, and the candidates each name the file mentions has in
//! them.
//!
//! 1. the file's package imports of that name, aliases included;
//! 2. its package: the declarations of its other files that are not private (the file's own
//!    come first, and the type checker has them from the file itself);
//! 3. its star imports, and its root-anchored and sibling imports, which bring every name of
//!    their file and which the dependency graph lists apart ([`crate::SourceNode::path_imports`]);
//! 4. the default imports.
//!
//! A file depends on the files of the candidates of the names it mentions (D6): looking a
//! mention up costs one hash lookup per package in scope, whatever the size of the packages.

use crate::graph::SourceOrigin;
use crate::index::{Kinds, PackageIndex};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The level of the file's package imports of one name.
pub const LEVEL_EXPLICIT: u8 = 1;
/// The level of the file's package.
pub const LEVEL_PACKAGE: u8 = 2;
/// The level of star imports and of root-anchored and sibling imports.
pub const LEVEL_STAR: u8 = 3;
/// The level of the default imports.
pub const LEVEL_DEFAULT: u8 = 4;

/// A file that declares a name a file mentions, at one level of its scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The level, [`LEVEL_EXPLICIT`] to [`LEVEL_DEFAULT`].
    pub level: u8,
    /// The declaring file's key in the dependency graph.
    pub file: PathBuf,
    /// Whether the declaring file is the workspace's or the library's: the kind of provider.
    pub origin: SourceOrigin,
    /// What the file declares under the name.
    pub kinds: Kinds,
    /// The name the file declares, which an aliased import gives another name in the file
    /// that mentions it.
    pub declared: String,
}

/// A name a file mentions, with the files that declare it in the file's scope, in level and
/// then path order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedName {
    pub name: String,
    pub candidates: Vec<Candidate>,
}

/// The packages in scope in one file, by level.
#[derive(Debug, Default)]
pub struct FileScope {
    /// The file itself, which is no candidate of its own names.
    file: PathBuf,
    /// Level 1: for each name the file sees a package import under, the package and the name
    /// it declares there.
    explicit: HashMap<String, Vec<(Arc<PackageIndex>, String)>>,
    /// Level 2.
    package: Option<Arc<PackageIndex>>,
    /// Level 3: the star-imported packages, in import order.
    stars: Vec<Arc<PackageIndex>>,
    /// Level 4.
    defaults: Vec<Arc<PackageIndex>>,
}

impl FileScope {
    /// The scope of `file`, with nothing in it yet.
    pub fn of(file: &Path) -> Self {
        Self {
            file: file.to_path_buf(),
            ..Self::default()
        }
    }

    /// Brings `declared` of `package` into the file under the name `visible` (level 1).
    pub fn import_name(&mut self, visible: &str, package: Arc<PackageIndex>, declared: &str) {
        let imports = self.explicit.entry(visible.to_string()).or_default();
        if !imports
            .iter()
            .any(|(known, name)| Arc::ptr_eq(known, &package) && name == declared)
        {
            imports.push((package, declared.to_string()));
        }
    }

    /// Makes `package` the file's own package (level 2).
    pub fn set_package(&mut self, package: Arc<PackageIndex>) {
        self.package = Some(package);
    }

    /// Brings every name of `package` into the file (level 3).
    pub fn import_package(&mut self, package: Arc<PackageIndex>) {
        if !self.stars.iter().any(|known| Arc::ptr_eq(known, &package)) {
            self.stars.push(package);
        }
    }

    /// Adds `package` to the default imports (level 4).
    pub fn import_by_default(&mut self, package: Arc<PackageIndex>) {
        if !self
            .defaults
            .iter()
            .any(|known| Arc::ptr_eq(known, &package))
        {
            self.defaults.push(package);
        }
    }

    /// The packages in scope, each once: for the help of an unresolved name.
    pub fn packages(&self) -> impl Iterator<Item = &Arc<PackageIndex>> {
        self.explicit
            .values()
            .flatten()
            .map(|(package, _)| package)
            .chain(&self.package)
            .chain(&self.stars)
            .chain(&self.defaults)
    }

    fn add(
        &self,
        level: u8,
        package: &PackageIndex,
        declared: &str,
        candidates: &mut Vec<Candidate>,
    ) {
        for provider in package.providers(declared) {
            let file = package.path_of(provider);
            if file == self.file {
                continue;
            }
            let known = candidates.iter().any(|candidate| {
                candidate.level == level && candidate.file == file && candidate.declared == declared
            });
            if !known {
                candidates.push(Candidate {
                    level,
                    file: file.to_path_buf(),
                    origin: package.origin,
                    kinds: provider.kinds,
                    declared: declared.to_string(),
                });
            }
        }
    }

    /// The files that declare `mention` at each level of the scope, in level and then path
    /// order; empty when the name resolves nowhere.
    pub fn candidates(&self, mention: &str) -> Vec<Candidate> {
        let mut candidates = Vec::new();
        if let Some(imports) = self.explicit.get(mention) {
            for (package, declared) in imports {
                self.add(LEVEL_EXPLICIT, package, declared, &mut candidates);
            }
        }
        if let Some(package) = &self.package {
            self.add(LEVEL_PACKAGE, package, mention, &mut candidates);
        }
        for package in &self.stars {
            self.add(LEVEL_STAR, package, mention, &mut candidates);
        }
        for package in &self.defaults {
            self.add(LEVEL_DEFAULT, package, mention, &mut candidates);
        }
        if candidates.len() > 1 {
            candidates.sort_by(|a, b| {
                (a.level, &a.file, &a.declared).cmp(&(b.level, &b.file, &b.declared))
            });
        }
        candidates
    }

    /// What each of `mentions`, sorted, resolves to: the names with a candidate, in order.
    pub fn resolve(&self, mentions: &[String]) -> Vec<ResolvedName> {
        mentions
            .iter()
            .filter_map(|mention| {
                let candidates = self.candidates(mention);
                (!candidates.is_empty()).then(|| ResolvedName {
                    name: mention.clone(),
                    candidates,
                })
            })
            .collect()
    }
}
