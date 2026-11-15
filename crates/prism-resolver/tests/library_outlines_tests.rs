//! The outlines of the bundled library's files, taken from an outline cache (D5 of
//! `packages-and-imports`). A process keeps them once it has them, so this file holds one test
//! and is a process of its own: nothing has outlined the library before it runs.

use prism_ast::Visibility;
use prism_parser::{Outline, OutlineKind, OutlinedDeclaration};
use prism_resolver::{library_key, DependencyGraph, OutlineCache, SourceStore};
use std::cell::{Cell, RefCell};
use std::path::Path;

/// An outline cache that holds nothing but the library's outlines, and counts what it is
/// asked.
#[derive(Default)]
struct LibraryOutlines {
    outlines: RefCell<Option<Vec<Outline>>>,
    reads: Cell<usize>,
    writes: Cell<usize>,
    held: Cell<bool>,
}

impl OutlineCache for LibraryOutlines {
    fn read(&self, _files: &[(&str, &str)]) -> Option<Vec<Outline>> {
        None
    }

    fn write(&self, _files: &[(&str, &str)], _outlines: &[&Outline]) {}

    fn read_library(&self, _files: &[(&str, usize)]) -> Option<Vec<Outline>> {
        self.reads.set(self.reads.get() + 1);
        let outlines = self.outlines.borrow().clone();
        self.held.set(outlines.is_some());
        outlines
    }

    fn write_library(&self, _files: &[(&str, usize)], outlines: &[&Outline]) {
        self.writes.set(self.writes.get() + 1);
        *self.outlines.borrow_mut() =
            Some(outlines.iter().map(|outline| (*outline).clone()).collect());
        self.held.set(true);
    }

    fn holds_library(&self) -> bool {
        self.held.get()
    }
}

fn graph(entry: &Path, cache: &LibraryOutlines) -> DependencyGraph {
    DependencyGraph::from_entries_cached(
        &[entry],
        &mut SourceStore::new(),
        prism_library::Library::bundled(),
        Some(cache),
    )
    .unwrap_or_else(|error| panic!("{:?}", error))
}

/// build-cache: "The library's indexes are built from the recorded outlines". The recorded
/// outline of `kotlin/io/Console` is given a declaration its source does not have: a file that
/// mentions the name then depends on that file, which only an index built from the entry
/// gives. A cache that holds the outlines is asked nothing more, and one that lacks them is
/// given them by the next build, whatever the process already knows.
#[test]
fn the_library_s_indexes_are_built_from_the_recorded_outlines() {
    let library = prism_library::Library::bundled();
    let mut outlines: Vec<Outline> = library
        .modules()
        .iter()
        .map(|module| prism_parser::outline(&module.source).expect("a library file outlines"))
        .collect();
    let console = library
        .modules()
        .iter()
        .position(|module| module.path == "kotlin/io/Console")
        .expect("the library has the file");
    outlines[console].declarations.push(OutlinedDeclaration {
        name: "printline".to_string(),
        kind: OutlineKind::Function,
        receiver: None,
        context: None,
        visibility: Visibility::Public,
    });

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("prism_library_outlines_{}", nanos));
    std::fs::create_dir_all(&root).unwrap();
    let entry = prism_resolver::absolute_path(&root.join("main.prism"));
    std::fs::write(&entry, "fun main() { printline(1) }\n").unwrap();

    let recorded = LibraryOutlines::default();
    *recorded.outlines.borrow_mut() = Some(outlines.clone());
    let built = graph(&entry, &recorded);
    assert!(
        built
            .get_node(&entry)
            .expect("the entry")
            .dependencies
            .contains(&library_key("kotlin/io/Console")),
        "the index of 'kotlin.io' came from the recorded outlines"
    );
    assert_eq!((recorded.reads.get(), recorded.writes.get()), (1, 0));
    graph(&entry, &recorded);
    assert_eq!(
        (recorded.reads.get(), recorded.writes.get()),
        (1, 0),
        "a cache that holds the outlines is asked nothing more"
    );

    let empty = LibraryOutlines::default();
    graph(&entry, &empty);
    assert_eq!((empty.reads.get(), empty.writes.get()), (1, 1));
    assert_eq!(
        empty.outlines.borrow().as_ref(),
        Some(&outlines),
        "a cache that lacks the outlines is given the ones the process has"
    );
    graph(&entry, &empty);
    assert_eq!((empty.reads.get(), empty.writes.get()), (1, 1));
    std::fs::remove_dir_all(&root).ok();
}
