//! The differential generator of `strings-as-objects`: random programs over Kotlin's `String`,
//! whose output an oracle written here computes over `Vec<u16>`, Kotlin's UTF-16 units,
//! independently of the compiler and of the runtime's generalized UTF-8.
//!
//! A program declares `val` and `var` string locals and prints expressions over them:
//! literals mixing ASCII, Latin, Greek, Cyrillic, CJK and characters outside the basic plane
//! (some written as two `\u` escapes), concatenations and templates (which join the halves of a
//! pair cut apart), substrings, `take` and `drop` cutting through pairs, case mappings,
//! `replace`, `repeat`, padding, trimming, the parts around a delimiter, strings passed through
//! `Any` and lists, `if` expressions, characters read by index and their codes, lengths,
//! searches, comparisons (`compareTo`'s difference, `<`, `==`, `!=`, `ignoreCase`), hash codes,
//! `for` loops over a string's units, and `+=`. Each statement's value is computed when it is
//! generated, so every index the program uses is in range for the value it has then.
//!
//! The oracle prints a lone surrogate as U+FFFD, as `prism` does ("A surrogate prints as the
//! replacement character"); Kotlin on the JVM prints `?` for one, so a check against `kotlinc`
//! compares the other lines. Every program runs under `prism run --check-allocations`, so a
//! string that leaks or is freed twice fails it.
//!
//! A fixed set of seeds runs in the suite. `PRISM_FUZZ_SECONDS=<n>` runs new seeds for `n`
//! seconds instead, from `PRISM_FUZZ_SEED` (default: the time); `PRISM_FUZZ_PROGRAMS=<n>`
//! changes the size of the fixed set; `PRISM_FUZZ_ONE=<seed>` prints one program and what the
//! oracle expects of it; `PRISM_STRING_KOTLIN=<file>` writes the programs of the run as one
//! Kotlin file and the oracle's output beside it. A failure names its seed and leaves its
//! program under the test's temporary directory.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type Units = Vec<u16>;

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

/// The characters literals are made of: none whose one-unit case mapping differs from Java's
/// simple one (no `İ`, no final sigma, no Greek with a subscript iota), so that `ignoreCase`
/// and the case mappings have one answer.
const ALPHABET: &[char] = &[
    'a', 'b', 'c', 'A', 'B', 'x', 'X', '0', '7', ' ', '-', '/', '.', ':', 'é', 'É', 'ö', 'Ö', 'ß',
    'ﬁ', 'α', 'Α', 'д', 'Д', '中', '文', '🚀', '😀', '𐐀', '𐐨', '\t', '\u{a0}', '\u{3000}', '٣',
    '+',
];

/// Kotlin's whitespace (`Char.isWhitespace()`).
fn is_whitespace(unit: u16) -> bool {
    matches!(unit, 9..=13 | 28..=32 | 0xA0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000)
}

/// The one-unit uppercase of a unit, the unit itself when its mapping is not one unit.
fn upper_unit(unit: u16) -> u16 {
    one_unit(unit, |c| c.to_uppercase().collect())
}

fn lower_unit(unit: u16) -> u16 {
    one_unit(unit, |c| c.to_lowercase().collect())
}

fn one_unit(unit: u16, map: impl Fn(char) -> Vec<char>) -> u16 {
    match char::from_u32(u32::from(unit)) {
        Some(c) => match map(c).as_slice() {
            [m] if (*m as u32) < 0x10000 => *m as u16,
            _ => unit,
        },
        None => unit,
    }
}

/// Kotlin's `Char.equals(other, ignoreCase = true)`.
fn units_match(a: u16, b: u16, ignore_case: bool) -> bool {
    if a == b {
        return true;
    }
    if !ignore_case {
        return false;
    }
    let (ua, ub) = (upper_unit(a), upper_unit(b));
    ua == ub || lower_unit(ua) == lower_unit(ub)
}

/// Values of the other built-in types appended to a string or put in a template, as the code that
/// writes them and the text Kotlin gives them.
const SCALAR_PARTS: &[(&str, &str)] = &[
    ("7", "7"),
    ("-12", "-12"),
    ("5L", "5"),
    ("true", "true"),
    ("false", "false"),
    ("'q'", "q"),
    ("'é'", "é"),
    ("1.5", "1.5"),
    ("-0.25", "-0.25"),
    ("100.0", "100.0"),
    ("1.0E10", "1.0E10"),
    ("0.001", "0.001"),
    ("1.0E-5", "1.0E-5"),
];

/// Whether a text holds a surrogate that is not half of a pair.
fn has_lone_surrogate(units: &[u16]) -> bool {
    char::decode_utf16(units.iter().copied()).any(|item| item.is_err())
}

/// A literal that writes `units`, every unit outside printable ASCII as a `\u` escape (a pair as
/// two, which the lexer joins); `units` must hold no lone surrogate.
fn escaped_literal(units: &[u16]) -> Text {
    let mut code = String::from("\"");
    for unit in units {
        match *unit {
            0x20..=0x7E
                if *unit != u16::from(b'"')
                    && *unit != u16::from(b'\\')
                    && *unit != u16::from(b'$') =>
            {
                code.push(char::from(*unit as u8))
            }
            _ => {
                let _ = write!(code, "\\u{:04X}", unit);
            }
        }
    }
    code.push('"');
    Text {
        code,
        value: units.to_vec(),
    }
}

/// The JVM's `regionMatches(true, ...)` over two regions of equal length (`compareToCIImpl`):
/// units that differ are compared again as the scalars they belong to inside their region.
fn regions_match_ignoring_case(a: &[u16], b: &[u16]) -> bool {
    fn scalar(region: &[u16], index: usize) -> (u32, bool) {
        let unit = region[index];
        let join = |high: u16, low: u16| {
            0x10000 + ((u32::from(high) - 0xD800) << 10) + (u32::from(low) - 0xDC00)
        };
        let high = |u: u16| (0xD800..0xDC00).contains(&u);
        let low = |u: u16| (0xDC00..0xE000).contains(&u);
        if low(unit) && index > 0 && high(region[index - 1]) {
            return (join(region[index - 1], unit), false);
        }
        if high(unit) && index + 1 < region.len() && low(region[index + 1]) {
            return (join(unit, region[index + 1]), true);
        }
        (u32::from(unit), false)
    }
    fn one(code: u32, upper: bool) -> u32 {
        match char::from_u32(code) {
            Some(c) => {
                let mapped: Vec<char> = if upper {
                    c.to_uppercase().collect()
                } else {
                    c.to_lowercase().collect()
                };
                match mapped.as_slice() {
                    [m] => *m as u32,
                    _ => code,
                }
            }
            None => code,
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if units_match(a[i], b[j], true) {
            i += 1;
            j += 1;
            continue;
        }
        let ((x, pair_x), (y, pair_y)) = (scalar(a, i), scalar(b, j));
        let (ux, uy) = (one(x, true), one(y, true));
        if ux != uy && one(ux, false) != one(uy, false) {
            return false;
        }
        i += 1 + usize::from(pair_x);
        j += 1 + usize::from(pair_y);
    }
    true
}

/// The full case mapping of a text, scalar by scalar, a lone surrogate unchanged.
fn change_case(units: &[u16], upper: bool) -> Units {
    let mut out = Vec::new();
    for item in char::decode_utf16(units.iter().copied()) {
        match item {
            Ok(c) => {
                let mapped: String = if upper {
                    c.to_uppercase().collect()
                } else {
                    c.to_lowercase().collect()
                };
                out.extend(mapped.encode_utf16());
            }
            Err(error) => out.push(error.unpaired_surrogate()),
        }
    }
    out
}

/// What `println` prints for a text: lone surrogates as U+FFFD.
fn printed(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

fn index_of(text: &[u16], needle: &[u16], from: i64, ignore_case: bool) -> i32 {
    let length = text.len() as i64;
    let from = from.max(0);
    if from > length {
        return if needle.is_empty() { length as i32 } else { -1 };
    }
    let mut index = from;
    while index + needle.len() as i64 <= length {
        let at = index as usize;
        let region = &text[at..at + needle.len()];
        let found = if ignore_case {
            regions_match_ignoring_case(needle, region)
        } else {
            needle == region
        };
        if found {
            return index as i32;
        }
        index += 1;
    }
    -1
}

/// Kotlin's `lastIndexOf(needle)`, the JVM's from `lastIndex`: so an empty needle is found at
/// the last index, not at the length, and not at all in an empty text.
fn last_index_of(text: &[u16], needle: &[u16]) -> i32 {
    let mut index = (text.len() as i64 - needle.len() as i64).min(text.len() as i64 - 1);
    while index >= 0 {
        let at = index as usize;
        if text[at..at + needle.len()] == *needle {
            return index as i32;
        }
        index -= 1;
    }
    -1
}

fn replace(text: &[u16], old: &[u16], new: &[u16]) -> Units {
    let mut occurrence = index_of(text, old, 0, false);
    if occurrence < 0 {
        return text.to_vec();
    }
    let step = old.len().max(1);
    let mut out = Vec::new();
    let mut i = 0usize;
    loop {
        let at = occurrence as usize;
        out.extend_from_slice(&text[i..at]);
        out.extend_from_slice(new);
        i = at + old.len();
        if at >= text.len() {
            break;
        }
        occurrence = index_of(text, old, (at + step) as i64, false);
        if occurrence <= 0 {
            break;
        }
    }
    out.extend_from_slice(&text[i..]);
    out
}

/// Kotlin's `String.compareTo`: the difference of the first units that differ, else of the
/// lengths.
fn compare(a: &[u16], b: &[u16]) -> i32 {
    for (x, y) in a.iter().zip(b) {
        if x != y {
            return i32::from(*x) - i32::from(*y);
        }
    }
    a.len() as i32 - b.len() as i32
}

fn hash(units: &[u16]) -> i32 {
    units.iter().fold(0i32, |h, unit| {
        h.wrapping_mul(31).wrapping_add(i32::from(*unit))
    })
}

fn to_int(units: &[u16]) -> Option<i32> {
    // The JVM's `Character.digit(c, 10)` for the digits of the alphabet: ASCII and Arabic-Indic.
    let digit = |unit: u16| match unit {
        0x30..=0x39 => Some(i64::from(unit - 0x30)),
        0x660..=0x669 => Some(i64::from(unit - 0x660)),
        _ => None,
    };
    let (negative, digits) = match units.first()? {
        0x2D => (true, &units[1..]),
        0x2B => (false, &units[1..]),
        _ => (false, units),
    };
    if digits.is_empty() {
        return None;
    }
    let mut value: i64 = 0;
    for unit in digits {
        value = value * 10 + digit(*unit)?;
        if value > 1 << 31 {
            return None;
        }
    }
    i32::try_from(if negative { -value } else { value }).ok()
}

/// A string expression: its Prism (and Kotlin) text and its value.
struct Text {
    code: String,
    value: Units,
}

struct Variable {
    name: String,
    value: Units,
    mutable: bool,
}

struct Generator {
    rng: Rng,
    variables: Vec<Variable>,
    body: String,
    expected: Vec<String>,
    names: usize,
}

impl Generator {
    fn literal(&mut self) -> Text {
        let length = self.rng.below(7);
        self.literal_of(length)
    }

    /// A literal of at most two characters, for a needle or a delimiter.
    fn literal_short(&mut self) -> Text {
        let length = self.rng.below(3);
        self.literal_of(length)
    }

    fn literal_of(&mut self, length: usize) -> Text {
        let mut code = String::from("\"");
        let mut value = Units::new();
        for _ in 0..length {
            let c = ALPHABET[self.rng.below(ALPHABET.len())];
            let mut buffer = [0u16; 2];
            let units = c.encode_utf16(&mut buffer);
            value.extend_from_slice(units);
            if (c as u32) >= 0x10000 && self.rng.chance(30) {
                // A pair written as two escapes, which the lexer joins.
                for unit in units.iter() {
                    let _ = write!(code, "\\u{:04X}", unit);
                }
            } else if c == '\t' {
                code.push_str("\\t");
            } else if (c as u32) < 0x20 || c == '\u{a0}' || c == '\u{3000}' {
                let _ = write!(code, "\\u{:04X}", c as u32);
            } else {
                code.push(c);
            }
        }
        code.push('"');
        Text { code, value }
    }

    fn variable(&mut self) -> Option<Text> {
        if self.variables.is_empty() {
            return None;
        }
        let v = &self.variables[self.rng.below(self.variables.len())];
        Some(Text {
            code: v.name.clone(),
            value: v.value.clone(),
        })
    }

    fn leaf(&mut self) -> Text {
        if self.rng.chance(60) {
            if let Some(text) = self.variable() {
                return text;
            }
        }
        self.literal()
    }

    fn string(&mut self, depth: usize) -> Text {
        if depth == 0 || self.rng.chance(25) {
            return self.leaf();
        }
        let a = self.string(depth - 1);
        let length = a.value.len();
        match self.rng.below(19) {
            0 => {
                let b = self.string(depth - 1);
                let mut value = a.value.clone();
                value.extend_from_slice(&b.value);
                Text {
                    code: format!("({} + {})", a.code, b.code),
                    value,
                }
            }
            1 => {
                let b = self.string(depth - 1);
                let n = self.rng.below(100) as i32 - 50;
                let mut value: Units = "<".encode_utf16().collect();
                value.extend_from_slice(&a.value);
                value.extend("|".encode_utf16());
                value.extend(n.to_string().encode_utf16());
                value.extend_from_slice(&b.value);
                value.extend(">".encode_utf16());
                Text {
                    code: format!("\"<${{{}}}|${{{}}}${{{}}}>\"", a.code, n, b.code),
                    value,
                }
            }
            2 => {
                let start = self.rng.below(length + 1);
                let end = start + self.rng.below(length - start + 1);
                Text {
                    code: format!("{}.substring({}, {})", a.code, start, end),
                    value: a.value[start..end].to_vec(),
                }
            }
            3 => {
                let n = self.rng.below(length + 3);
                let cut = n.min(length);
                match self.rng.below(4) {
                    0 => Text {
                        code: format!("{}.take({})", a.code, n),
                        value: a.value[..cut].to_vec(),
                    },
                    1 => Text {
                        code: format!("{}.drop({})", a.code, n),
                        value: a.value[cut..].to_vec(),
                    },
                    2 => Text {
                        code: format!("{}.takeLast({})", a.code, n),
                        value: a.value[length - cut..].to_vec(),
                    },
                    _ => Text {
                        code: format!("{}.dropLast({})", a.code, n),
                        value: a.value[..length - cut].to_vec(),
                    },
                }
            }
            4 => Text {
                code: format!("{}.uppercase()", a.code),
                value: change_case(&a.value, true),
            },
            5 => Text {
                code: format!("{}.lowercase()", a.code),
                value: change_case(&a.value, false),
            },
            6 => {
                let old = self.literal_short();
                let new = self.literal();
                Text {
                    code: format!("{}.replace({}, {})", a.code, old.code, new.code),
                    value: replace(&a.value, &old.value, &new.value),
                }
            }
            7 => {
                let n = self.rng.below(4);
                Text {
                    code: format!("{}.repeat({})", a.code, n),
                    value: a.value.repeat(n),
                }
            }
            8 => {
                let start = a
                    .value
                    .iter()
                    .position(|u| !is_whitespace(*u))
                    .unwrap_or(length);
                let end = a
                    .value
                    .iter()
                    .rposition(|u| !is_whitespace(*u))
                    .map_or(start, |end| end + 1);
                Text {
                    code: format!("{}.trim()", a.code),
                    value: a.value[start..end.max(start)].to_vec(),
                }
            }
            9 => {
                let width = self.rng.below(length + 4);
                let pad = width.saturating_sub(length);
                let start = self.rng.chance(50);
                let mut value = Units::new();
                if !start {
                    value.extend_from_slice(&a.value);
                }
                value.extend(std::iter::repeat_n(u16::from(b'*'), pad));
                if start {
                    value.extend_from_slice(&a.value);
                }
                Text {
                    code: format!(
                        "{}.{}({}, '*')",
                        a.code,
                        if start { "padStart" } else { "padEnd" },
                        width
                    ),
                    value,
                }
            }
            10 => {
                let delimiter = self.literal_short();
                let index = index_of(&a.value, &delimiter.value, 0, false);
                let before = self.rng.chance(50);
                let value = if index < 0 {
                    a.value.clone()
                } else if before {
                    a.value[..index as usize].to_vec()
                } else {
                    a.value[index as usize + delimiter.value.len()..].to_vec()
                };
                Text {
                    code: format!(
                        "{}.{}({})",
                        a.code,
                        if before {
                            "substringBefore"
                        } else {
                            "substringAfter"
                        },
                        delimiter.code
                    ),
                    value,
                }
            }
            11 => {
                let b = self.string(depth - 1);
                let condition = self.rng.chance(50);
                let value = if condition {
                    a.value.clone()
                } else {
                    b.value.clone()
                };
                Text {
                    code: format!(
                        "(if ({}.length {} {}) {} else {})",
                        a.code,
                        if condition { ">=" } else { "<" },
                        length,
                        a.code,
                        b.code
                    ),
                    value,
                }
            }
            12 => {
                let b = self.string(depth - 1);
                let first = self.rng.chance(50);
                Text {
                    code: format!(
                        "listOf({}, {})[{}]",
                        a.code,
                        b.code,
                        if first { 0 } else { 1 }
                    ),
                    value: if first { a.value } else { b.value },
                }
            }
            13 => Text {
                code: format!("(pass({}) as String)", a.code),
                value: a.value,
            },
            14 if length > 0 => {
                let i = self.rng.below(length);
                Text {
                    code: format!("{}[{}].toString()", a.code, i),
                    value: vec![a.value[i]],
                }
            }
            15 => Text {
                code: format!("{}.toString()", a.code),
                value: a.value,
            },
            // `String + Any?` and template parts of every built-in type.
            17 => {
                let (code, text) = SCALAR_PARTS[self.rng.below(SCALAR_PARTS.len())];
                let mut value = a.value.clone();
                value.extend(text.encode_utf16());
                Text {
                    code: if self.rng.chance(50) {
                        format!("({} + {})", a.code, code)
                    } else {
                        format!("\"${{{}}}${{{}}}\"", a.code, code)
                    },
                    value,
                }
            }
            // A string as the subject of a `when`, against its own text written as a literal.
            18 => {
                let b = self.string(depth - 1);
                let c = self.string(depth - 1);
                let same = self.rng.chance(50) && !has_lone_surrogate(&a.value);
                let pattern = if same {
                    escaped_literal(&a.value)
                } else {
                    self.literal()
                };
                let matched = same || a.value == pattern.value;
                Text {
                    code: format!(
                        "(when ({}) {{ {} -> {}\n        else -> {} }})",
                        a.code, pattern.code, b.code, c.code
                    ),
                    value: if matched { b.value } else { c.value },
                }
            }
            _ => {
                let b = self.string(depth - 1);
                let mut value = a.value.clone();
                value.extend_from_slice(&b.value);
                Text {
                    code: format!("\"${{{}}}${{{}}}\"", a.code, b.code),
                    value,
                }
            }
        }
    }

    fn line(&mut self, code: String, expected: String) {
        let _ = writeln!(self.body, "    println({})", code);
        self.expected.push(expected);
    }

    fn statement(&mut self) {
        match self.rng.below(10) {
            0 | 1 => {
                let text = self.string(3);
                let name = format!("s{}", self.names);
                self.names += 1;
                let mutable = self.rng.chance(40);
                let _ = writeln!(
                    self.body,
                    "    {} {} = {}",
                    if mutable { "var" } else { "val" },
                    name,
                    text.code
                );
                self.variables.push(Variable {
                    name,
                    value: text.value,
                    mutable,
                });
            }
            2 => {
                let mutable: Vec<usize> = (0..self.variables.len())
                    .filter(|i| self.variables[*i].mutable)
                    .collect();
                if mutable.is_empty() {
                    return;
                }
                let target = mutable[self.rng.below(mutable.len())];
                let text = self.string(2);
                let name = self.variables[target].name.clone();
                if self.rng.chance(50) {
                    let _ = writeln!(self.body, "    {} += {}", name, text.code);
                    self.variables[target].value.extend_from_slice(&text.value);
                } else {
                    let _ = writeln!(self.body, "    {} = {}", name, text.code);
                    self.variables[target].value = text.value;
                }
            }
            3 | 4 => {
                let text = self.string(3);
                let expected = printed(&text.value);
                self.line(text.code, expected);
            }
            5 => {
                let a = self.string(2);
                let (code, value) = match self.rng.below(7) {
                    0 => (format!("{}.length", a.code), a.value.len() as i32),
                    1 => {
                        let needle = self.literal_short();
                        let from = self.rng.below(4) as i64 - 1;
                        (
                            format!("{}.indexOf({}, {})", a.code, needle.code, from),
                            index_of(&a.value, &needle.value, from, false),
                        )
                    }
                    2 => {
                        let needle = self.literal_short();
                        (
                            format!("{}.lastIndexOf({})", a.code, needle.code),
                            last_index_of(&a.value, &needle.value),
                        )
                    }
                    3 => {
                        let b = self.string(2);
                        (
                            format!("{}.compareTo({})", a.code, b.code),
                            compare(&a.value, &b.value),
                        )
                    }
                    4 => (format!("{}.hashCode()", a.code), hash(&a.value)),
                    5 if !a.value.is_empty() => {
                        let i = self.rng.below(a.value.len());
                        (format!("{}[{}].code", a.code, i), i32::from(a.value[i]))
                    }
                    _ => (
                        format!("({}.toIntOrNull() ?: -1)", a.code),
                        to_int(&a.value).unwrap_or(-1),
                    ),
                };
                self.line(code, value.to_string());
            }
            6 => {
                let a = self.string(2);
                let b = if self.rng.chance(30) {
                    Text {
                        code: a.code.clone(),
                        value: a.value.clone(),
                    }
                } else {
                    self.string(2)
                };
                let (code, value) = match self.rng.below(10) {
                    0 => (format!("({} == {})", a.code, b.code), a.value == b.value),
                    // `===` on strings is rejected (D5 of `data-enum-sealed`): `!=` instead.
                    1 => (format!("({} != {})", a.code, b.code), a.value != b.value),
                    2 => (
                        format!("({} < {})", a.code, b.code),
                        compare(&a.value, &b.value) < 0,
                    ),
                    3 => (
                        format!("{}.startsWith({})", a.code, b.code),
                        a.value.starts_with(&b.value),
                    ),
                    4 => (
                        format!("{}.endsWith({})", a.code, b.code),
                        a.value.ends_with(&b.value),
                    ),
                    5 => (
                        format!("{}.contains({}, ignoreCase = true)", a.code, b.code),
                        index_of(&a.value, &b.value, 0, true) >= 0,
                    ),
                    6 => (
                        format!("{}.equals({}, ignoreCase = true)", a.code, b.code),
                        a.value.len() == b.value.len()
                            && regions_match_ignoring_case(&a.value, &b.value),
                    ),
                    8 => (
                        format!("{}.startsWith({}, ignoreCase = true)", a.code, b.code),
                        a.value.len() >= b.value.len()
                            && regions_match_ignoring_case(&a.value[..b.value.len()], &b.value),
                    ),
                    9 => {
                        let (ao, bo) = (self.rng.below(4), self.rng.below(4));
                        let n = self.rng.below(5);
                        let inside = ao + n <= a.value.len() && bo + n <= b.value.len();
                        (
                            format!(
                                "{}.regionMatches({}, {}, {}, {}, ignoreCase = true)",
                                a.code, ao, b.code, bo, n
                            ),
                            inside
                                && regions_match_ignoring_case(
                                    &a.value[ao..ao + n],
                                    &b.value[bo..bo + n],
                                ),
                        )
                    }
                    _ => (
                        format!("(pass({}) == pass({}))", a.code, b.code),
                        a.value == b.value,
                    ),
                };
                self.line(code, value.to_string());
            }
            7 => {
                let a = self.string(2);
                let name = format!("n{}", self.names);
                self.names += 1;
                let _ = writeln!(
                    self.body,
                    "    var {} = 0\n    for (c in {}) {{\n        {} = {} * 31 + c.code\n    }}",
                    name, a.code, name, name
                );
                let value = a.value.iter().fold(0i32, |n, unit| {
                    n.wrapping_mul(31).wrapping_add(i32::from(*unit))
                });
                self.line(name, value.to_string());
            }
            _ => {
                let a = self.string(2);
                let blank = a.value.iter().all(|u| is_whitespace(*u));
                self.line(format!("{}.isBlank()", a.code), blank.to_string());
            }
        }
    }
}

struct Program {
    body: String,
    expected: Vec<String>,
}

fn program(seed: u64) -> Program {
    let mut generator = Generator {
        rng: Rng::new(seed),
        variables: Vec::new(),
        body: String::new(),
        expected: Vec::new(),
        names: 0,
    };
    let count = 8 + generator.rng.below(16);
    for _ in 0..count {
        generator.statement();
    }
    Program {
        body: generator.body,
        expected: generator.expected,
    }
}

const IMPORTS: &str = "import /prism/collections/list\nimport /prism/collections/list_of\n\
    import /prism/core\nimport /prism/text/case\nimport /prism/text/index_of\n\
    import /prism/text/is_blank\nimport /prism/text/pad\nimport /prism/text/replace\n\
    import /prism/text/starts_with\nimport /prism/text/substring\n\
    import /prism/text/substring_before\nimport /prism/text/to_number\nimport /prism/text/trim\n";

const HELPERS: &str = "fun pass(x: Any): Any = x\n";

fn prism_source(program: &Program) -> String {
    format!("{}{}fun main() {{\n{}}}\n", IMPORTS, HELPERS, program.body)
}

fn unique_temp_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "prism_string_programs_{}_{}_{}",
        name,
        nanos,
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn check_seed(seed: u64, root: &Path, cache: &Path) -> Result<(), String> {
    let program = program(seed);
    let source = prism_source(&program);
    let directory = root.join(format!("seed-{}", seed));
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("main.prism"), &source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .current_dir(&directory)
        .env("PRISM_CACHE", cache)
        .args(["run", "--check-allocations", "main.prism"])
        .output()
        .expect("failed to execute prism CLI");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let actual: Vec<&str> = stdout.lines().collect();
    let problem = if output.status.code() != Some(0) {
        Some(format!("status {:?}", output.status.code()))
    } else if !stderr.is_empty() {
        Some("something on stderr".to_string())
    } else if actual.len() != program.expected.len() {
        Some(format!(
            "{} lines, expected {}",
            actual.len(),
            program.expected.len()
        ))
    } else {
        actual
            .iter()
            .zip(&program.expected)
            .enumerate()
            .find(|(_, (line, want))| **line != want.as_str())
            .map(|(number, (line, want))| {
                format!("line {} is `{}`, expected `{}`", number + 1, line, want)
            })
    };
    match problem {
        None => {
            let _ = fs::remove_dir_all(&directory);
            Ok(())
        }
        Some(problem) => Err(format!(
            "seed {}: {}\n  stderr:\n{}\n  the program is {}",
            seed,
            problem,
            stderr
                .lines()
                .take(12)
                .map(|line| format!("    {}", line))
                .collect::<Vec<_>>()
                .join("\n"),
            directory.join("main.prism").display()
        )),
    }
}

fn check_seeds(seeds: Vec<u64>, deadline: Option<Instant>) -> (usize, Vec<String>) {
    let root = unique_temp_dir("run");
    let queue = Arc::new(Mutex::new(seeds.into_iter()));
    let tally = Arc::new(Mutex::new((0usize, Vec::new())));
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let handles: Vec<_> = (0..workers)
        .map(|worker| {
            let (queue, tally) = (Arc::clone(&queue), Arc::clone(&tally));
            let root = root.clone();
            std::thread::spawn(move || {
                let cache = root.join(format!("cache-{}", worker));
                loop {
                    if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                        break;
                    }
                    let Some(seed) = queue.lock().unwrap().next() else {
                        break;
                    };
                    let result = check_seed(seed, &root, &cache);
                    let mut tally = tally.lock().unwrap();
                    tally.0 += 1;
                    if let Err(failure) = result {
                        tally.1.push(failure);
                    }
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    let tally = std::mem::take(&mut *tally.lock().unwrap());
    if tally.1.is_empty() {
        let _ = fs::remove_dir_all(&root);
    }
    tally
}

fn seeds_and_deadline() -> (Vec<u64>, Option<Instant>) {
    match std::env::var("PRISM_FUZZ_SECONDS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
    {
        Some(seconds) => {
            let first = std::env::var("PRISM_FUZZ_SEED")
                .ok()
                .and_then(|seed| seed.parse::<u64>().ok())
                .unwrap_or_else(|| {
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap()
                        .as_secs()
                });
            println!("string programs: seeds from {} for {} s", first, seconds);
            (
                (first..first + 10_000_000).collect(),
                Some(Instant::now() + Duration::from_secs(seconds)),
            )
        }
        None => {
            let count = std::env::var("PRISM_FUZZ_PROGRAMS")
                .ok()
                .and_then(|count| count.parse::<u64>().ok())
                .unwrap_or(200);
            ((1..=count).collect(), None)
        }
    }
}

/// strings: Kotlin's text, end to end. Each generated program prints what the oracle, which
/// follows Kotlin's rules over UTF-16 units, computes.
#[test]
fn string_programs_print_what_kotlin_computes() {
    let (seeds, deadline) = seeds_and_deadline();
    if let Ok(path) = std::env::var("PRISM_STRING_KOTLIN") {
        write_kotlin(&seeds[..seeds.len().min(2000)], Path::new(&path));
        return;
    }
    let (checked, failures) = check_seeds(seeds, deadline);
    println!("string programs: {} programs checked", checked);
    assert!(
        failures.is_empty(),
        "{} of {} programs differ from the oracle:\n{}",
        failures.len(),
        checked,
        failures.join("\n")
    );
}

/// One seed: `PRISM_FUZZ_ONE=<seed>` prints its program and what the oracle expects.
#[test]
fn one_string_program() {
    let Some(seed) = std::env::var("PRISM_FUZZ_ONE")
        .ok()
        .and_then(|seed| seed.parse::<u64>().ok())
    else {
        return;
    };
    let program = program(seed);
    println!("{}", prism_source(&program));
    for line in &program.expected {
        println!("> {}", line);
    }
}

/// The programs of `seeds` as one Kotlin file, `main` running each after a line naming its
/// seed, and the oracle's output beside it (`<file>.expected`).
fn write_kotlin(seeds: &[u64], path: &Path) {
    let mut kotlin = String::from(HELPERS);
    let mut expected = String::new();
    let mut main = String::from("fun main() {\n");
    for &seed in seeds {
        let program = program(seed);
        let _ = writeln!(kotlin, "fun program{}() {{\n{}}}\n", seed, program.body);
        let _ = writeln!(
            main,
            "    println(\"seed {}\")\n    program{}()",
            seed, seed
        );
        let _ = writeln!(expected, "seed {}", seed);
        for line in &program.expected {
            let _ = writeln!(expected, "{}", line);
        }
    }
    main.push_str("}\n");
    kotlin.push_str(&main);
    fs::write(path, kotlin).unwrap();
    fs::write(path.with_extension("expected"), expected).unwrap();
}
