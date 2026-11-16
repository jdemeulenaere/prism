//! A differential generator of data classes (D3 and D4 of `data-enum-sealed`): random data
//! classes over Kotlin's property types, whose `toString()`, `hashCode()`, `==` and `copy` an
//! oracle written here computes by Kotlin's rules, independently of the compiler's glue.
//!
//! Each program declares data classes of one to six properties drawn from `Int`, `Long`,
//! `Short`, `Byte`, `Char`, `Boolean`, `Float`, `Double`, `String`, `String?`, `Int?`,
//! `Double?`, `Any?` and a nested data class, with edge values (NaN, `-0.0`, the smallest
//! `Long`, non-ASCII text, `null`), and prints for each an object's text and hash, its equality
//! with another object that differs in at most one property, with its own `copy()`, and the
//! text of a `copy` changing one property. Every program runs under `prism run
//! --check-allocations`.
//!
//! The oracle was checked against Kotlin 2.1.10: `PRISM_DATA_CLASS_KOTLIN=<dir>` writes each
//! program as Kotlin source (the same text without the import) and the expected output beside
//! it, for `kotlinc` to compile and run. The group 9 generator of `data-enum-sealed` extends this
//! to enum classes and sealed hierarchies.
//!
//! Properties of an enum class (`Tone`, and its nullable) are drawn too (D9), and each program
//! ends with operations on its entries (`name`, `ordinal`, `compareTo`, `<`, `valueOf`, a
//! `when` over them, an entry in an `Any`). An entry's `hashCode()` is a hash of its qualified
//! name in Prism and its identity in Kotlin, which differs on every run: a class holding an
//! entry prints whether two equal objects have one hash instead of the hash itself, so no
//! line Kotlin is compared on depends on it.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// A property type the generator draws.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ty {
    Int,
    Long,
    Short,
    Byte,
    Char,
    Bool,
    Float,
    Double,
    Str,
    NullableStr,
    NullableInt,
    NullableDouble,
    Word,
    Leaf,
    Entry,
    NullableEntry,
}

const TYPES: [Ty; 16] = [
    Ty::Int,
    Ty::Long,
    Ty::Short,
    Ty::Byte,
    Ty::Char,
    Ty::Bool,
    Ty::Float,
    Ty::Double,
    Ty::Str,
    Ty::NullableStr,
    Ty::NullableInt,
    Ty::NullableDouble,
    Ty::Word,
    Ty::Leaf,
    Ty::Entry,
    Ty::NullableEntry,
];

/// The entries of the enum class `Tone` the programs declare.
const ENTRIES: [&str; 3] = ["Low", "Mid", "High"];

impl Ty {
    fn name(self) -> &'static str {
        match self {
            Ty::Int => "Int",
            Ty::Long => "Long",
            Ty::Short => "Short",
            Ty::Byte => "Byte",
            Ty::Char => "Char",
            Ty::Bool => "Boolean",
            Ty::Float => "Float",
            Ty::Double => "Double",
            Ty::Str => "String",
            Ty::NullableStr => "String?",
            Ty::NullableInt => "Int?",
            Ty::NullableDouble => "Double?",
            Ty::Word => "Any?",
            Ty::Leaf => "Leaf",
            Ty::Entry => "Tone",
            Ty::NullableEntry => "Tone?",
        }
    }
}

/// A value: its source text, its text as Kotlin prints it, its hash, and a key that two
/// values share exactly when Kotlin's `equals` says they are equal.
#[derive(Clone, Debug)]
struct Value {
    source: String,
    text: String,
    hash: i32,
    key: String,
    /// Whether the hash is Kotlin's too: not for an entry of an enum class, whose hash is its
    /// identity on the JVM.
    stable: bool,
}

/// Kotlin's hash of a string: `31 * h + unit` over its UTF-16 units.
fn string_hash(text: &str) -> i32 {
    text.encode_utf16().fold(0i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

fn double_bits(value: f64) -> u64 {
    if value.is_nan() {
        f64::NAN.to_bits()
    } else {
        value.to_bits()
    }
}

fn fold(bits: u64) -> i32 {
    (bits ^ (bits >> 32)) as i32
}

/// The doubles drawn, with their Kotlin text and source.
const DOUBLES: [(f64, &str, &str); 6] = [
    (0.0, "0.0", "0.0"),
    (-0.0, "-0.0", "-0.0"),
    (2.5, "2.5", "2.5"),
    (1.0e10, "1.0E10", "1.0E10"),
    (f64::NAN, "NaN", "(0.0 / 0.0)"),
    (-3.25, "-3.25", "-3.25"),
];

const FLOATS: [(f32, &str, &str); 4] = [
    (1.5, "1.5", "1.5f"),
    (-0.0, "-0.0", "-0.0f"),
    (0.25, "0.25", "0.25f"),
    (f32::NAN, "NaN", "(0.0f / 0.0f)"),
];

const STRINGS: [&str; 5] = ["", "a", "héllo", "a b", "🚀"];

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn double_value(index: usize) -> Value {
    let (value, text, source) = DOUBLES[index];
    Value {
        source: source.to_string(),
        text: text.to_string(),
        hash: fold(double_bits(value)),
        key: format!("d{}", double_bits(value)),
        stable: true,
    }
}

fn string_value(text: &str) -> Value {
    Value {
        source: format!("\"{}\"", text),
        text: text.to_string(),
        hash: string_hash(text),
        key: format!("s{}", text),
        stable: true,
    }
}

fn int_value(value: i64) -> Value {
    Value {
        source: if value < 0 {
            format!("({})", value)
        } else {
            value.to_string()
        },
        text: value.to_string(),
        hash: value as i32,
        key: format!("i{}", value),
        stable: true,
    }
}

const NULL: fn() -> Value = || Value {
    source: "null".to_string(),
    text: "null".to_string(),
    hash: 0,
    key: "null".to_string(),
    stable: true,
};

fn value(rng: &mut Rng, ty: Ty) -> Value {
    match ty {
        Ty::Int => int_value([0, 1, -7, 2147483647, -2147483648][rng.below(5)]),
        Ty::Short => int_value([0, 4, -4, 32767][rng.below(4)]),
        Ty::Byte => int_value([0, 3, -3, 127][rng.below(4)]),
        Ty::Long => {
            let value: i64 = [0, 2, -5, 1234567890123, i64::MIN][rng.below(5)];
            Value {
                source: if value == i64::MIN {
                    "(-9223372036854775807L - 1L)".to_string()
                } else {
                    format!("({}L)", value)
                },
                text: value.to_string(),
                hash: fold(value as u64),
                key: format!("l{}", value),
                stable: true,
            }
        }
        Ty::Char => {
            let (character, code) = [('x', 120u32), ('é', 233), ('A', 65)][rng.below(3)];
            Value {
                source: format!("'{}'", character),
                text: character.to_string(),
                hash: code as i32,
                key: format!("c{}", code),
                stable: true,
            }
        }
        Ty::Bool => {
            let value = rng.below(2) == 0;
            Value {
                source: value.to_string(),
                text: value.to_string(),
                hash: if value { 1231 } else { 1237 },
                key: format!("b{}", value),
                stable: true,
            }
        }
        Ty::Float => {
            let (value, text, source) = FLOATS[rng.below(FLOATS.len())];
            let bits = if value.is_nan() {
                f32::NAN.to_bits()
            } else {
                value.to_bits()
            };
            Value {
                source: source.to_string(),
                text: text.to_string(),
                hash: bits as i32,
                key: format!("f{}", bits),
                stable: true,
            }
        }
        Ty::Double => double_value(rng.below(DOUBLES.len())),
        Ty::Str => string_value(STRINGS[rng.below(STRINGS.len())]),
        Ty::NullableStr => {
            if rng.below(3) == 0 {
                NULL()
            } else {
                string_value(STRINGS[rng.below(STRINGS.len())])
            }
        }
        Ty::NullableInt => {
            if rng.below(3) == 0 {
                NULL()
            } else {
                value(rng, Ty::Int)
            }
        }
        Ty::NullableDouble => {
            if rng.below(3) == 0 {
                NULL()
            } else {
                double_value(rng.below(DOUBLES.len()))
            }
        }
        // A word holds an `Int`, a `String` or `null`.
        Ty::Word => match rng.below(3) {
            0 => NULL(),
            1 => value(rng, Ty::Int),
            _ => string_value(STRINGS[rng.below(STRINGS.len())]),
        },
        Ty::Entry => {
            let entry = ENTRIES[rng.below(ENTRIES.len())];
            Value {
                source: format!("Tone.{}", entry),
                text: entry.to_string(),
                hash: string_hash(&format!("Tone.{}", entry)),
                key: format!("e{}", entry),
                stable: false,
            }
        }
        Ty::NullableEntry => {
            if rng.below(3) == 0 {
                NULL()
            } else {
                value(rng, Ty::Entry)
            }
        }
        Ty::Leaf => {
            let n = value(rng, Ty::Int);
            let s = string_value(STRINGS[rng.below(STRINGS.len())]);
            Value {
                source: format!("Leaf({}, {})", n.source, s.source),
                text: format!("Leaf(n={}, s={})", n.text, s.text),
                hash: n.hash.wrapping_mul(31).wrapping_add(s.hash),
                key: format!("leaf({},{})", n.key, s.key),
                stable: true,
            }
        }
    }
}

/// One generated class: its name, its properties' types, and two objects.
struct Case {
    name: String,
    types: Vec<Ty>,
    first: Vec<Value>,
    second: Vec<Value>,
    /// The property a `copy` changes, and its new value.
    changed: (usize, Value),
}

fn hash_of(values: &[Value]) -> i32 {
    values
        .iter()
        .fold(None, |hash: Option<i32>, value| {
            Some(match hash {
                None => value.hash,
                Some(hash) => hash.wrapping_mul(31).wrapping_add(value.hash),
            })
        })
        .unwrap_or(0)
}

fn text_of(name: &str, values: &[Value]) -> String {
    let parts: Vec<String> = values
        .iter()
        .enumerate()
        .map(|(index, value)| format!("p{}={}", index, value.text))
        .collect();
    format!("{}({})", name, parts.join(", "))
}

fn equal(left: &[Value], right: &[Value]) -> bool {
    left.iter().zip(right).all(|(a, b)| a.key == b.key)
}

/// The program of `seed`: its source without the import, and the output Kotlin prints.
fn program(seed: u64) -> (String, String) {
    let mut rng = Rng(seed);
    let mut cases = Vec::new();
    for index in 0..8 {
        let count = 1 + rng.below(6);
        let types: Vec<Ty> = (0..count).map(|_| TYPES[rng.below(TYPES.len())]).collect();
        let first: Vec<Value> = types.iter().map(|ty| value(&mut rng, *ty)).collect();
        let mut second = first.clone();
        if rng.below(2) == 0 {
            let at = rng.below(count);
            second[at] = value(&mut rng, types[at]);
        }
        let at = rng.below(count);
        let changed = (at, value(&mut rng, types[at]));
        cases.push(Case {
            name: format!("D{}", index),
            types,
            first,
            second,
            changed,
        });
    }
    let mut source = String::from(
        "data class Leaf(val n: Int, val s: String)\n\nenum class Tone { Low, Mid, High }\n\n",
    );
    let mut expected = String::new();
    for case in &cases {
        let properties: Vec<String> = case
            .types
            .iter()
            .enumerate()
            .map(|(index, ty)| format!("val p{}: {}", index, ty.name()))
            .collect();
        writeln!(
            source,
            "data class {}({})",
            case.name,
            properties.join(", ")
        )
        .unwrap();
    }
    source.push_str("\nfun main() {\n");
    for case in &cases {
        let arguments = |values: &[Value]| {
            values
                .iter()
                .map(|value| value.source.clone())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let a = format!("{}({})", case.name, arguments(&case.first));
        let b = format!("{}({})", case.name, arguments(&case.second));
        writeln!(source, "    val a{} = {}", case.name, a).unwrap();
        writeln!(source, "    println(a{})", case.name).unwrap();
        // A hash of an entry is the JVM's identity hash in Kotlin (D9): such a class prints
        // whether equal objects hash alike.
        let stable = case
            .first
            .iter()
            .chain(&case.second)
            .all(|value| value.stable);
        if stable {
            writeln!(source, "    println(a{}.hashCode())", case.name).unwrap();
        } else {
            writeln!(
                source,
                "    println(a{}.hashCode() == {}.hashCode())",
                case.name, a
            )
            .unwrap();
        }
        writeln!(source, "    println(a{} == {})", case.name, b).unwrap();
        if stable {
            writeln!(source, "    println({}.hashCode())", b).unwrap();
        } else {
            writeln!(source, "    println({}.hashCode() == {}.hashCode())", b, b).unwrap();
        }
        writeln!(
            source,
            "    println(a{} == a{}.copy())",
            case.name, case.name
        )
        .unwrap();
        let (at, value) = &case.changed;
        writeln!(
            source,
            "    println(a{}.copy(p{} = {}))",
            case.name, at, value.source
        )
        .unwrap();
        let mut copied = case.first.clone();
        copied[*at] = value.clone();
        let stable = case
            .first
            .iter()
            .chain(&case.second)
            .all(|value| value.stable);
        writeln!(expected, "{}", text_of(&case.name, &case.first)).unwrap();
        if stable {
            writeln!(expected, "{}", hash_of(&case.first)).unwrap();
        } else {
            writeln!(expected, "true").unwrap();
        }
        writeln!(expected, "{}", equal(&case.first, &case.second)).unwrap();
        if stable {
            writeln!(expected, "{}", hash_of(&case.second)).unwrap();
        } else {
            writeln!(expected, "true").unwrap();
        }
        writeln!(expected, "true").unwrap();
        writeln!(expected, "{}", text_of(&case.name, &copied)).unwrap();
    }
    // Operations on entries (D9): text, order, `valueOf`, a `when`, an entry in a word.
    let (x, y) = (rng.below(ENTRIES.len()), rng.below(ENTRIES.len()));
    let (first, second) = (ENTRIES[x], ENTRIES[y]);
    writeln!(source, "    val x = Tone.{}", first).unwrap();
    writeln!(source, "    val y = Tone.valueOf(\"{}\")", second).unwrap();
    writeln!(source, "    println(\"${{x.name}} ${{x.ordinal}} $y\")").unwrap();
    writeln!(source, "    println(x.compareTo(y))").unwrap();
    writeln!(source, "    println(x < y)").unwrap();
    writeln!(source, "    println(x == y)").unwrap();
    writeln!(
        source,
        "    println(when (y) {{\n        Tone.Low -> 10\n        Tone.Mid -> 20\n        Tone.High -> 30\n    }})"
    )
    .unwrap();
    writeln!(source, "    val word: Any = x").unwrap();
    writeln!(source, "    println(word == y)").unwrap();
    writeln!(source, "    println(word is Tone)").unwrap();
    writeln!(source, "    println(Tone.entries.size)").unwrap();
    writeln!(expected, "{} {} {}", first, x, second).unwrap();
    writeln!(expected, "{}", x as i32 - y as i32).unwrap();
    writeln!(expected, "{}", x < y).unwrap();
    writeln!(expected, "{}", x == y).unwrap();
    writeln!(expected, "{}", [10, 20, 30][y]).unwrap();
    writeln!(expected, "{}", x == y).unwrap();
    writeln!(expected, "true").unwrap();
    writeln!(expected, "3").unwrap();
    source.push_str("}\n");
    (source, expected)
}

fn unique_temp_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("prism_data_classes_{}_{}", name, nanos));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn check(seed: u64, root: &Path) -> Result<(), String> {
    let (source, expected) = program(seed);
    let file = root.join(format!("seed{}.prism", seed));
    fs::write(&file, format!("import /prism/core\n\n{}", source)).unwrap();
    if let Ok(dir) = std::env::var("PRISM_DATA_CLASS_KOTLIN") {
        let dir = Path::new(&dir).join(format!("seed{}", seed));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("main.kt"), &source).unwrap();
        fs::write(dir.join("expected.txt"), &expected).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", "off")
        .args(["run", "--check-allocations"])
        .arg(&file)
        .current_dir(root)
        .output()
        .expect("failed to run prism");
    let stdout = String::from_utf8_lossy(&output.stdout);
    if output.status.code() != Some(0) || stdout != expected {
        return Err(format!(
            "seed {}: status {:?}\n--- program\n{}\n--- stderr\n{}\n--- expected\n{}\n--- actual\n{}",
            seed,
            output.status.code(),
            source,
            String::from_utf8_lossy(&output.stderr),
            expected,
            stdout
        ));
    }
    Ok(())
}

/// The fixed seeds of the suite.
#[test]
fn data_classes_match_kotlin() {
    let root = unique_temp_dir("fixed");
    let count: u64 = std::env::var("PRISM_DATA_CLASS_PROGRAMS")
        .ok()
        .and_then(|count| count.parse().ok())
        .unwrap_or(6);
    let failures: Vec<String> = (1..=count)
        .filter_map(|seed| check(seed, &root).err())
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    let _ = fs::remove_dir_all(&root);
}
