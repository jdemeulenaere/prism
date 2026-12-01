//! Type ids at link and across reloads (D14 of `uniform-words`): the id a descriptor that asks
//! for one is given when its unit is defined, fresh or decoded from its encoding, what the
//! runtime's registry publishes for it, and what a reload keeps.
//!
//! No type of the language asks for an id yet, so each test plays a unit that defines a value
//! class over a 32-bit value: an artifact holding one type descriptor, listed among its
//! `type_ids`. The registry is the process's, and the tests of this file run together, so each
//! test has fingerprints of its own.

use cranelift_codegen::binemit::Reloc;
use cranelift_module::Linkage;
use prism_codegen::artifact::{
    DataContents, DataObject, Declaration, Relocation, RelocationTarget,
};
use prism_codegen::{Linker, Program, UnitArtifact};
use prism_runtime::type_registry::{descriptor, type_id};
use prism_runtime::word_layout::{id_of, tag, FIRST_ASSIGNED_ID};
use prism_runtime::{TypeDescriptor, NO_CYCLE_FLAG};
use std::mem::{offset_of, size_of};

const NAME: &str = "demo::Meters";

/// A fingerprint no other test of the process uses: the test's name, then `variant`.
fn fingerprint(test: &str, variant: u8) -> [u8; 32] {
    let mut bytes = [0u8; 32];
    assert!(test.len() < 31);
    bytes[..test.len()].copy_from_slice(test.as_bytes());
    bytes[31] = variant;
    bytes
}

/// The symbol of the descriptor the artifact of `unit` defines.
fn descriptor_symbol(unit: &str) -> String {
    format!("{}#type({})", unit, NAME)
}

/// The artifact of a unit `unit` that defines one type descriptor, of a type named
/// `demo::Meters` over 4 bytes whose fingerprint is `fingerprint`, and asks for its id: the
/// record as a unit emits it, with a tag word of 0 and its name's address as a relocation.
fn artifact(unit: &str, fingerprint: [u8; 32]) -> UnitArtifact {
    let record = TypeDescriptor {
        flags: NO_CYCLE_FLAG,
        ..TypeDescriptor::new(NAME, 4, 4, fingerprint)
    };
    // SAFETY: a `TypeDescriptor` is `repr(C)` without padding, so each of its bytes is
    // initialized.
    let mut bytes = unsafe {
        std::slice::from_raw_parts(
            (&record as *const TypeDescriptor).cast::<u8>(),
            size_of::<TypeDescriptor>(),
        )
    }
    .to_vec();
    // The name's address is the relocation's to write.
    bytes[offset_of!(TypeDescriptor, name)..][..8].fill(0);
    let symbol = descriptor_symbol(unit);
    let text = format!("{}#text", unit);
    let data = |name: &str| Declaration::Data {
        name: name.to_string(),
        linkage: Linkage::Local,
        writable: false,
        tls: false,
    };
    UnitArtifact {
        declarations: vec![data(&symbol), data(&text)],
        functions: Vec::new(),
        data: vec![
            DataObject {
                name: symbol.clone(),
                alignment: Some(8),
                contents: DataContents::Bytes(bytes),
                relocations: vec![Relocation {
                    offset: offset_of!(TypeDescriptor, name) as u32,
                    kind: Reloc::Abs8,
                    addend: 0,
                    target: RelocationTarget::Data(text.clone()),
                }],
            },
            DataObject {
                name: text,
                alignment: None,
                contents: DataContents::Bytes(NAME.as_bytes().to_vec()),
                relocations: Vec::new(),
            },
        ],
        values: Vec::new(),
        type_ids: vec![symbol],
        type_claims: Vec::new(),
        layouts: Vec::new(),
        offset_cells: Vec::new(),
        base_cells: Vec::new(),
        sized_descriptors: Vec::new(),
        trace_tables: Vec::new(),
    }
}

/// The tag word in the bytes `artifact` holds for its descriptor.
fn tag_in_artifact(artifact: &UnitArtifact) -> u32 {
    let DataContents::Bytes(bytes) = &artifact.data[0].contents else {
        panic!("the descriptor has bytes");
    };
    let tag = &bytes[offset_of!(TypeDescriptor, tag)..][..4];
    u32::from_le_bytes(tag.try_into().unwrap())
}

/// The program of `units`, each defined in one linker in order.
fn link(units: &[(&str, &UnitArtifact)]) -> Program {
    let mut linker = Linker::new().expect("a linker");
    for (unit, artifact) in units {
        linker
            .define_artifact(unit, artifact)
            .unwrap_or_else(|error| panic!("{}", error));
    }
    linker.link().unwrap_or_else(|error| panic!("{}", error))
}

/// The descriptor a load defined at `address`.
///
/// # Safety
///
/// The load's module must still be mapped.
unsafe fn loaded(address: usize) -> &'static TypeDescriptor {
    &*(address as *const TypeDescriptor)
}

/// Prepares the reload of `unit` from `artifact` into `program`, applies it and settles it.
/// Returns the descriptors the reload published.
fn reload(program: &mut Program, unit: &str, artifact: &UnitArtifact) -> Vec<(u32, usize)> {
    let mut linker = program.live().linker().expect("a linker");
    linker
        .define_artifact(unit, artifact)
        .unwrap_or_else(|error| panic!("{}", error));
    let prepared = linker.prepare().unwrap_or_else(|error| panic!("{}", error));
    let descriptors = prepared.descriptors();
    let writes = program.live_mut().hold(prepared);
    writes.apply();
    program.live_mut().settle(true);
    descriptors
}

/// code-generation: "The same fingerprint in two units": one fingerprint has one id whatever
/// unit describes it, the id is written into what is loaded, and never into an artifact.
#[test]
fn the_same_fingerprint_in_two_units() {
    let meters = fingerprint("same-fingerprint", 1);
    let other = fingerprint("same-fingerprint", 2);
    let artifacts = [
        artifact("a", meters),
        artifact("b", meters),
        artifact("c", other),
    ];
    let encoded: Vec<Vec<u8>> = artifacts
        .iter()
        .map(|artifact| artifact.encode().expect("the artifact is cacheable"))
        .collect();
    let program = link(&[
        ("a", &artifacts[0]),
        ("b", &artifacts[1]),
        ("c", &artifacts[2]),
    ]);
    let published = program.live().published_descriptors().to_vec();
    assert_eq!(published.len(), 3);
    // SAFETY: the program is live, so its module is mapped.
    let tags: Vec<u32> = published
        .iter()
        .map(|(_, address)| unsafe { loaded(*address) }.tag)
        .collect();
    assert_eq!(tags[0], tags[1], "one fingerprint, one tag");
    assert_ne!(tags[0], tags[2]);
    for ((type_id, address), tag_word) in published.iter().zip(&tags) {
        assert!(*type_id >= FIRST_ASSIGNED_ID);
        assert_eq!(*tag_word, *type_id << 2 | 1);
        assert_eq!(*tag_word, tag(*type_id));
        assert_eq!(id_of(*tag_word), *type_id);
        // SAFETY: as above.
        let record = unsafe { loaded(*address) };
        // The rest of the record is the artifact's, with its relocation applied.
        assert_eq!(record.name(), NAME);
        assert_eq!((record.size, record.alignment), (4, 4));
        assert_eq!(record.flags, NO_CYCLE_FLAG);
    }
    assert_eq!(published[0].0, type_id(&meters));
    assert_eq!(published[2].0, type_id(&other));
    // SAFETY: as above.
    unsafe {
        assert_eq!(loaded(published[0].1).fingerprint, meters);
        assert_eq!(loaded(published[2].1).fingerprint, other);
    }
    // The artifacts are what they were: the same bytes, with tag words of 0.
    for (artifact, before) in artifacts.iter().zip(&encoded) {
        assert_eq!(tag_in_artifact(artifact), 0);
        assert_eq!(&artifact.encode().unwrap(), before);
        let decoded = UnitArtifact::decode(before).expect("the encoding decodes");
        assert_eq!(&decoded, artifact);
        assert_eq!(tag_in_artifact(&decoded), 0);
    }
    // The two units of one type encode alike but for their symbols: no id is in either.
    assert_eq!(encoded[0].len(), encoded[1].len());
}

/// code-generation: "A cached unit gets its id like a fresh one": an encoded artifact holds no
/// id, so a process that has numbered other types first gives the unit's type the id it has
/// there.
#[test]
fn a_cached_unit_gets_its_id_like_a_fresh_one() {
    let meters = fingerprint("cached-unit", 0);
    let encoded = artifact("a", meters).encode().expect("cacheable");
    // The process has seen 100 other types before this unit is loaded.
    for other in 1..=100 {
        type_id(&fingerprint("cached-unit", other));
    }
    let decoded = UnitArtifact::decode(&encoded).expect("the encoding decodes");
    assert_eq!(tag_in_artifact(&decoded), 0);
    let program = link(&[("a", &decoded)]);
    let (given, address) = program.live().published_descriptors()[0];
    assert_eq!(given, type_id(&meters));
    assert!(given > 115, "{}", given);
    // SAFETY: the program is live.
    assert_eq!(unsafe { loaded(address) }.tag, tag(given));
    // A fresh artifact of the same type, in another program of the process: the same id.
    let fresh = link(&[("a", &artifact("a", meters))]);
    let (again, fresh_address) = fresh.live().published_descriptors()[0];
    assert_eq!(again, given);
    // SAFETY: the program is live.
    assert_eq!(unsafe { loaded(fresh_address) }.tag, tag(given));
}

/// An artifact whose descriptor already holds a tag, or that lists something that is no
/// descriptor, is refused: an id never comes from an artifact.
#[test]
fn an_artifact_that_holds_a_tag_is_refused() {
    let define = |artifact: &UnitArtifact| {
        let mut linker = Linker::new().expect("a linker");
        linker
            .define_artifact("a", artifact)
            .map_err(|error| error.to_string())
    };
    let mut tagged = artifact("a", fingerprint("refused", 0));
    if let DataContents::Bytes(bytes) = &mut tagged.data[0].contents {
        bytes[offset_of!(TypeDescriptor, tag)..][..4].copy_from_slice(&tag(16).to_le_bytes());
    }
    let error = define(&tagged).expect_err("a tag in an artifact");
    assert!(error.contains("already has a tag"), "{}", error);

    let mut short = artifact("a", fingerprint("refused", 1));
    short.type_ids = vec!["a#text".to_string()];
    let error = define(&short).expect_err("not a descriptor");
    assert!(error.contains("is not a type descriptor"), "{}", error);

    let mut missing = artifact("a", fingerprint("refused", 2));
    missing.type_ids = vec!["a#type(demo::Feet)".to_string()];
    let error = define(&missing).expect_err("no such data object");
    assert!(error.contains("a#type(demo::Feet)"), "{}", error);
    // None of them was given an id's row.
    assert!(descriptor(type_id(&fingerprint("refused", 0))).is_none());
}

/// code-generation: "A program retracts its descriptors": the registry gives a load's
/// descriptor while the program lives, and nothing once its modules are freed.
#[test]
fn a_program_retracts_its_descriptors() {
    let meters = fingerprint("retracts", 0);
    let unit = artifact("a", meters);
    let program = link(&[("a", &unit)]);
    let given = type_id(&meters);
    let (published, address) = program.live().published_descriptors()[0];
    assert_eq!(published, given);
    let record = descriptor(given).expect("a published descriptor");
    assert_eq!(record as usize, address);
    // SAFETY: the program is live.
    assert_eq!(unsafe { &*record }.fingerprint, meters);
    drop(program);
    assert!(descriptor(given).is_none());
    // Linked again: the same id, published again.
    let again = link(&[("a", &unit)]);
    assert_eq!(again.live().published_descriptors()[0].0, given);
    assert!(descriptor(given).is_some());
    // Two programs of one type: the row follows the load made current last, and the first
    // program's end leaves it alone.
    let second = link(&[("a", &unit)]);
    let second_address = second.live().published_descriptors()[0].1;
    assert_eq!(descriptor(given).unwrap() as usize, second_address);
    drop(again);
    assert_eq!(descriptor(given).unwrap() as usize, second_address);
    drop(second);
    assert!(descriptor(given).is_none());
}

/// hot-reload: "An unchanged type keeps its id": the reload's descriptor has the tag of the
/// first load's, and the registry follows the load that is current.
#[test]
fn an_unchanged_type_keeps_its_id() {
    let meters = fingerprint("unchanged-type", 0);
    let mut program = link(&[("a", &artifact("a", meters))]);
    let given = type_id(&meters);
    let first = descriptor(given).expect("the first load's descriptor");

    let mut linker = program.live().linker().expect("a linker");
    linker
        .define_artifact("a", &artifact("a", meters))
        .expect("the reload is defined");
    let prepared = linker.prepare().expect("the reload is prepared");
    let pending = prepared.descriptors();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].0, given);
    assert_ne!(pending[0].1, first as usize);
    // Prepared, then held for the program thread: the registry still gives the first load's.
    assert_eq!(descriptor(given), Some(first));
    let writes = program.live_mut().hold(prepared);
    assert_eq!(descriptor(given), Some(first));
    writes.apply();
    program.live_mut().settle(true);
    let second = descriptor(given).expect("the reload's descriptor");
    assert_eq!(second as usize, pending[0].1);
    // SAFETY: the program keeps both modules mapped.
    unsafe {
        assert_eq!((*second).tag, tag(given));
        // The first load's descriptor is still readable, for the values that point at it.
        assert_eq!((*first).tag, tag(given));
        assert_eq!((*first).fingerprint, meters);
        assert_eq!((*first).name(), NAME);
    }
    assert_eq!(program.live().published_descriptors().len(), 2);
    drop(program);
    assert!(descriptor(given).is_none());
}

/// hot-reload: "A changed type gets another id": a definition that changed has another
/// fingerprint, so another id, and the old id keeps the descriptor it had.
#[test]
fn a_changed_type_gets_another_id() {
    let before = fingerprint("changed-type", 0);
    let after = fingerprint("changed-type", 1);
    let mut program = link(&[("a", &artifact("a", before))]);
    let old = type_id(&before);
    let first = descriptor(old).expect("the first load's descriptor");
    let published = reload(&mut program, "a", &artifact("a", after));
    let new = type_id(&after);
    assert_ne!(new, old);
    assert_eq!(published, [(new, descriptor(new).unwrap() as usize)]);
    // SAFETY: the program keeps both modules mapped.
    unsafe {
        assert_eq!((*descriptor(new).unwrap()).tag, tag(new));
        assert_eq!((*descriptor(new).unwrap()).fingerprint, after);
        // A word tagged before the reload reads as before it.
        assert_eq!(descriptor(old), Some(first));
        assert_eq!((*first).tag, tag(old));
        assert_eq!((*first).fingerprint, before);
    }
    // A second reload back to the first definition: its old id again, repointed.
    let again = reload(&mut program, "a", &artifact("a", before));
    assert_eq!(again[0].0, old);
    assert_eq!(descriptor(old).unwrap() as usize, again[0].1);
    assert_ne!(again[0].1, first as usize);
    drop(program);
    assert!(descriptor(old).is_none() && descriptor(new).is_none());
}

/// hot-reload: "A reload that is not applied publishes nothing": dropped after it was
/// prepared, or withdrawn after it was held.
#[test]
fn a_reload_that_is_not_applied_publishes_nothing() {
    let meters = fingerprint("not-applied", 0);
    let mut program = link(&[("a", &artifact("a", meters))]);
    let given = type_id(&meters);
    let first = descriptor(given).expect("the first load's descriptor");
    let prepare = |program: &Program| {
        let mut linker = program.live().linker().expect("a linker");
        linker
            .define_artifact("a", &artifact("a", meters))
            .expect("the reload is defined");
        linker.prepare().expect("the reload is prepared")
    };
    let prepared = prepare(&program);
    assert_eq!(prepared.descriptors()[0].0, given);
    assert_eq!(descriptor(given), Some(first));
    drop(prepared);
    assert_eq!(descriptor(given), Some(first));
    // Held for the program thread, then withdrawn before the program applied it.
    let prepared = prepare(&program);
    let writes = program.live_mut().hold(prepared);
    assert_eq!(descriptor(given), Some(first));
    drop(writes);
    program.live_mut().settle(false);
    assert_eq!(descriptor(given), Some(first));
    assert_eq!(program.live().published_descriptors().len(), 1);
    // A program that ends with a reload it applied and the session never settled: the row is
    // cleared with the module it points into.
    let prepared = prepare(&program);
    let pending = prepared.descriptors()[0].1;
    let writes = program.live_mut().hold(prepared);
    writes.apply();
    assert_eq!(descriptor(given).unwrap() as usize, pending);
    drop(program);
    assert!(descriptor(given).is_none());
}

/// The variable that makes [`two_processes_that_number_types_differently`] play one process:
/// its value is the order in which that process defines the two units.
const ORDER_VARIABLE: &str = "PRISM_TYPE_ID_TEST_ORDER";

/// What one process of [`two_processes_that_number_types_differently`] prints: the encoded
/// artifacts of the two units, after they were linked, and the tag words their descriptors
/// were loaded with.
fn define_in_order(order: &str) {
    let meters = artifact("a", fingerprint("two-processes", 1));
    let seconds = artifact("b", fingerprint("two-processes", 2));
    let units: [(&str, &UnitArtifact); 2] = match order {
        "forward" => [("a", &meters), ("b", &seconds)],
        _ => [("b", &seconds), ("a", &meters)],
    };
    let program = link(&units);
    let hex =
        |bytes: Vec<u8>| -> String { bytes.iter().map(|byte| format!("{:02x}", byte)).collect() };
    // The test harness has written the test's name on the line.
    println!();
    println!("artifact a {}", hex(meters.encode().expect("cacheable")));
    println!("artifact b {}", hex(seconds.encode().expect("cacheable")));
    for ((unit, _), (_, address)) in units.iter().zip(program.live().published_descriptors()) {
        // SAFETY: the program is live, so its module is mapped.
        println!("tag {} {}", unit, unsafe { loaded(*address) }.tag);
    }
}

/// code-generation: "Two processes that number types differently": the registry numbers types
/// in the order a process meets them, so two processes that load the same two units in
/// opposite orders give the two types each other's ids, and the artifacts, which are what a
/// build cache holds, are the same bytes in both.
#[test]
fn two_processes_that_number_types_differently() {
    if let Ok(order) = std::env::var(ORDER_VARIABLE) {
        return define_in_order(&order);
    }
    // Each process runs this test alone, so its registry has seen no other fingerprint.
    let run = |order: &str| -> Vec<String> {
        let output = std::process::Command::new(std::env::current_exe().expect("this test"))
            .args([
                "--exact",
                "two_processes_that_number_types_differently",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(ORDER_VARIABLE, order)
            .output()
            .expect("the test runs as a child process");
        assert!(output.status.success(), "{:?}", output);
        let lines: Vec<String> = String::from_utf8(output.stdout)
            .expect("text")
            .lines()
            .filter(|line| line.starts_with("artifact ") || line.starts_with("tag "))
            .map(str::to_string)
            .collect();
        assert_eq!(lines.len(), 4, "{:?}", lines);
        lines
    };
    let line = |lines: &[String], prefix: &str| -> String {
        let found = lines.iter().find(|line| line.starts_with(prefix));
        found
            .unwrap_or_else(|| panic!("no line {}", prefix))
            .clone()
    };
    let tag_of = |lines: &[String], unit: &str| -> u32 {
        let text = line(lines, &format!("tag {} ", unit));
        text.rsplit(' ').next().unwrap().parse().expect("a tag")
    };
    let (forward, backward) = (run("forward"), run("backward"));
    // The artifacts hold no id: the same bytes whatever the process numbered first.
    for unit in ["artifact a ", "artifact b "] {
        assert_eq!(line(&forward, unit), line(&backward, unit));
    }
    // The ids are each process's own: the unit defined first got the first id.
    let (first, second) = (tag(FIRST_ASSIGNED_ID), tag(FIRST_ASSIGNED_ID + 1));
    assert_eq!(
        (tag_of(&forward, "a"), tag_of(&forward, "b")),
        (first, second)
    );
    assert_eq!(
        (tag_of(&backward, "a"), tag_of(&backward, "b")),
        (second, first)
    );
}

/// code-generation: "Two types forged to collide" (D7 of `interfaces-and-inheritance`): two
/// artifacts whose claims give one id two names fail the link of the second, which names both.
#[test]
fn two_types_forged_to_collide() {
    let id = 0x7357_c011_1de0_0001;
    let mut first = artifact("forged_a", fingerprint("forged_a", 1));
    first.type_claims = vec![(id, "a::First".to_string())];
    let mut second = artifact("forged_b", fingerprint("forged_b", 2));
    second.type_claims = vec![(id, "b::Second".to_string())];
    let mut linker = Linker::new().expect("a linker");
    linker
        .define_artifact("forged_a", &first)
        .unwrap_or_else(|error| panic!("{}", error));
    let error = match linker.define_artifact("forged_b", &second) {
        Ok(()) => panic!("two names claimed one id"),
        Err(error) => error.to_string(),
    };
    assert!(
        error.contains("a::First") && error.contains("b::Second") && error.contains("rename"),
        "{}",
        error
    );
    // The same name claims its id again, as a reload of its unit does.
    let mut again = artifact("forged_c", fingerprint("forged_c", 3));
    again.type_claims = vec![(id, "a::First".to_string())];
    linker
        .define_artifact("forged_c", &again)
        .unwrap_or_else(|error| panic!("{}", error));
}
