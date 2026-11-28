use super::*;

/// A record as `prism::__private::record` writes it.
pub(crate) fn record(
    rust_name: &str,
    prism_name: &str,
    symbol: &str,
    parameters: &[(&str, ForeignType)],
    result: ForeignType,
) -> Vec<u8> {
    let mut body = Vec::new();
    for text in [rust_name, prism_name, symbol] {
        body.push(text.len() as u8);
        body.extend_from_slice(text.as_bytes());
    }
    body.push(parameters.len() as u8);
    for (name, ty) in parameters {
        body.push(name.len() as u8);
        body.extend_from_slice(name.as_bytes());
        body.push(*ty as u8);
    }
    body.push(result as u8);
    let mut bytes = RECORD_MAGIC.to_vec();
    bytes.push(RECORD_VERSION);
    bytes.extend_from_slice(&(body.len() as u16).to_le_bytes());
    bytes.extend_from_slice(&body);
    bytes
}

fn greet() -> Vec<u8> {
    record(
        "greet",
        "greet",
        "prism_export_core__greet",
        &[("name", ForeignType::String)],
        ForeignType::String,
    )
}

fn add_all() -> Vec<u8> {
    record(
        "add_all",
        "addAll",
        "prism_export_core__add_all",
        &[
            ("firstValue", ForeignType::Int),
            ("second", ForeignType::Long),
        ],
        ForeignType::Long,
    )
}

#[test]
fn records_are_read_and_sorted() {
    let mut section = greet();
    section.extend_from_slice(&[0, 0, 0]);
    section.extend_from_slice(&add_all());
    let module = BindingModule::new(parse_records(&section).unwrap()).unwrap();
    let names: Vec<&str> = module
        .items
        .iter()
        .map(|item| item.prism_name.as_str())
        .collect();
    assert_eq!(names, ["addAll", "greet"]);
    assert_eq!(
        module.declarations(),
        "public fun addAll(firstValue: Int, second: Long): Long\n\
         public fun greet(name: String): String\n"
    );
    assert_eq!(module.item("greet").unwrap().record, greet());
    assert_eq!(
        module.item("greet").unwrap().record_symbol(),
        "prism_record_core__greet"
    );
}

#[test]
fn the_prism_source_calls_each_shim() {
    let module = BindingModule::new(parse_records(&greet()).unwrap()).unwrap();
    let source = module.prism_source();
    assert!(source.contains(
        "@TrackCaller private external fun prism_export_core__greet(name: &String): String\n"
    ));
    assert!(source.contains(
        "@TrackCaller public fun greet(name: String): String = prism_export_core__greet(name)\n"
    ));
}

/// compilation-and-abi: "A malformed record".
#[test]
fn a_malformed_record() {
    let mut newer = greet();
    newer[3] = RECORD_VERSION + 1;
    let error = parse_records(&newer).unwrap_err();
    assert!(error.0.contains("format version"), "{}", error);
    let short = greet();
    assert!(parse_records(&short[..short.len() - 2]).is_err());
    assert!(parse_records(b"XYZ\x01\x00\x00").is_err());
    let mut unknown = greet();
    let last = unknown.len() - 1;
    unknown[last] = 99;
    assert!(parse_records(&unknown)
        .unwrap_err()
        .0
        .contains("unknown type"));
}

#[test]
fn two_items_of_one_name_and_keywords_are_refused() {
    let mut section = greet();
    section.extend_from_slice(&record(
        "greet_",
        "greet",
        "prism_export_core__greet_",
        &[],
        ForeignType::Unit,
    ));
    let error = BindingModule::new(parse_records(&section).unwrap()).unwrap_err();
    assert!(error.0.contains("both 'greet'"), "{}", error);
    let keyword = record(
        "when",
        "when",
        "prism_export_core__when",
        &[],
        ForeignType::Unit,
    );
    let error = BindingModule::new(parse_records(&keyword).unwrap()).unwrap_err();
    assert!(error.0.contains("keyword"), "{}", error);

    // Duplicate parameter names after camelCase/wildcard conversion.
    let duplicate_params = record(
        "collide",
        "collide",
        "prism_export_core__collide",
        &[("p0", ForeignType::Int), ("p0", ForeignType::Int)],
        ForeignType::Unit,
    );
    let error = BindingModule::new(parse_records(&duplicate_params).unwrap()).unwrap_err();
    assert!(
        error.0.contains("duplicate parameter name 'p0'"),
        "{}",
        error
    );

    // Empty function name (e.g. `pub fn ___()`) and digit-leading name (e.g. `pub fn _1foo()`).
    for (rust_name, prism_name) in [("___", ""), ("_1foo", "1foo")] {
        let invalid = record(
            rust_name,
            prism_name,
            &format!("prism_export_core__{}", rust_name),
            &[],
            ForeignType::Unit,
        );
        let error = BindingModule::new(parse_records(&invalid).unwrap()).unwrap_err();
        assert!(
            error.0.contains("not a valid Prism identifier"),
            "{}",
            error
        );
    }

    // Invalid parameter name (e.g. `_1x: i32` -> `1x`).
    let invalid_param = record(
        "bad_param",
        "badParam",
        "prism_export_core__bad_param",
        &[("1x", ForeignType::Int)],
        ForeignType::Unit,
    );
    let error = BindingModule::new(parse_records(&invalid_param).unwrap()).unwrap_err();
    assert!(
        error.0.contains("not a valid Prism identifier"),
        "{}",
        error
    );
}

/// rust-interop: "An unrelated new function" and "A changed signature", at the level of the
/// hash a file takes.
#[test]
fn a_file_takes_the_hashes_of_the_items_it_names() {
    let one = BindingModule::new(parse_records(&greet()).unwrap()).unwrap();
    let mut section = greet();
    section.extend_from_slice(&add_all());
    let two = BindingModule::new(parse_records(&section).unwrap()).unwrap();
    let source = "fun main() { println(greet(\"Ada\")) }";
    let names = identifiers(source);
    let named = |name: &str| names.contains(name);
    assert_eq!(one.hash_for(named), two.hash_for(named));
    let changed = record(
        "greet",
        "greet",
        "prism_export_core__greet",
        &[
            ("name", ForeignType::String),
            ("loud", ForeignType::Boolean),
        ],
        ForeignType::String,
    );
    let three = BindingModule::new(parse_records(&changed).unwrap()).unwrap();
    assert_ne!(one.hash_for(named), three.hash_for(named));
}

#[test]
fn identifiers_skip_numbers_and_punctuation() {
    let names = identifiers("val x1 = greet(2L) + _y // é z9");
    for name in ["val", "x1", "greet", "_y", "z9"] {
        assert!(names.contains(name), "{}", name);
    }
    assert!(!names.contains("2L") && !names.contains("L"));
}

/// D8 of `rust-packages`: reading a binding record of 1,000 items, sorting it and making its
/// Prism source, linear. Run with `cargo test --release -p prism-bindings -- --ignored
/// --nocapture`; it prints the time per item.
#[test]
#[ignore]
fn a_record_of_a_thousand_items_is_read_in_linear_time() {
    let section = |count: usize| {
        let mut section = Vec::new();
        for index in 0..count {
            let name = format!("function_{}", index);
            section.extend(record(
                &name,
                &format!("function{}", index),
                &format!("prism_export_core__{}", name),
                &[("text", ForeignType::String), ("count", ForeignType::Int)],
                ForeignType::Long,
            ));
        }
        section
    };
    let per_item = |count: usize| {
        let bytes = section(count);
        let start = std::time::Instant::now();
        let rounds = 20;
        for _ in 0..rounds {
            let module = BindingModule::new(parse_records(&bytes).unwrap()).unwrap();
            std::hint::black_box(module.prism_source());
        }
        start.elapsed().as_secs_f64() * 1e6 / (rounds * count) as f64
    };
    let (small, large) = (per_item(100), per_item(1_000));
    println!(
        "binding record: {:.2} µs an item at 100 items, {:.2} at 1,000",
        small, large
    );
    assert!(large < small * 3.0, "reading a record is not linear");
}
