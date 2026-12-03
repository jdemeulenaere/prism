//! The precompiled library (D3 of `precompiled-library`): every bundled library file's outputs,
//! built when the compiler is built, for the build machine's target.
//!
//! The image holds, for each library file, the exact source it was built from, its package, its
//! direct imports with the ABI hash of each as its check saw them, its own ABI hash, its summary,
//! its generic records and its unit, the relocatable artifact the build cache stores; and what
//! Phase 1 gives the file (D8): its `FileAbi`, the headers of the types it exports, the
//! definitions of every type it declares and its top-level values' initializer hashes, so that a
//! program it serves never parses the file. A program takes a file from it only when the file's
//! inputs are the entry's ([`LibraryImage::serves`]): its source byte for byte, its imports' ABI
//! hashes, and the target identity, the compiler being the one that built the image by
//! construction (D6). Each entry also lists what linking its unit needs of other units
//! ([`UnitArtifact::link_requirements`]), so that a program decodes and defines the unit only
//! when one of its units needs something of it.
//!
//! The format, written with `prism_mir::codec`: the magic `PRISMLIB`, the format version, the
//! target identity, the module count, then an index sorted by module path, each entry its module
//! path and the offset and length of its body; then the bodies. Parsing reads the header and the
//! index alone; [`LibraryImage::entry`] decodes one body on demand, borrowing its bytes from the
//! image, so a program decodes only the files it reaches.

use crate::{
    elaborate_and_summarize, extract_abis, initializer_hashes, module_path, source_of, ProgramAbis,
    ProgramDefinitions, WorkspaceError,
};
use prism_abi::{AbiTypeDefinition, ContentHash, FileAbi, NominalHeader};
use prism_codegen::UnitArtifact;
use prism_library::Library;
use prism_mir::codec::{Decoder, Encoder};
use prism_mir::{FileSummary, GenericRecord};
use prism_resolver::{DependencyGraph, PrecompiledHeader, PrecompiledModules, SourceNode};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The image's first bytes.
const MAGIC: &[u8; 8] = b"PRISMLIB";

/// The version of the image's format: an image of another version is read as no image. Version
/// 2 added each module's package and Phase 1 (D8); version 3 each unit's link requirements.
pub const IMAGE_FORMAT_VERSION: u32 = 9;

/// One library file's outputs, as the builder writes them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageModule {
    pub module: String,
    pub source: String,
    /// Its package's segments, as its declaration writes them.
    pub package: Vec<String>,
    /// Each direct import's module path and ABI hash, in import order.
    pub imports: Vec<(String, ContentHash)>,
    pub abi_hash: ContentHash,
    /// The encoding of its `FileAbi` (`prism_mir::abi_codec`).
    pub abi: Vec<u8>,
    /// The encoding of the headers of the types it exports, sorted by name.
    pub headers: Vec<u8>,
    /// The encoding of the definitions of every type it declares, private ones included,
    /// sorted by name.
    pub definitions: Vec<u8>,
    /// The encoding of its top-level values' names and initializer hashes, in declaration
    /// order.
    pub initializers: Vec<u8>,
    /// The encoding of its `FileSummary`.
    pub summary: Vec<u8>,
    /// Each generic record's Monomorphization Hash and encoding, in the summary's order.
    pub records: Vec<(ContentHash, Vec<u8>)>,
    /// The encoding of its `UnitArtifact`.
    pub unit: Vec<u8>,
    /// The encoding of its unit's link requirements, each name's bytes in order.
    pub links: Vec<u8>,
}

/// One library file's outputs, read from an image: its bytes are the image's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageEntry {
    pub module: &'static str,
    pub source: &'static [u8],
    pub package: &'static [u8],
    pub imports: Vec<(&'static [u8], ContentHash)>,
    pub abi_hash: ContentHash,
    pub abi: &'static [u8],
    pub headers: &'static [u8],
    pub definitions: &'static [u8],
    pub initializers: &'static [u8],
    pub summary: &'static [u8],
    pub records: Vec<(ContentHash, &'static [u8])>,
    pub unit: &'static [u8],
    pub links: &'static [u8],
    /// The hash of the entry's body: the check and code key a program's plan gives the file,
    /// which no other entry and no cache key shares.
    pub key: ContentHash,
}

impl ImageEntry {
    /// The file's summary.
    pub fn summary(&self) -> Option<FileSummary> {
        FileSummary::decode(self.summary)
    }

    /// The file's unit.
    pub fn unit(&self) -> Option<UnitArtifact> {
        UnitArtifact::decode(self.unit)
    }

    /// What linking the file's unit needs of other units
    /// ([`UnitArtifact::link_requirements`]), read without decoding the unit, by the module
    /// each name starts with, borrowed from the image.
    pub fn link_requirements(&self) -> Option<Vec<LinkGroup>> {
        let mut decoder = Decoder::new(self.links);
        let count = decoder.sequence_length()?;
        let mut groups = Vec::with_capacity(count);
        for _ in 0..count {
            groups.push(LinkGroup {
                module: decoder.bytes()?,
                names: decoder.bytes()?,
            });
        }
        decoder.is_finished().then_some(groups)
    }

    /// The file's package segments.
    pub fn package(&self) -> Option<Vec<String>> {
        prism_mir::codec::decode(self.package)
    }

    /// What Phase 1 gives the file: its ABI, its exported types' headers and its types'
    /// definitions.
    pub fn phase_one(&self) -> Option<PrecompiledPhaseOne> {
        Some(PrecompiledPhaseOne {
            abi: prism_mir::codec::decode(self.abi)?,
            headers: prism_mir::codec::decode(self.headers)?,
            definitions: prism_mir::codec::decode(self.definitions)?,
        })
    }

    /// Each top-level value's name and initializer hash, in declaration order.
    pub fn initializer_hashes(&self) -> Option<Vec<(String, ContentHash)>> {
        prism_mir::codec::decode(self.initializers)
    }

    /// The entry as the builder writes it, for tests that compare an entry with a fresh
    /// compilation or write an image of another target identity. `None` when its source or
    /// an import's module path is not UTF-8.
    pub fn to_module(&self) -> Option<ImageModule> {
        Some(ImageModule {
            module: self.module.to_string(),
            source: std::str::from_utf8(self.source).ok()?.to_string(),
            package: self.package()?,
            abi: self.abi.to_vec(),
            headers: self.headers.to_vec(),
            definitions: self.definitions.to_vec(),
            initializers: self.initializers.to_vec(),
            imports: self
                .imports
                .iter()
                .map(|(module, hash)| Some((std::str::from_utf8(module).ok()?.to_string(), *hash)))
                .collect::<Option<_>>()?,
            abi_hash: self.abi_hash,
            summary: self.summary.to_vec(),
            records: self
                .records
                .iter()
                .map(|(hash, bytes)| (*hash, bytes.to_vec()))
                .collect(),
            unit: self.unit.to_vec(),
            links: self.links.to_vec(),
        })
    }

    /// The generic record whose Monomorphization Hash is `hash`.
    pub fn record(&self, hash: &ContentHash) -> Option<GenericRecord> {
        let (_, bytes) = self.records.iter().find(|(record, _)| record == hash)?;
        GenericRecord::decode(bytes)
    }
}

/// The link requirements of an entry's unit that start with one module
/// ([`ImageEntry::link_requirements`]): a program reads the names only when the module is one
/// whose unit it has not linked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkGroup {
    /// The module the names start with, `<module>::`.
    pub module: &'static [u8],
    names: &'static [u8],
}

impl LinkGroup {
    /// The group's names, each's bytes.
    pub fn names(&self) -> Option<Vec<&'static [u8]>> {
        let mut decoder = Decoder::new(self.names);
        let count = decoder.sequence_length()?;
        let mut names = Vec::with_capacity(count);
        for _ in 0..count {
            names.push(decoder.bytes()?);
        }
        decoder.is_finished().then_some(names)
    }
}

/// What Phase 1 gives a library file, read from the image (D8): its ABI, the headers of the
/// types it exports, sorted by name, and the definitions of every type it declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrecompiledPhaseOne {
    pub abi: FileAbi,
    pub headers: Vec<(String, NominalHeader)>,
    pub definitions: Vec<AbiTypeDefinition>,
}

/// An image's index entry: a module path and its body's range.
#[derive(Debug, Clone)]
struct IndexEntry {
    module: &'static str,
    start: usize,
    end: usize,
}

/// A parsed image: its header and index; bodies are decoded on demand.
#[derive(Debug, Clone)]
pub struct LibraryImage {
    bytes: &'static [u8],
    target: &'static str,
    /// Sorted by module path.
    index: Vec<IndexEntry>,
}

impl LibraryImage {
    /// The image `bytes` holds, reading its header and index only, or `None` when they are
    /// malformed, of another format version, or hold no module.
    pub fn parse(bytes: &'static [u8]) -> Option<LibraryImage> {
        let magic = bytes.get(..MAGIC.len())?;
        if magic != MAGIC {
            return None;
        }
        let mut decoder = Decoder::new(&bytes[MAGIC.len()..]);
        if decoder.u32()? != IMAGE_FORMAT_VERSION {
            return None;
        }
        let target = std::str::from_utf8(decoder.bytes()?).ok()?;
        let count = decoder.sequence_length()?;
        let mut index = Vec::with_capacity(count);
        for _ in 0..count {
            let module = std::str::from_utf8(decoder.bytes()?).ok()?;
            let offset = decoder.length()?;
            let length = decoder.length()?;
            index.push((module, offset, length));
        }
        let body_start = MAGIC.len() + decoder.position();
        let mut entries = Vec::with_capacity(count);
        for (module, offset, length) in index {
            let start = body_start.checked_add(offset)?;
            let end = start.checked_add(length)?;
            if end > bytes.len() {
                return None;
            }
            entries.push(IndexEntry { module, start, end });
        }
        if entries.is_empty() || !entries.windows(2).all(|w| w[0].module < w[1].module) {
            return None;
        }
        Some(LibraryImage {
            bytes,
            target,
            index: entries,
        })
    }

    /// The target identity the image was built for (`prism_codegen::isa::target_identity`).
    pub fn target_identity(&self) -> &'static str {
        self.target
    }

    /// The module paths the image holds, sorted.
    pub fn modules(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.index.iter().map(|entry| entry.module)
    }

    /// The entry of `module`, decoded, or `None` when the image has none or it is malformed.
    pub fn entry(&self, module: &str) -> Option<ImageEntry> {
        let position = self
            .index
            .binary_search_by(|entry| entry.module.cmp(module))
            .ok()?;
        let IndexEntry { module, start, end } = self.index[position].clone();
        decode_entry(module, &self.bytes[start..end])
    }

    /// The entry of the library file at `path` of `graph` when it serves the file in this
    /// program (`compilation-and-abi`, "A Precompiled Library File Serves Only Its Own
    /// Inputs"): the file is a library file, its source is the entry's byte for byte, and
    /// each of its direct imports has the module path and the ABI hash the entry recorded, as
    /// does the file itself. The caller compares the target identity once
    /// ([`LibraryImage::is_for`]).
    pub fn serves(
        &self,
        graph: &DependencyGraph,
        abis: &ProgramAbis,
        path: &Path,
    ) -> Option<ImageEntry> {
        let node = graph.get_node(path)?;
        if !node.is_library() {
            return None;
        }
        let entry = self.entry(&module_path(node))?;
        if entry.source != node.source.as_bytes() || abis.get(path)?.abi_hash != entry.abi_hash {
            return None;
        }
        let mut imports = node.imports_with_member_modules();
        for (module, hash) in &entry.imports {
            let import = imports.next()?;
            let import_node = graph.get_node(import)?;
            if module_path(import_node).as_bytes() != *module || abis.get(import)?.abi_hash != *hash
            {
                return None;
            }
        }
        imports.next().is_none().then_some(entry)
    }

    /// Whether the image was built for the target identity `target`.
    pub fn is_for(&self, target: &str) -> bool {
        self.target == target
    }
}

/// A graph takes a library module's package and imports from the image when the image holds
/// it with the same source, and parses it only when something needs its tree (D8).
impl PrecompiledModules for LibraryImage {
    fn module_header(&self, module: &str, source: &str) -> Option<PrecompiledHeader> {
        let entry = self.entry(module)?;
        if entry.source != source.as_bytes() {
            return None;
        }
        Some(PrecompiledHeader {
            package: entry.package()?,
            imports: entry
                .imports
                .iter()
                .map(|(import, _)| Some(std::str::from_utf8(import).ok()?.to_string()))
                .collect::<Option<_>>()?,
        })
    }
}

/// The entry of `module` whose body is `bytes`.
fn decode_entry(module: &'static str, bytes: &'static [u8]) -> Option<ImageEntry> {
    let mut decoder = Decoder::new(bytes);
    let source = decoder.bytes()?;
    let package = decoder.bytes()?;
    let count = decoder.sequence_length()?;
    let mut imports = Vec::with_capacity(count);
    for _ in 0..count {
        let import = decoder.bytes()?;
        imports.push((import, ContentHash(decoder.decode()?)));
    }
    let abi_hash = ContentHash(decoder.decode()?);
    let abi = decoder.bytes()?;
    let headers = decoder.bytes()?;
    let definitions = decoder.bytes()?;
    let initializers = decoder.bytes()?;
    let summary = decoder.bytes()?;
    let count = decoder.sequence_length()?;
    let mut records = Vec::with_capacity(count);
    for _ in 0..count {
        let hash = ContentHash(decoder.decode()?);
        records.push((hash, decoder.bytes()?));
    }
    let unit = decoder.bytes()?;
    let links = decoder.bytes()?;
    // The key is not checked against the body here: hashing every reached unit would cost a
    // start more than decoding it, and `the_shipped_library_is_the_library` compares every
    // entry with a fresh compilation.
    let key = ContentHash(decoder.decode()?);
    if !decoder.is_finished() {
        return None;
    }
    Some(ImageEntry {
        module,
        source,
        package,
        imports,
        abi_hash,
        abi,
        headers,
        definitions,
        initializers,
        summary,
        records,
        unit,
        links,
        key,
    })
}

/// The image of `modules` for the target identity `target`, sorted by module path.
pub fn encode_image(target: &str, modules: &[ImageModule]) -> Vec<u8> {
    let mut sorted: Vec<&ImageModule> = modules.iter().collect();
    sorted.sort_by(|a, b| a.module.cmp(&b.module));
    let bodies: Vec<Vec<u8>> = sorted.iter().map(|module| encode_entry(module)).collect();
    let mut header = Encoder::new();
    header.u32(IMAGE_FORMAT_VERSION);
    header.bytes(target.as_bytes());
    header.length(sorted.len());
    let mut offset = 0;
    for (module, body) in sorted.iter().zip(&bodies) {
        header.bytes(module.module.as_bytes());
        header.length(offset);
        header.length(body.len());
        offset += body.len();
    }
    let mut image = MAGIC.to_vec();
    image.extend_from_slice(&header.finish());
    for body in bodies {
        image.extend_from_slice(&body);
    }
    image
}

/// The body of `module`'s entry: its fields, then the hash of them, its key.
fn encode_entry(module: &ImageModule) -> Vec<u8> {
    let mut encoder = Encoder::new();
    encoder.bytes(module.source.as_bytes());
    encoder.bytes(&prism_mir::codec::encode(&module.package));
    encoder.length(module.imports.len());
    for (import, hash) in &module.imports {
        encoder.bytes(import.as_bytes());
        encoder.encode(&hash.0);
    }
    encoder.encode(&module.abi_hash.0);
    encoder.bytes(&module.abi);
    encoder.bytes(&module.headers);
    encoder.bytes(&module.definitions);
    encoder.bytes(&module.initializers);
    encoder.bytes(&module.summary);
    encoder.length(module.records.len());
    for (hash, record) in &module.records {
        encoder.encode(&hash.0);
        encoder.bytes(record);
    }
    encoder.bytes(&module.unit);
    encoder.bytes(&module.links);
    let mut body = encoder.finish();
    let key = ContentHash::of(&body);
    body.extend_from_slice(&prism_mir::codec::encode(&key.0));
    body
}

/// A library file the builder left out of the image, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    pub module: String,
    pub reason: String,
}

/// The outputs of the library file at `path` of `graph`, compiled from its source as a program
/// compiles it: its Phase 1 (from `abis` and `definitions`, which [`extract_abis`] gave), Phase
/// 2, the backend's support check, its unit; or its errors.
pub fn compile_library_file(
    graph: &DependencyGraph,
    abis: &ProgramAbis,
    definitions: &ProgramDefinitions,
    linker: &mut prism_codegen::Linker,
    path: &Path,
) -> Result<ImageModule, WorkspaceError> {
    let node = graph.get_node(path).expect("node must exist in graph");
    let module = module_path(node);
    let mut headers: Vec<(String, NominalHeader)> =
        prism_abi::declared_types(node.source_file(), true)
            .into_iter()
            .map(|(name, header)| (name.to_string(), header))
            .collect();
    headers.sort_by(|a, b| a.0.cmp(&b.0));
    let mut declared: Vec<AbiTypeDefinition> = definitions
        .iter()
        .filter(|((defining, _), _)| *defining == module)
        .map(|(_, definition)| definition.clone())
        .collect();
    declared.sort_by(|a, b| a.name.cmp(&b.name));
    let file = elaborate_and_summarize(graph, abis, path)?;
    prism_codegen::check_file(&file.mir).map_err(|errors| WorkspaceError::Codegen {
        path: path.to_path_buf(),
        source: source_of(graph, path),
        errors,
    })?;
    let artifact = linker
        .compile_unit(&file.mir, &file.mir.module)
        .map_err(WorkspaceError::Backend)?;
    let links = encode_link_requirements(artifact.link_requirements());
    let unit = artifact.encode().ok_or_else(|| {
        WorkspaceError::Backend(prism_codegen::BackendError::new(format!(
            "the unit of {} names what its encoding cannot",
            module_path(node)
        )))
    })?;
    Ok(ImageModule {
        module: module_path(node),
        source: node.source.clone(),
        package: node.package.clone(),
        abi: prism_mir::codec::encode(&abis[path]),
        headers: prism_mir::codec::encode(&headers),
        definitions: prism_mir::codec::encode(&declared),
        initializers: prism_mir::codec::encode(&initializer_hashes(node.source_file())),
        imports: node
            .imports_with_member_modules()
            .map(|import| {
                let import_node = graph.get_node(import).expect("an import is a node");
                (module_path(import_node), abis[import].abi_hash)
            })
            .collect(),
        abi_hash: abis[path].abi_hash,
        summary: file.summary.encode(),
        records: file
            .summary
            .generics
            .iter()
            .zip(file.encodings)
            .map(|(generic, encoding)| (ContentHash(generic.record_hash), encoding))
            .collect(),
        unit,
        links,
    })
}

/// The encoding of `names`, link requirements, as [`ImageEntry::link_requirements`] reads it:
/// sorted, each once, grouped by the module each starts with
/// ([`prism_codegen::requirement_module`]).
pub fn encode_link_requirements<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<u8> {
    let mut names: Vec<&str> = names.into_iter().collect();
    names.sort_unstable();
    names.dedup();
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for name in names {
        let module = prism_codegen::requirement_module(name);
        match groups.last_mut() {
            Some((last, members)) if *last == module => members.push(name),
            _ => groups.push((module, vec![name])),
        }
    }
    let mut encoder = Encoder::new();
    encoder.length(groups.len());
    for (module, members) in groups {
        encoder.bytes(module.as_bytes());
        let mut inner = Encoder::new();
        inner.length(members.len());
        for name in members {
            inner.bytes(name.as_bytes());
        }
        encoder.bytes(&inner.finish());
    }
    encoder.finish()
}

/// Builds the image of every module of `library` for the target of this process (D4 of
/// `precompiled-library`): Phase 1 of the library's graph, then, in check order, each file's
/// outputs ([`compile_library_file`]). A file that fails is left out with every file that
/// imports it, directly or not, each named in the second result (D11). Returns an error only
/// when nothing can be built: the library's graph or Phase 1 fails, or the backend cannot
/// start.
pub fn build_library_image(library: &Library) -> Result<(Vec<u8>, Vec<LeftOut>), WorkspaceError> {
    let graph = DependencyGraph::from_library(library)?;
    let (abis, definitions) = extract_abis(&graph)?;
    let target = prism_codegen::isa::target_identity().map_err(WorkspaceError::Backend)?;
    let mut linker = prism_codegen::Linker::new().map_err(WorkspaceError::Backend)?;
    let mut modules = Vec::new();
    let mut left_out = Vec::new();
    let mut failed: HashSet<&PathBuf> = HashSet::new();
    for cluster in graph.topological_order() {
        for path in &cluster.files {
            let node: &SourceNode = graph.get_node(path).expect("node must exist in graph");
            let module = module_path(node);
            if let Some(import) = node
                .imports_with_member_modules()
                .find(|import| failed.contains(import))
            {
                failed.insert(path);
                left_out.push(LeftOut {
                    module,
                    reason: format!(
                        "it imports {}, which is left out",
                        module_path(graph.get_node(import).expect("an import is a node"))
                    ),
                });
                continue;
            }
            match compile_library_file(&graph, &abis, &definitions, &mut linker, path) {
                Ok(compiled) => modules.push(compiled),
                Err(error) => {
                    failed.insert(path);
                    let rendered = error.render();
                    let first = rendered.lines().next().unwrap_or_default().to_string();
                    left_out.push(LeftOut {
                        module,
                        reason: first,
                    });
                }
            }
        }
    }
    // A file of a cycle may have been compiled before the failure of a file it imports was
    // known: drop every file that imports a failed one, until none does.
    let by_module: HashMap<String, &PathBuf> = graph
        .nodes
        .iter()
        .map(|(path, node)| (module_path(node), path))
        .collect();
    loop {
        let before = failed.len();
        modules.retain(|module: &ImageModule| {
            let path = by_module[&module.module];
            let node = graph.get_node(path).expect("node must exist in graph");
            let dropped = node
                .imports_with_member_modules()
                .any(|import| failed.contains(import));
            if dropped {
                failed.insert(path);
                left_out.push(LeftOut {
                    module: module.module.clone(),
                    reason: "it imports a file of its cycle that is left out".to_string(),
                });
            }
            !dropped
        });
        if failed.len() == before {
            break;
        }
    }
    Ok((encode_image(&target, &modules), left_out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(name: &str, source: &str) -> ImageModule {
        ImageModule {
            module: name.to_string(),
            source: source.to_string(),
            package: vec!["prism".to_string()],
            imports: vec![("prism/a".to_string(), ContentHash::of(b"a"))],
            abi_hash: ContentHash::of(source.as_bytes()),
            abi: vec![10],
            headers: vec![11, 12],
            definitions: vec![13],
            initializers: vec![14, 15, 16],
            summary: vec![1, 2, 3],
            records: vec![(ContentHash::of(b"r"), vec![4, 5])],
            unit: vec![6, 7, 8, 9],
            links: encode_link_requirements(["prism/a::f", "prism/b::C", "prism/a::C"]),
        }
    }

    fn leak(bytes: Vec<u8>) -> &'static [u8] {
        Box::leak(bytes.into_boxed_slice())
    }

    #[test]
    fn an_image_of_two_modules_round_trips() {
        let modules = [module("prism/z", "z"), module("prism/b", "b")];
        let image = LibraryImage::parse(leak(encode_image("target", &modules))).unwrap();
        assert_eq!(image.target_identity(), "target");
        assert!(image.is_for("target") && !image.is_for("other"));
        assert_eq!(image.modules().collect::<Vec<_>>(), ["prism/b", "prism/z"]);
        for written in &modules {
            let entry = image.entry(&written.module).unwrap();
            assert_eq!(entry.module, written.module);
            assert_eq!(entry.source, written.source.as_bytes());
            assert_eq!(entry.imports, [(&b"prism/a"[..], ContentHash::of(b"a"))]);
            assert_eq!(entry.abi_hash, written.abi_hash);
            assert_eq!(entry.package(), Some(written.package.clone()));
            assert_eq!(entry.abi, &written.abi[..]);
            assert_eq!(entry.headers, &written.headers[..]);
            assert_eq!(entry.definitions, &written.definitions[..]);
            assert_eq!(entry.initializers, &written.initializers[..]);
            assert_eq!(entry.summary, &written.summary[..]);
            assert_eq!(entry.to_module().as_ref(), Some(written));
            assert_eq!(entry.records, [(ContentHash::of(b"r"), &[4u8, 5][..])]);
            assert_eq!(entry.unit, &written.unit[..]);
            let groups = entry.link_requirements().unwrap();
            let read: Vec<(&[u8], Vec<&[u8]>)> = groups
                .iter()
                .map(|group| (group.module, group.names().unwrap()))
                .collect();
            assert_eq!(
                read,
                [
                    (
                        &b"prism/a"[..],
                        vec![&b"prism/a::C"[..], &b"prism/a::f"[..]]
                    ),
                    (&b"prism/b"[..], vec![&b"prism/b::C"[..]]),
                ]
            );
        }
        let (b, z) = (
            image.entry("prism/b").unwrap(),
            image.entry("prism/z").unwrap(),
        );
        assert_ne!(b.key, z.key);
    }

    #[test]
    fn a_missing_module_has_no_entry() {
        let image =
            LibraryImage::parse(leak(encode_image("target", &[module("prism/b", "b")]))).unwrap();
        assert!(image.entry("prism/a").is_none());
        assert!(image.entry("prism/c").is_none());
    }

    #[test]
    fn a_truncated_or_other_version_image_is_no_image() {
        let bytes = encode_image("target", &[module("prism/b", "b"), module("prism/c", "c")]);
        for length in 0..bytes.len() {
            let image = LibraryImage::parse(leak(bytes[..length].to_vec()));
            // A cut inside the last body leaves a header whose index runs past the end.
            assert!(image.is_none(), "a prefix of {} bytes was read", length);
        }
        let mut other = bytes.clone();
        other[MAGIC.len()] ^= 1;
        assert!(LibraryImage::parse(leak(other)).is_none());
        assert!(LibraryImage::parse(leak(Vec::new())).is_none());
    }
}
