//! A differential generator of sealed hierarchies and Kotlin's `when` (D9 to D12 and D18 of
//! `data-enum-sealed`): random sealed classes and sealed interfaces, nested two levels deep,
//! whose subtypes are data classes, objects, data objects and plain classes, beside an enum
//! class, with values built, stored in variables, properties, lists and maps, passed through
//! `Any`, compared, hashed, printed, destructured, copied and matched by `when` in every form
//! the change supports: with a subject or without one, `when (val y = ...)`, as a value and as
//! a statement, with `is`, `!is`, `in`, `!in`, objects, entries, data class values, `null`,
//! guards, several conditions per branch, `else` or none when the branches cover the subject,
//! and `when`s nested in branches. An oracle written here computes every printed line by
//! Kotlin's rules, independently of the compiler.
//!
//! Every program runs under `prism run --check-allocations`. The text of a plain object or
//! class (an identity hash on the JVM, `main::Name@...` in Prism) and the hash of an enum entry
//! or of a plain object (identity on the JVM) are never printed, so every line can be compared
//! with Kotlin's.
//!
//! `PRISM_SEALED_KOTLIN=<dir>` writes each program as Kotlin (the same text without its
//! imports) to `<dir>/seed<N>/main.kt`, with the oracle's output beside it, for `kotlinc
//! -Xwhen-guards` (Kotlin 2.1 keeps guards behind that flag). `PRISM_FUZZ_SECONDS` runs seeds
//! for that long from `PRISM_FUZZ_SEED` (default: the clock); `PRISM_FUZZ_ONE_SEALED=<seed>`
//! prints one program and its expected output.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// Kotlin's hash of a string: `31 * h + unit` over its UTF-16 units.
fn string_hash(text: &str) -> i32 {
    text.encode_utf16().fold(0i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

/// The type of a data class property.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Prop {
    Int,
    Str,
    Bool,
    Tone,
    IntN,
    StrN,
    /// The nullable of the root sealed type with this declaration index.
    Ref(usize),
}

#[derive(Clone, Debug)]
enum Kind {
    Data(Vec<Prop>),
    Object,
    DataObject,
    /// `class P(val n: Int)`: equal only to itself.
    Plain,
    Sealed {
        interface: bool,
    },
}

#[derive(Clone, Debug)]
struct Decl {
    name: String,
    /// The qualified name, `R0.S2.D4`.
    path: String,
    parent: Option<usize>,
    kind: Kind,
    children: Vec<usize>,
    /// Whether the class overrides the root's `label()`.
    labels: bool,
}

/// A run-time value, as Kotlin holds it.
#[derive(Clone, Debug)]
enum Val {
    Int(i32),
    Str(String),
    Bool(bool),
    Null,
    Entry(usize),
    Data(usize, Vec<Val>),
    /// An object or a data object.
    Single(usize),
    /// A plain class's object: its declaration and its identity.
    Plain(usize, usize),
}

/// A static type.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum St {
    Decl(usize),
    DeclN(usize),
    Any,
    AnyN,
    Tone,
    ToneN,
}

/// A type named by `is`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Test {
    Decl(usize),
    Tone,
    Str,
    Int,
}

#[derive(Clone, Debug)]
enum Cond {
    Is(Test),
    NotIs(Test),
    /// A value compared with `==`: its source and model.
    Value(String, Val),
    In(String, Vec<Val>),
    NotIn(String, Vec<Val>),
    Null,
}

#[derive(Clone, Debug)]
enum Guard {
    /// `k > c`.
    K(i32),
    /// `x.pI > c` of an `Int` property.
    IntProp(usize, i32),
    /// `x.pI` of a `Boolean` property.
    BoolProp(usize),
}

/// What a branch gives: a label, then a property of the narrowed subject or a nested `when`.
#[derive(Clone, Debug)]
enum Body {
    Label(String),
    LabelProp(String, usize),
    Nested(usize, Vec<(Vec<NestedCond>, String)>, String),
}

/// A condition of a `when` nested in a branch, over a property of the narrowed subject.
#[derive(Clone, Debug)]
enum NestedCond {
    Entry(usize),
    Int(i32),
    Range(i32, i32),
    Bool(bool),
    Null,
    Is(usize),
}

#[derive(Clone, Debug)]
struct Branch {
    conds: Vec<Cond>,
    guard: Option<Guard>,
    body: Body,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Form {
    Expression,
    Statement,
    NoSubject,
    ValSubject,
}

struct WhenFn {
    name: String,
    subject: St,
    form: Form,
    branches: Vec<Branch>,
    /// The `else` branch's label, if any.
    otherwise: Option<String>,
}

const TONES: [&str; 3] = ["Low", "Mid", "High"];
const TONE_WEIGHTS: [i32; 3] = [1, 5, 9];
const STRINGS: [&str; 5] = ["a", "b", "", "héllo", "x y"];

struct Gen {
    rng: Rng,
    decls: Vec<Decl>,
    roots: Vec<usize>,
    package: String,
    /// Whether `Tone` has a property `w` and a member `heavy()`.
    tone_props: bool,
    /// The next identity of a plain object.
    identity: usize,
    /// Whether each root declares `label()`.
    labels: Vec<bool>,
}

impl Gen {
    fn is_descendant(&self, mut child: usize, ancestor: usize) -> bool {
        loop {
            if child == ancestor {
                return true;
            }
            match self.decls[child].parent {
                Some(parent) => child = parent,
                None => return false,
            }
        }
    }

    fn root_of(&self, mut decl: usize) -> usize {
        while let Some(parent) = self.decls[decl].parent {
            decl = parent;
        }
        decl
    }

    /// The concrete declarations under `decl`, itself included.
    fn leaves(&self, decl: usize) -> Vec<usize> {
        (0..self.decls.len())
            .filter(|&d| {
                !matches!(self.decls[d].kind, Kind::Sealed { .. }) && self.is_descendant(d, decl)
            })
            .collect()
    }

    /// Every declaration under `decl`, itself included.
    fn under(&self, decl: usize) -> Vec<usize> {
        (0..self.decls.len())
            .filter(|&d| self.is_descendant(d, decl))
            .collect()
    }

    fn sealed(&self) -> Vec<usize> {
        (0..self.decls.len())
            .filter(|&d| matches!(self.decls[d].kind, Kind::Sealed { .. }))
            .collect()
    }

    fn data_classes(&self) -> Vec<usize> {
        (0..self.decls.len())
            .filter(|&d| matches!(self.decls[d].kind, Kind::Data(_)))
            .collect()
    }

    // ---- Declarations ----

    fn declare(&mut self, parent: Option<usize>, kind: Kind) -> usize {
        let index = self.decls.len();
        let prefix = match kind {
            Kind::Data(_) => "D",
            Kind::Object => "O",
            Kind::DataObject => "Q",
            Kind::Plain => "P",
            Kind::Sealed { .. } if parent.is_none() => "R",
            Kind::Sealed { .. } => "S",
        };
        let name = format!("{}{}", prefix, index);
        let path = match parent {
            Some(parent) => format!("{}.{}", self.decls[parent].path, name),
            None => name.clone(),
        };
        let labels = parent.is_some() && self.rng.chance(40);
        self.decls.push(Decl {
            name,
            path,
            parent,
            kind,
            children: Vec::new(),
            labels,
        });
        if let Some(parent) = parent {
            self.decls[parent].children.push(index);
        }
        index
    }

    fn data_props(&mut self, root: usize) -> Vec<Prop> {
        let count = 1 + self.rng.below(3);
        (0..count)
            .map(|_| match self.rng.below(9) {
                0 | 1 => Prop::Int,
                2 => Prop::Str,
                3 => Prop::Bool,
                4 => Prop::Tone,
                5 => Prop::IntN,
                6 => Prop::StrN,
                _ => Prop::Ref(root),
            })
            .collect()
    }

    fn concrete(&mut self, parent: usize, root: usize) -> usize {
        let kind = match self.rng.below(10) {
            0..=4 => {
                let props = self.data_props(root);
                Kind::Data(props)
            }
            5 | 6 => Kind::Object,
            7 | 8 => Kind::DataObject,
            _ => Kind::Plain,
        };
        self.declare(Some(parent), kind)
    }

    fn hierarchy(&mut self) {
        let roots = 1 + self.rng.below(2);
        for _ in 0..roots {
            let interface = self.rng.chance(50);
            let root = self.declare(None, Kind::Sealed { interface });
            self.roots.push(root);
            let children = 2 + self.rng.below(4);
            for _ in 0..children {
                if self.rng.chance(20) {
                    // A nested sealed type: a sealed class under a class, either under an
                    // interface.
                    let nested_interface = interface && self.rng.chance(50);
                    let nested = self.declare(
                        Some(root),
                        Kind::Sealed {
                            interface: nested_interface,
                        },
                    );
                    for _ in 0..2 + self.rng.below(2) {
                        self.concrete(nested, root);
                    }
                } else {
                    self.concrete(root, root);
                }
            }
            // Every hierarchy has a data class, so that values have properties.
            if !self.decls[root..]
                .iter()
                .any(|decl| matches!(decl.kind, Kind::Data(_)))
            {
                let props = self.data_props(root);
                self.declare(Some(root), Kind::Data(props));
            }
        }
        self.labels = self.roots.iter().map(|_| self.rng.chance(50)).collect();
    }

    fn prop_type(&self, prop: Prop) -> String {
        match prop {
            Prop::Int => "Int".into(),
            Prop::Str => "String".into(),
            Prop::Bool => "Boolean".into(),
            Prop::Tone => "Tone".into(),
            Prop::IntN => "Int?".into(),
            Prop::StrN => "String?".into(),
            Prop::Ref(root) => format!("{}?", self.decls[root].path),
        }
    }

    fn root_labels(&self, decl: usize) -> bool {
        let root = self.root_of(decl);
        let index = self.roots.iter().position(|&r| r == root).unwrap();
        self.labels[index]
    }

    fn declaration(&self, decl: usize, indent: usize, out: &mut String) {
        let pad = "    ".repeat(indent);
        let d = &self.decls[decl];
        let supertype = match d.parent {
            Some(parent) => match self.decls[parent].kind {
                Kind::Sealed { interface: true } => format!(" : {}", self.decls[parent].name),
                _ => format!(" : {}()", self.decls[parent].name),
            },
            None => String::new(),
        };
        let label = if d.labels && self.root_labels(decl) {
            Some(format!("override fun label(): String = \"{}\"", d.name))
        } else {
            None
        };
        match &d.kind {
            Kind::Sealed { interface } => {
                let keyword = if *interface {
                    "sealed interface"
                } else {
                    "sealed class"
                };
                writeln!(out, "{}{} {}{} {{", pad, keyword, d.name, supertype).unwrap();
                if d.parent.is_none() && self.root_labels(decl) {
                    let open = if *interface { "" } else { "open " };
                    writeln!(
                        out,
                        "{}    {}fun label(): String = \"{}\"\n",
                        pad, open, d.name
                    )
                    .unwrap();
                }
                for (i, &child) in d.children.iter().enumerate() {
                    if i > 0 {
                        out.push('\n');
                    }
                    self.declaration(child, indent + 1, out);
                }
                writeln!(out, "{}}}", pad).unwrap();
            }
            Kind::Data(props) => {
                let params: Vec<String> = props
                    .iter()
                    .enumerate()
                    .map(|(i, &p)| format!("val p{}: {}", i, self.prop_type(p)))
                    .collect();
                write!(
                    out,
                    "{}data class {}({}){}",
                    pad,
                    d.name,
                    params.join(", "),
                    supertype
                )
                .unwrap();
                self.member_body(label, &pad, out);
            }
            Kind::Object | Kind::DataObject => {
                let keyword = if matches!(d.kind, Kind::Object) {
                    "object"
                } else {
                    "data object"
                };
                write!(out, "{}{} {}{}", pad, keyword, d.name, supertype).unwrap();
                self.member_body(label, &pad, out);
            }
            Kind::Plain => {
                write!(out, "{}class {}(val n: Int){}", pad, d.name, supertype).unwrap();
                self.member_body(label, &pad, out);
            }
        }
    }

    fn member_body(&self, member: Option<String>, pad: &str, out: &mut String) {
        match member {
            Some(member) => writeln!(out, " {{\n{}    {}\n{}}}", pad, member, pad).unwrap(),
            None => out.push('\n'),
        }
    }

    // ---- Values ----

    fn int(&mut self) -> i32 {
        self.rng.below(16) as i32 - 3
    }

    fn int_source(value: i32) -> String {
        value.to_string()
    }

    fn string(&mut self) -> String {
        self.rng.pick(&STRINGS).to_string()
    }

    /// A new value of a concrete declaration, with its source.
    fn construct(&mut self, decl: usize, depth: usize) -> (String, Val) {
        let path = self.decls[decl].path.clone();
        match self.decls[decl].kind.clone() {
            Kind::Data(props) => {
                let mut sources = Vec::new();
                let mut values = Vec::new();
                for prop in props {
                    let (source, value) = self.prop_value(prop, depth);
                    sources.push(source);
                    values.push(value);
                }
                (
                    format!("{}({})", path, sources.join(", ")),
                    Val::Data(decl, values),
                )
            }
            Kind::Object | Kind::DataObject => (path, Val::Single(decl)),
            Kind::Plain => {
                let n = self.int();
                self.identity += 1;
                (
                    format!("{}({})", path, Self::int_source(n)),
                    Val::Plain(decl, self.identity),
                )
            }
            Kind::Sealed { .. } => unreachable!("a sealed type is not constructed"),
        }
    }

    fn prop_value(&mut self, prop: Prop, depth: usize) -> (String, Val) {
        match prop {
            Prop::Int => {
                let n = self.int();
                (Self::int_source(n), Val::Int(n))
            }
            Prop::Str => {
                let s = self.string();
                (format!("\"{}\"", s), Val::Str(s))
            }
            Prop::Bool => {
                let b = self.rng.chance(50);
                (b.to_string(), Val::Bool(b))
            }
            Prop::Tone => {
                let e = self.rng.below(3);
                (format!("Tone.{}", TONES[e]), Val::Entry(e))
            }
            Prop::IntN | Prop::StrN if self.rng.chance(30) => ("null".into(), Val::Null),
            Prop::IntN => self.prop_value(Prop::Int, depth),
            Prop::StrN => self.prop_value(Prop::Str, depth),
            Prop::Ref(root) => {
                if depth >= 1 || self.rng.chance(40) {
                    ("null".into(), Val::Null)
                } else {
                    let leaves = self.leaves(root);
                    let leaf = *self.rng.pick(&leaves);
                    self.construct(leaf, depth + 1)
                }
            }
        }
    }

    /// A new value of static type `st`, with its source.
    fn value_of(&mut self, st: St) -> (String, Val) {
        match st {
            St::Decl(decl) => {
                let leaves = self.leaves(decl);
                let leaf = *self.rng.pick(&leaves);
                self.construct(leaf, 0)
            }
            St::DeclN(decl) => {
                if self.rng.chance(20) {
                    ("null".into(), Val::Null)
                } else {
                    self.value_of(St::Decl(decl))
                }
            }
            St::Any => match self.rng.below(10) {
                0 => self.value_of(St::Tone),
                1 => {
                    let n = self.int();
                    (Self::int_source(n), Val::Int(n))
                }
                2 => {
                    let s = self.string();
                    (format!("\"{}\"", s), Val::Str(s))
                }
                _ => {
                    let root = *self.rng.pick(&self.roots.clone());
                    self.value_of(St::Decl(root))
                }
            },
            St::AnyN => {
                if self.rng.chance(15) {
                    ("null".into(), Val::Null)
                } else {
                    self.value_of(St::Any)
                }
            }
            St::Tone => {
                let e = self.rng.below(3);
                (format!("Tone.{}", TONES[e]), Val::Entry(e))
            }
            St::ToneN => {
                if self.rng.chance(25) {
                    ("null".into(), Val::Null)
                } else {
                    self.value_of(St::Tone)
                }
            }
        }
    }

    fn st_source(&self, st: St) -> String {
        match st {
            St::Decl(d) => self.decls[d].path.clone(),
            St::DeclN(d) => format!("{}?", self.decls[d].path),
            St::Any => "Any".into(),
            St::AnyN => "Any?".into(),
            St::Tone => "Tone".into(),
            St::ToneN => "Tone?".into(),
        }
    }

    // ---- The oracle ----

    fn decl_of(value: &Val) -> Option<usize> {
        match value {
            Val::Data(d, _) | Val::Single(d) | Val::Plain(d, _) => Some(*d),
            _ => None,
        }
    }

    fn text(&self, value: &Val) -> Option<String> {
        Some(match value {
            Val::Int(n) => n.to_string(),
            Val::Str(s) => s.clone(),
            Val::Bool(b) => b.to_string(),
            Val::Null => "null".into(),
            Val::Entry(e) => TONES[*e].into(),
            Val::Data(d, fields) => {
                let mut parts = Vec::new();
                for (i, field) in fields.iter().enumerate() {
                    parts.push(format!("p{}={}", i, self.text(field)?));
                }
                format!("{}({})", self.decls[*d].name, parts.join(", "))
            }
            Val::Single(d) => match self.decls[*d].kind {
                Kind::DataObject => self.decls[*d].name.clone(),
                _ => return None,
            },
            Val::Plain(..) => return None,
        })
    }

    fn hash(&self, value: &Val) -> Option<i32> {
        Some(match value {
            Val::Int(n) => *n,
            Val::Str(s) => string_hash(s),
            Val::Bool(b) => {
                if *b {
                    1231
                } else {
                    1237
                }
            }
            Val::Null => 0,
            Val::Entry(_) => return None,
            Val::Data(_, fields) => {
                let mut hash = 0i32;
                for (i, field) in fields.iter().enumerate() {
                    let h = self.hash(field)?;
                    hash = if i == 0 {
                        h
                    } else {
                        hash.wrapping_mul(31).wrapping_add(h)
                    };
                }
                hash
            }
            Val::Single(d) => match self.decls[*d].kind {
                Kind::DataObject => {
                    string_hash(&format!("{}.{}", self.package, self.decls[*d].path))
                }
                _ => return None,
            },
            Val::Plain(..) => return None,
        })
    }

    fn equal(a: &Val, b: &Val) -> bool {
        match (a, b) {
            (Val::Int(x), Val::Int(y)) => x == y,
            (Val::Str(x), Val::Str(y)) => x == y,
            (Val::Bool(x), Val::Bool(y)) => x == y,
            (Val::Null, Val::Null) => true,
            (Val::Entry(x), Val::Entry(y)) => x == y,
            (Val::Data(c, xs), Val::Data(d, ys)) => {
                c == d && xs.iter().zip(ys).all(|(x, y)| Self::equal(x, y))
            }
            (Val::Single(x), Val::Single(y)) => x == y,
            (Val::Plain(_, x), Val::Plain(_, y)) => x == y,
            _ => false,
        }
    }

    /// `===`, for values that are objects in both languages.
    fn identical(a: &Val, b: &Val, a_origin: usize, b_origin: usize) -> bool {
        match (a, b) {
            (Val::Null, Val::Null) => true,
            (Val::Entry(x), Val::Entry(y)) => x == y,
            (Val::Single(x), Val::Single(y)) => x == y,
            (Val::Plain(_, x), Val::Plain(_, y)) => x == y,
            // Two data class objects are the same object only when they came from one
            // construction.
            (Val::Data(..), Val::Data(..)) => a_origin == b_origin,
            _ => false,
        }
    }

    fn is_instance(&self, value: &Val, test: Test) -> bool {
        match test {
            Test::Decl(t) => Self::decl_of(value).is_some_and(|d| self.is_descendant(d, t)),
            Test::Tone => matches!(value, Val::Entry(_)),
            Test::Str => matches!(value, Val::Str(_)),
            Test::Int => matches!(value, Val::Int(_)),
        }
    }

    fn test_source(&self, test: Test) -> String {
        match test {
            Test::Decl(d) => self.decls[d].path.clone(),
            Test::Tone => "Tone".into(),
            Test::Str => "String".into(),
            Test::Int => "Int".into(),
        }
    }

    fn assignable(&self, from: St, to: St) -> bool {
        match (from, to) {
            (_, St::AnyN) => true,
            (St::DeclN(_) | St::ToneN | St::AnyN, St::Any) => false,
            (_, St::Any) => true,
            (St::Decl(a), St::Decl(b) | St::DeclN(b)) => self.is_descendant(a, b),
            (St::DeclN(a), St::DeclN(b)) => self.is_descendant(a, b),
            (St::Tone, St::Tone | St::ToneN) => true,
            (St::ToneN, St::ToneN) => true,
            _ => false,
        }
    }

    /// Whether `==` may compare values of these static types in Kotlin: one is the other's
    /// supertype.
    fn comparable(&self, a: St, b: St) -> bool {
        let strip = |st: St| match st {
            St::DeclN(d) => St::Decl(d),
            St::AnyN => St::Any,
            St::ToneN => St::Tone,
            other => other,
        };
        let (a, b) = (strip(a), strip(b));
        self.assignable(a, b) || self.assignable(b, a)
    }

    // ---- `when` ----

    fn nullable(subject: St) -> bool {
        matches!(subject, St::DeclN(_) | St::AnyN | St::ToneN)
    }

    fn non_null(subject: St) -> St {
        match subject {
            St::DeclN(d) => St::Decl(d),
            St::AnyN => St::Any,
            St::ToneN => St::Tone,
            other => other,
        }
    }

    /// A value a branch may compare with a subject of type `subject`.
    fn condition_value(&mut self, subject: St) -> (String, Val) {
        match subject {
            St::Tone | St::ToneN => self.value_of(St::Tone),
            St::Any | St::AnyN => self.value_of(St::Any),
            St::Decl(d) | St::DeclN(d) => {
                // Objects more often than constructions, so that branches match.
                let leaves = self.leaves(d);
                let singles: Vec<usize> = leaves
                    .iter()
                    .copied()
                    .filter(|&l| matches!(self.decls[l].kind, Kind::Object | Kind::DataObject))
                    .collect();
                if !singles.is_empty() && self.rng.chance(60) {
                    let single = *self.rng.pick(&singles);
                    self.construct(single, 0)
                } else {
                    let leaf = *self.rng.pick(&leaves);
                    self.construct(leaf, 0)
                }
            }
        }
    }

    fn test_for(&mut self, subject: St) -> Test {
        match subject {
            St::Tone | St::ToneN => Test::Tone,
            St::Any | St::AnyN => match self.rng.below(8) {
                0 => Test::Tone,
                1 => Test::Str,
                2 => Test::Int,
                _ => Test::Decl(self.rng.below(self.decls.len())),
            },
            St::Decl(d) | St::DeclN(d) => {
                let under = self.under(d);
                // Rarely the subject's own type.
                let candidates: Vec<usize> = if under.len() > 1 && !self.rng.chance(5) {
                    under.into_iter().filter(|&u| u != d).collect()
                } else {
                    under
                };
                Test::Decl(*self.rng.pick(&candidates))
            }
        }
    }

    /// A list of the subject's type, nullable included: today's `List` takes an argument of
    /// its element type exactly (`contains(element: &T)`), where Kotlin's `Iterable.contains`
    /// also takes a nullable subject for a list of non-null elements.
    fn list_source(&self, element: St, sources: &[String]) -> String {
        format!(
            "listOf<{}>({})",
            self.st_source(element),
            sources.join(", ")
        )
    }

    fn condition(&mut self, subject: St) -> Cond {
        let tone = matches!(subject, St::Tone | St::ToneN);
        loop {
            match self.rng.below(12) {
                0..=3 if !tone => return Cond::Is(self.test_for(subject)),
                4 if !tone => return Cond::NotIs(self.test_for(subject)),
                5 | 6 => {
                    let count = 1 + self.rng.below(3);
                    let mut sources = Vec::new();
                    let mut values = Vec::new();
                    for _ in 0..count {
                        let (source, value) = if Self::nullable(subject) && self.rng.chance(15) {
                            ("null".to_string(), Val::Null)
                        } else {
                            self.condition_value(subject)
                        };
                        sources.push(source);
                        values.push(value);
                    }
                    let list = self.list_source(subject, &sources);
                    return if self.rng.chance(70) {
                        Cond::In(list, values)
                    } else {
                        Cond::NotIn(list, values)
                    };
                }
                7 if Self::nullable(subject) => return Cond::Null,
                8..=11 => {
                    let (source, value) = self.condition_value(subject);
                    return Cond::Value(source, value);
                }
                _ => {}
            }
        }
    }

    /// The data class a branch of these conditions narrows its subject to, if one.
    fn narrowed(&self, conds: &[Cond]) -> Option<usize> {
        match conds {
            [Cond::Is(Test::Decl(d))] if matches!(self.decls[*d].kind, Kind::Data(_)) => Some(*d),
            _ => None,
        }
    }

    fn guard(&mut self, narrowed: Option<usize>) -> Guard {
        if let Some(d) = narrowed {
            if let Kind::Data(props) = &self.decls[d].kind {
                let ints: Vec<usize> = (0..props.len())
                    .filter(|&i| props[i] == Prop::Int)
                    .collect();
                let bools: Vec<usize> = (0..props.len())
                    .filter(|&i| props[i] == Prop::Bool)
                    .collect();
                if !ints.is_empty() && self.rng.chance(50) {
                    let i = *self.rng.pick(&ints);
                    return Guard::IntProp(i, self.rng.below(8) as i32);
                }
                if !bools.is_empty() && self.rng.chance(50) {
                    return Guard::BoolProp(*self.rng.pick(&bools));
                }
            }
        }
        Guard::K(self.rng.below(5) as i32)
    }

    fn body(&mut self, label: String, narrowed: Option<usize>) -> Body {
        let Some(d) = narrowed else {
            return Body::Label(label);
        };
        let Kind::Data(props) = self.decls[d].kind.clone() else {
            return Body::Label(label);
        };
        let i = self.rng.below(props.len());
        if self.rng.chance(40) {
            return Body::LabelProp(label, i);
        }
        if !self.rng.chance(50) {
            return Body::Label(label);
        }
        // A `when` over the property, with an `else`.
        let mut branches = Vec::new();
        for b in 0..1 + self.rng.below(3) {
            let count = 1 + self.rng.below(2);
            let conds: Vec<NestedCond> = (0..count)
                .map(|_| match props[i] {
                    Prop::Tone => NestedCond::Entry(self.rng.below(3)),
                    Prop::Int | Prop::IntN => {
                        if matches!(props[i], Prop::IntN) && self.rng.chance(25) {
                            NestedCond::Null
                        } else if matches!(props[i], Prop::IntN) || self.rng.chance(50) {
                            // A range over an `Int?` property of a narrowed subject can crash
                            // Kotlin 2.1.10's JVM backend (`makeIrCallConversionToTargetClass`);
                            // Prism's answer is a fixture (`a-range-over-a-nullable-subject`).
                            NestedCond::Int(self.int())
                        } else {
                            let low = self.int();
                            NestedCond::Range(low, low + self.rng.below(5) as i32)
                        }
                    }
                    Prop::Bool => NestedCond::Bool(self.rng.chance(50)),
                    Prop::Ref(root) => {
                        if self.rng.chance(25) {
                            NestedCond::Null
                        } else {
                            let under = self.under(root);
                            NestedCond::Is(*self.rng.pick(&under))
                        }
                    }
                    Prop::Str | Prop::StrN => NestedCond::Null,
                })
                .collect();
            // A string property is only tested for `null`, which a `String` never is.
            if matches!(props[i], Prop::Str) {
                return Body::Label(label);
            }
            branches.push((conds, format!("{}n{}", label, b)));
        }
        Body::Nested(i, branches, format!("{}ne", label))
    }

    /// Branches covering every value of `decl`, a sealed type, unguarded.
    fn covering(&mut self, decl: usize, label: &mut usize) -> Vec<Branch> {
        let mut branches = Vec::new();
        for child in self.decls[decl].children.clone() {
            let conds = match self.decls[child].kind {
                Kind::Sealed { .. } if self.rng.chance(50) => {
                    branches.extend(self.covering(child, label));
                    continue;
                }
                Kind::Object | Kind::DataObject if self.rng.chance(60) => {
                    let (source, value) = self.construct(child, 0);
                    vec![Cond::Value(source, value)]
                }
                _ => vec![Cond::Is(Test::Decl(child))],
            };
            *label += 1;
            let narrowed = self.narrowed(&conds);
            let body = self.body(format!("b{}", label), narrowed);
            branches.push(Branch {
                conds,
                guard: None,
                body,
            });
        }
        branches
    }

    fn when_fn(&mut self, index: usize) -> WhenFn {
        let sealed = self.sealed();
        let subject = match self.rng.below(10) {
            0..=4 => St::Decl(*self.rng.pick(&sealed)),
            5 | 6 => St::DeclN(*self.rng.pick(&sealed)),
            7 => St::AnyN,
            8 => St::Tone,
            _ => St::ToneN,
        };
        let form = match self.rng.below(10) {
            0..=4 => Form::Expression,
            5 | 6 => Form::Statement,
            7 => Form::ValSubject,
            _ => Form::NoSubject,
        };
        let mut label = 0;
        let mut branches = Vec::new();
        let extra = 1 + self.rng.below(4);
        for _ in 0..extra {
            label += 1;
            let count = if form == Form::NoSubject {
                1
            } else {
                1 + usize::from(self.rng.chance(20))
            };
            let conds: Vec<Cond> = (0..count).map(|_| self.condition(subject)).collect();
            let narrowed = self.narrowed(&conds);
            // A guard on a branch of one condition (Kotlin 2.2 rejects one on several).
            let guard = (count == 1 && form != Form::NoSubject && self.rng.chance(30))
                .then(|| self.guard(narrowed));
            let body = self.body(format!("b{}", label), narrowed);
            branches.push(Branch { conds, guard, body });
        }
        // Without `else`, the branches cover the subject: a sealed type's subtypes or an enum's
        // entries, unguarded, mixed with the others.
        let coverable = !matches!(subject, St::Any | St::AnyN) && form != Form::NoSubject;
        let otherwise = if coverable && self.rng.chance(50) {
            let mut covering = match subject {
                St::Decl(d) | St::DeclN(d) => self.covering(d, &mut label),
                _ => (0..3)
                    .map(|e| {
                        label += 1;
                        Branch {
                            conds: vec![Cond::Value(format!("Tone.{}", TONES[e]), Val::Entry(e))],
                            guard: None,
                            body: Body::Label(format!("b{}", label)),
                        }
                    })
                    .collect(),
            };
            if Self::nullable(subject) {
                label += 1;
                covering.push(Branch {
                    conds: vec![Cond::Null],
                    guard: None,
                    body: Body::Label(format!("b{}", label)),
                });
            }
            for branch in covering {
                let at = self.rng.below(branches.len() + 1);
                branches.insert(at, branch);
            }
            None
        } else if form == Form::Statement && matches!(subject, St::AnyN) && self.rng.chance(50) {
            // A statement over `Any?` needs no `else`.
            None
        } else {
            Some("e".to_string())
        };
        // A branch that fails narrows the subject when it tests `!is T` (to `T`) or `null` (to
        // the payload): a later `in` passes the narrowed subject to today's
        // `List.contains(element: &T)`, which takes its element type exactly where Kotlin's
        // takes a subtype. Until the collections' flag day, `in` after such a branch is
        // replaced by a value.
        // The conditions of a branch are tried in order too.
        // A later `is` branch would narrow the subject a second time, to an intersection that
        // no value has (unreachable code, whose property reads Kotlin and Prism type
        // differently): such a branch reads no property.
        let (mut narrowed, mut cast) = (false, false);
        for branch in &mut branches {
            if cast {
                if let Body::LabelProp(label, _) | Body::Nested(_, _, label) = &branch.body {
                    let label = label.trim_end_matches("ne").to_string();
                    branch.body = Body::Label(label);
                }
                if matches!(branch.guard, Some(Guard::IntProp(..) | Guard::BoolProp(_))) {
                    branch.guard = Some(Guard::K(1));
                }
            }
            for cond in &mut branch.conds {
                if narrowed && matches!(cond, Cond::In(..) | Cond::NotIn(..)) {
                    let (source, value) = self.condition_value(subject);
                    *cond = Cond::Value(source, value);
                }
                narrowed |= matches!(cond, Cond::NotIs(_) | Cond::Null);
                cast |= matches!(cond, Cond::NotIs(_));
            }
        }
        WhenFn {
            name: format!("w{}", index),
            subject,
            form,
            branches,
            otherwise,
        }
    }

    fn cond_source(&self, cond: &Cond, subject: &str, no_subject: bool) -> String {
        if no_subject {
            return match cond {
                Cond::Is(t) => format!("{} is {}", subject, self.test_source(*t)),
                Cond::NotIs(t) => format!("{} !is {}", subject, self.test_source(*t)),
                Cond::Value(source, _) => format!("{} == {}", subject, source),
                Cond::In(list, _) => format!("{} in {}", subject, list),
                Cond::NotIn(list, _) => format!("{} !in {}", subject, list),
                Cond::Null => format!("{} == null", subject),
            };
        }
        match cond {
            Cond::Is(t) => format!("is {}", self.test_source(*t)),
            Cond::NotIs(t) => format!("!is {}", self.test_source(*t)),
            Cond::Value(source, _) => source.clone(),
            Cond::In(list, _) => format!("in {}", list),
            Cond::NotIn(list, _) => format!("!in {}", list),
            Cond::Null => "null".into(),
        }
    }

    fn guard_source(guard: &Guard, subject: &str) -> String {
        match guard {
            Guard::K(c) => format!("k > {}", c),
            Guard::IntProp(i, c) => format!("{}.p{} > {}", subject, i, c),
            Guard::BoolProp(i) => format!("{}.p{}", subject, i),
        }
    }

    fn nested_cond_source(&self, cond: &NestedCond) -> String {
        match cond {
            NestedCond::Entry(e) => format!("Tone.{}", TONES[*e]),
            NestedCond::Int(n) => n.to_string(),
            NestedCond::Range(a, b) => format!("in {}..{}", a, b),
            NestedCond::Bool(b) => b.to_string(),
            NestedCond::Null => "null".into(),
            NestedCond::Is(d) => format!("is {}", self.decls[*d].path),
        }
    }

    fn body_source(&self, body: &Body, subject: &str, pad: &str) -> String {
        match body {
            Body::Label(label) => format!("\"{}\"", label),
            Body::LabelProp(label, i) => format!("\"{} ${{{}.p{}}}\"", label, subject, i),
            Body::Nested(i, branches, otherwise) => {
                let mut out = format!("when ({}.p{}) {{\n", subject, i);
                for (conds, label) in branches {
                    let conds: Vec<String> =
                        conds.iter().map(|c| self.nested_cond_source(c)).collect();
                    writeln!(out, "{}        {} -> \"{}\"", pad, conds.join(", "), label).unwrap();
                }
                writeln!(out, "{}        else -> \"{}\"", pad, otherwise).unwrap();
                write!(out, "{}    }}", pad).unwrap();
                out
            }
        }
    }

    fn when_source(&self, w: &WhenFn, out: &mut String) {
        let subject_type = self.st_source(w.subject);
        let (head, subject) = match w.form {
            Form::Expression | Form::Statement => ("when (x)".to_string(), "x"),
            Form::ValSubject => ("when (val y = same(x))".to_string(), "y"),
            Form::NoSubject => ("when".to_string(), "x"),
        };
        if w.form == Form::ValSubject {
            // `same` passes its argument through, so that the subject is a call.
            writeln!(
                out,
                "fun same{}(x: {}): {} = x\n",
                w.name, subject_type, subject_type
            )
            .unwrap();
        }
        let head = head.replace("same(", &format!("same{}(", w.name));
        let statement = w.form == Form::Statement;
        if statement {
            writeln!(
                out,
                "fun {}(x: {}, k: Int) {{\n    {} {{",
                w.name, subject_type, head
            )
            .unwrap();
        } else {
            writeln!(
                out,
                "fun {}(x: {}, k: Int): String = {} {{",
                w.name, subject_type, head
            )
            .unwrap();
        }
        let pad = if statement { "    " } else { "" };
        for branch in &w.branches {
            let conds: Vec<String> = branch
                .conds
                .iter()
                .map(|c| self.cond_source(c, subject, w.form == Form::NoSubject))
                .collect();
            let guard = match &branch.guard {
                Some(guard) => format!(" if {}", Self::guard_source(guard, subject)),
                None => String::new(),
            };
            let body = self.body_source(&branch.body, subject, pad);
            if statement {
                writeln!(
                    out,
                    "        {}{} -> println({})",
                    conds.join(", "),
                    guard,
                    body.replace('\n', "\n    ")
                )
                .unwrap();
            } else {
                writeln!(out, "    {}{} -> {}", conds.join(", "), guard, body).unwrap();
            }
        }
        if let Some(label) = &w.otherwise {
            if statement {
                writeln!(out, "        else -> println(\"{}\")", label).unwrap();
            } else {
                writeln!(out, "    else -> \"{}\"", label).unwrap();
            }
        }
        if statement {
            out.push_str("    }\n}\n");
        } else {
            out.push_str("}\n");
        }
    }

    fn cond_holds(&self, cond: &Cond, value: &Val) -> bool {
        match cond {
            Cond::Is(t) => self.is_instance(value, *t),
            Cond::NotIs(t) => !self.is_instance(value, *t),
            Cond::Value(_, v) => Self::equal(value, v),
            Cond::In(_, vs) => vs.iter().any(|v| Self::equal(value, v)),
            Cond::NotIn(_, vs) => !vs.iter().any(|v| Self::equal(value, v)),
            Cond::Null => matches!(value, Val::Null),
        }
    }

    fn guard_holds(guard: &Guard, value: &Val, k: i32) -> bool {
        match guard {
            Guard::K(c) => k > *c,
            Guard::IntProp(i, c) => match value {
                Val::Data(_, fields) => matches!(fields[*i], Val::Int(n) if n > *c),
                _ => unreachable!("a property guard follows a type test"),
            },
            Guard::BoolProp(i) => match value {
                Val::Data(_, fields) => matches!(fields[*i], Val::Bool(true)),
                _ => unreachable!("a property guard follows a type test"),
            },
        }
    }

    fn nested_holds(&self, cond: &NestedCond, value: &Val) -> bool {
        match (cond, value) {
            (NestedCond::Entry(e), Val::Entry(v)) => e == v,
            (NestedCond::Int(n), Val::Int(v)) => n == v,
            (NestedCond::Range(a, b), Val::Int(v)) => a <= v && v <= b,
            (NestedCond::Bool(b), Val::Bool(v)) => b == v,
            (NestedCond::Null, Val::Null) => true,
            (NestedCond::Is(d), v) => Self::decl_of(v).is_some_and(|x| self.is_descendant(x, *d)),
            _ => false,
        }
    }

    /// What the body prints for `value`, or `None` when its text is not Kotlin's.
    fn body_result(&self, body: &Body, value: &Val) -> Option<String> {
        match body {
            Body::Label(label) => Some(label.clone()),
            Body::LabelProp(label, i) => match value {
                Val::Data(_, fields) => Some(format!("{} {}", label, self.text(&fields[*i])?)),
                _ => unreachable!("a property follows a type test"),
            },
            Body::Nested(i, branches, otherwise) => {
                let Val::Data(_, fields) = value else {
                    unreachable!("a property follows a type test")
                };
                for (conds, label) in branches {
                    if conds.iter().any(|c| self.nested_holds(c, &fields[*i])) {
                        return Some(label.clone());
                    }
                }
                Some(otherwise.clone())
            }
        }
    }

    /// The line a call of `w` prints for `value`: `None` when nothing matches (an
    /// exhaustive `when` always matches) or the text is not Kotlin's.
    fn evaluate(&self, w: &WhenFn, value: &Val, k: i32) -> Option<Option<String>> {
        for branch in &w.branches {
            let matched = branch.conds.iter().any(|c| self.cond_holds(c, value))
                && branch
                    .guard
                    .as_ref()
                    .is_none_or(|g| Self::guard_holds(g, value, k));
            if matched {
                return self.body_result(&branch.body, value).map(Some);
            }
        }
        match &w.otherwise {
            Some(label) => Some(Some(label.clone())),
            None => Some(None),
        }
    }

    /// Whether `body` reads a property whose text Kotlin and Prism print alike for any value
    /// the branch may see: a property holding a plain object does not.
    fn body_prints_well(&self, w: &WhenFn, value: &Val, k: i32) -> bool {
        self.evaluate(w, value, k).is_some()
    }
}

/// A variable of `main`.
struct Var {
    name: String,
    st: St,
    value: Val,
    /// The construction the value came from, for `===`.
    origin: usize,
}

struct Program {
    source: String,
    expected: String,
}

fn program(seed: u64) -> Program {
    let mut g = Gen {
        rng: Rng(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ 0x51ED),
        decls: Vec::new(),
        roots: Vec::new(),
        package: format!("seed{}", seed),
        tone_props: false,
        identity: 0,
        labels: Vec::new(),
    };
    g.tone_props = g.rng.chance(50);
    g.hierarchy();
    let mut source = format!("package {}\n\n", g.package);
    let mut expected = String::new();
    source.push_str("import /prism/core\nimport /prism/core/pair\nimport /prism/collections/list_of\nimport /prism/collections/map_of\nimport /prism/collections/hash_map\n\n");
    if g.tone_props {
        source.push_str("enum class Tone(val w: Int) {\n    Low(1),\n    Mid(5),\n    High(9);\n\n    fun heavy(): Boolean = w > 4\n}\n\n");
    } else {
        source.push_str("enum class Tone { Low, Mid, High }\n\n");
    }
    for &root in &g.roots.clone() {
        g.declaration(root, 0, &mut source);
        source.push('\n');
    }
    let root0 = g.roots[0];
    writeln!(
        source,
        "class Box(var r: {}?, val a: Any?)\n",
        g.decls[root0].path
    )
    .unwrap();
    let whens: Vec<WhenFn> = (0..2 + g.rng.below(4)).map(|i| g.when_fn(i)).collect();
    for w in &whens {
        g.when_source(w, &mut source);
        source.push('\n');
    }
    source.push_str("fun main() {\n");
    let mut vars: Vec<Var> = Vec::new();
    let mut origin = 0;
    let line = |source: &mut String, text: String| {
        source.push_str("    ");
        source.push_str(&text);
        source.push('\n');
    };
    // The variables.
    for i in 0..6 + g.rng.below(6) {
        let sealed = g.sealed();
        let data = g.data_classes();
        let st = match g.rng.below(12) {
            0..=3 => St::Decl(*g.rng.pick(&g.roots.clone())),
            4 => St::DeclN(*g.rng.pick(&g.roots.clone())),
            5 => St::Decl(*g.rng.pick(&sealed)),
            6 | 7 => St::Decl(*g.rng.pick(&data)),
            8 => St::Any,
            9 => St::AnyN,
            10 => St::Tone,
            _ => St::ToneN,
        };
        let name = format!("v{}", i);
        // An alias of an earlier variable keeps its object.
        let alias = vars
            .iter()
            .filter(|v| g.assignable(v.st, st))
            .map(|v| (v.name.clone(), v.value.clone(), v.origin))
            .collect::<Vec<_>>();
        if !alias.is_empty() && g.rng.chance(20) {
            let (from, value, from_origin) = g.rng.pick(&alias).clone();
            line(
                &mut source,
                format!("val {}: {} = {}", name, g.st_source(st), from),
            );
            vars.push(Var {
                name,
                st,
                value,
                origin: from_origin,
            });
        } else {
            let (expr, value) = g.value_of(st);
            line(
                &mut source,
                format!("val {}: {} = {}", name, g.st_source(st), expr),
            );
            origin += 1;
            vars.push(Var {
                name,
                st,
                value,
                origin,
            });
        }
    }
    let mut lines = 0;
    let target = 20 + g.rng.below(20);
    while lines < target {
        lines += 1;
        let v = g.rng.below(vars.len());
        let var = &vars[v];
        match g.rng.below(16) {
            // Text.
            0 => {
                if let Some(text) = g.text(&var.value) {
                    line(&mut source, format!("println({})", var.name));
                    writeln!(expected, "{}", text).unwrap();
                }
            }
            // Hash.
            1 => {
                if !matches!(var.st, St::DeclN(_) | St::AnyN | St::ToneN) {
                    if let Some(hash) = g.hash(&var.value) {
                        line(&mut source, format!("println({}.hashCode())", var.name));
                        writeln!(expected, "{}", hash).unwrap();
                    }
                }
            }
            // `==` and `!=` between variables, or with a new value.
            2 | 3 => {
                let w = g.rng.below(vars.len());
                let other = &vars[w];
                let negated = g.rng.chance(30);
                let operator = if negated { "!=" } else { "==" };
                if g.rng.chance(50) && g.comparable(var.st, other.st) {
                    line(
                        &mut source,
                        format!("println({} {} {})", var.name, operator, other.name),
                    );
                    let equal = Gen::equal(&var.value, &other.value);
                    writeln!(expected, "{}", equal != negated).unwrap();
                } else {
                    let st = match var.st {
                        St::Any | St::AnyN => St::Any,
                        other => Gen::non_null(other),
                    };
                    let (expr, value) = g.condition_value(st);
                    line(
                        &mut source,
                        format!("println({} {} {})", var.name, operator, expr),
                    );
                    let equal = Gen::equal(&var.value, &value);
                    writeln!(expected, "{}", equal != negated).unwrap();
                }
            }
            // `===` between words holding objects.
            4 => {
                let w = g.rng.below(vars.len());
                let other = &vars[w];
                let word = |var: &Var| {
                    matches!(var.st, St::Any | St::AnyN)
                        && matches!(
                            var.value,
                            Val::Null
                                | Val::Entry(_)
                                | Val::Data(..)
                                | Val::Single(_)
                                | Val::Plain(..)
                        )
                };
                if word(var) && word(other) {
                    line(
                        &mut source,
                        format!("println({} === {})", var.name, other.name),
                    );
                    let same = Gen::identical(&var.value, &other.value, var.origin, other.origin);
                    writeln!(expected, "{}", same).unwrap();
                }
            }
            // Calls of the `when`s.
            5..=8 => {
                let w = &whens[g.rng.below(whens.len())];
                let k = g.rng.below(6) as i32;
                let candidates: Vec<usize> = (0..vars.len())
                    .filter(|&i| g.assignable(vars[i].st, w.subject))
                    .collect();
                let (argument, value) = if !candidates.is_empty() && g.rng.chance(60) {
                    let c = &vars[*g.rng.pick(&candidates)];
                    (c.name.clone(), c.value.clone())
                } else {
                    g.value_of(w.subject)
                };
                if !g.body_prints_well(w, &value, k) {
                    continue;
                }
                let printed = g.evaluate(w, &value, k).unwrap();
                match w.form {
                    Form::Statement => {
                        line(&mut source, format!("{}({}, {})", w.name, argument, k));
                        if let Some(text) = printed {
                            writeln!(expected, "{}", text).unwrap();
                        }
                    }
                    _ => {
                        line(
                            &mut source,
                            format!("println({}({}, {}))", w.name, argument, k),
                        );
                        writeln!(expected, "{}", printed.expect("a value matches")).unwrap();
                    }
                }
            }
            // `copy` and destructuring of a data class variable.
            9 => {
                if let (St::Decl(d), Val::Data(_, fields)) = (var.st, &var.value) {
                    if let Kind::Data(props) = g.decls[d].kind.clone() {
                        let fields = fields.clone();
                        let name = var.name.clone();
                        if g.rng.chance(50) {
                            let i = g.rng.below(props.len());
                            let (expr, value) = g.prop_value(props[i], 0);
                            let mut copied = fields.clone();
                            copied[i] = value;
                            let copied = Val::Data(d, copied);
                            if let Some(text) = g.text(&copied) {
                                line(
                                    &mut source,
                                    format!("println({}.copy(p{} = {}))", name, i, expr),
                                );
                                writeln!(expected, "{}", text).unwrap();
                            }
                            line(&mut source, format!("println({}.copy() == {})", name, name));
                            writeln!(expected, "true").unwrap();
                        } else {
                            let mut entries = Vec::new();
                            let mut printed = Vec::new();
                            let mut texts = Vec::new();
                            for (i, field) in fields.iter().enumerate() {
                                match g.text(field) {
                                    Some(text) if g.rng.chance(70) => {
                                        entries.push(format!("c{}{}", lines, i));
                                        printed.push(format!("${{c{}{}}}", lines, i));
                                        texts.push(text);
                                    }
                                    _ => entries.push("_".into()),
                                }
                            }
                            line(
                                &mut source,
                                format!("val ({}) = {}", entries.join(", "), name),
                            );
                            line(&mut source, format!("println(\"[{}]\")", printed.join(" ")));
                            writeln!(expected, "[{}]", texts.join(" ")).unwrap();
                        }
                    }
                }
            }
            // A list of the root type.
            10 => {
                let root = g.roots[0];
                let members: Vec<usize> = (0..vars.len())
                    .filter(|&i| g.assignable(vars[i].st, St::Decl(root)))
                    .collect();
                if members.is_empty() {
                    continue;
                }
                let count = 1 + g.rng.below(4);
                let chosen: Vec<usize> = (0..count).map(|_| *g.rng.pick(&members)).collect();
                let names: Vec<String> = chosen.iter().map(|&i| vars[i].name.clone()).collect();
                line(
                    &mut source,
                    format!(
                        "val list{} = listOf<{}>({})",
                        lines,
                        g.decls[root].path,
                        names.join(", ")
                    ),
                );
                line(&mut source, format!("println(list{}.size)", lines));
                writeln!(expected, "{}", count).unwrap();
                // Today's `List` takes an argument of its element type exactly
                // (`contains(element: &T)`), where Kotlin takes a subtype: the probe is a
                // variable of the root type until the collections' flag day.
                let probes: Vec<usize> = members
                    .iter()
                    .copied()
                    .filter(|&i| vars[i].st == St::Decl(root))
                    .collect();
                if probes.is_empty() {
                    continue;
                }
                let probe = &vars[*g.rng.pick(&probes)];
                line(
                    &mut source,
                    format!("println(list{}.contains({}))", lines, probe.name),
                );
                let contained = chosen
                    .iter()
                    .any(|&i| Gen::equal(&vars[i].value, &probe.value));
                writeln!(expected, "{}", contained).unwrap();
                line(
                    &mut source,
                    format!("println(list{}.indexOf({}))", lines, probe.name),
                );
                let index = chosen
                    .iter()
                    .position(|&i| Gen::equal(&vars[i].value, &probe.value))
                    .map_or(-1, |p| p as i32);
                writeln!(expected, "{}", index).unwrap();
                let at = g.rng.below(count);
                line(
                    &mut source,
                    format!("println(list{}[{}] == {})", lines, at, probe.name),
                );
                writeln!(
                    expected,
                    "{}",
                    Gen::equal(&vars[chosen[at]].value, &probe.value)
                )
                .unwrap();
                // A `when` over each element.
                let fitting: Vec<&WhenFn> = whens
                    .iter()
                    .filter(|w| g.assignable(St::Decl(root), w.subject))
                    .collect();
                if let Some(w) = fitting.first() {
                    let k = g.rng.below(6) as i32;
                    if chosen
                        .iter()
                        .all(|&i| g.body_prints_well(w, &vars[i].value, k))
                    {
                        let call = format!("{}(element, {})", w.name, k);
                        let call = if w.form == Form::Statement {
                            call
                        } else {
                            format!("println({})", call)
                        };
                        line(
                            &mut source,
                            format!(
                                "for (element in list{}) {{\n        {}\n    }}",
                                lines, call
                            ),
                        );
                        for &i in &chosen {
                            if let Some(text) = g.evaluate(w, &vars[i].value, k).unwrap() {
                                writeln!(expected, "{}", text).unwrap();
                            }
                        }
                    }
                }
            }
            // A map keyed by the root type.
            11 => {
                let root = g.roots[0];
                let count = 1 + g.rng.below(4);
                let mut pairs = Vec::new();
                let mut model: Vec<(Val, i32)> = Vec::new();
                for i in 0..count {
                    let (expr, value) = g.value_of(St::Decl(root));
                    pairs.push(format!("{} to {}", expr, i));
                    match model.iter_mut().find(|(k, _)| Gen::equal(k, &value)) {
                        Some(entry) => entry.1 = i as i32,
                        None => model.push((value, i as i32)),
                    }
                }
                line(
                    &mut source,
                    format!(
                        "val map{} = hashMapOf<{}, Int>({})",
                        lines,
                        g.decls[root].path,
                        pairs.join(", ")
                    ),
                );
                line(&mut source, format!("println(map{}.size)", lines));
                writeln!(expected, "{}", model.len()).unwrap();
                for _ in 0..2 {
                    let (expr, value) = g.value_of(St::Decl(root));
                    line(&mut source, format!("println(map{}[{}])", lines, expr));
                    match model.iter().find(|(k, _)| Gen::equal(k, &value)) {
                        Some((_, v)) => writeln!(expected, "{}", v).unwrap(),
                        None => writeln!(expected, "null").unwrap(),
                    }
                }
            }
            // A box: a `var` property of the root's nullable, an `Any?` property.
            12 => {
                let root = g.roots[0];
                let members: Vec<usize> = (0..vars.len())
                    .filter(|&i| g.assignable(vars[i].st, St::DeclN(root)))
                    .collect();
                if members.is_empty() {
                    continue;
                }
                let first = &vars[*g.rng.pick(&members)];
                let any = &vars[g.rng.below(vars.len())];
                let then = &vars[*g.rng.pick(&members)];
                line(
                    &mut source,
                    format!("val box{} = Box({}, {})", lines, first.name, any.name),
                );
                line(&mut source, format!("box{}.r = {}", lines, then.name));
                line(
                    &mut source,
                    format!("println(box{}.r == {})", lines, first.name),
                );
                writeln!(expected, "{}", Gen::equal(&then.value, &first.value)).unwrap();
                line(
                    &mut source,
                    format!("println(box{}.a == {})", lines, any.name),
                );
                writeln!(expected, "true").unwrap();
                if let Some(text) = g.text(&then.value) {
                    line(&mut source, format!("println(box{}.r)", lines));
                    writeln!(expected, "{}", text).unwrap();
                }
            }
            // Type tests and casts through `Any?`.
            13 => {
                let test = Test::Decl(g.rng.below(g.decls.len()));
                let test = match g.rng.below(6) {
                    0 => Test::Tone,
                    1 => Test::Str,
                    _ => test,
                };
                line(&mut source, format!("val a{}: Any? = {}", lines, var.name));
                line(
                    &mut source,
                    format!("println(a{} is {})", lines, g.test_source(test)),
                );
                let is = g.is_instance(&var.value, test);
                writeln!(expected, "{}", is).unwrap();
                line(
                    &mut source,
                    format!("println((a{} as? {}) == null)", lines, g.test_source(test)),
                );
                writeln!(expected, "{}", !is).unwrap();
                if is {
                    if let Test::Decl(d) = test {
                        if g.root_labels(d) {
                            line(
                                &mut source,
                                format!("println((a{} as {}).label())", lines, g.test_source(test)),
                            );
                            writeln!(expected, "{}", label_of(&g, &var.value)).unwrap();
                        }
                    }
                }
            }
            // A member of the root, through the table.
            14 => {
                if let St::Decl(d) = var.st {
                    if g.root_labels(d) {
                        line(&mut source, format!("println({}.label())", var.name));
                        writeln!(expected, "{}", label_of(&g, &var.value)).unwrap();
                    }
                }
            }
            // An entry's members.
            _ => {
                if let (St::Tone, Val::Entry(e)) = (var.st, &var.value) {
                    let e = *e;
                    line(
                        &mut source,
                        format!(
                            "println(\"${{{}.name}} ${{{}.ordinal}} ${{{}.compareTo(Tone.Mid)}}\")",
                            var.name, var.name, var.name
                        ),
                    );
                    writeln!(expected, "{} {} {}", TONES[e], e, e as i32 - 1).unwrap();
                    if g.tone_props {
                        line(
                            &mut source,
                            format!("println(\"${{{}.w}} ${{{}.heavy()}}\")", var.name, var.name),
                        );
                        writeln!(expected, "{} {}", TONE_WEIGHTS[e], TONE_WEIGHTS[e] > 4).unwrap();
                    }
                }
            }
        }
    }
    source.push_str("}\n");
    Program { source, expected }
}

/// The `label()` a value answers: the nearest declaration that overrides it, or its root's.
fn label_of(g: &Gen, value: &Val) -> String {
    let mut decl = Gen::decl_of(value).expect("an object of the hierarchy");
    loop {
        let overrides = g.decls[decl].labels && !matches!(g.decls[decl].kind, Kind::Sealed { .. });
        if overrides || g.decls[decl].parent.is_none() {
            return g.decls[decl].name.clone();
        }
        decl = g.decls[decl].parent.unwrap();
    }
}

fn unique_temp_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("prism_sealed_programs_{}_{}", name, nanos));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// The program without its Prism imports: Kotlin's text.
fn kotlin(source: &str) -> String {
    source
        .lines()
        .filter(|line| !line.starts_with("import /"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

fn check(seed: u64, root: &Path) -> Result<(), String> {
    let program = program(seed);
    if let Ok(dir) = std::env::var("PRISM_SEALED_KOTLIN") {
        let dir = Path::new(&dir).join(format!("seed{}", seed));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("main.kt"), kotlin(&program.source)).unwrap();
        fs::write(dir.join("expected.txt"), &program.expected).unwrap();
    }
    // The file's path matches its `package` line, so a data object's hash is of the same
    // qualified name as Kotlin's.
    let directory = root.join(format!("seed{}", seed));
    fs::create_dir_all(&directory).unwrap();
    let file = directory.join("main.prism");
    fs::write(&file, &program.source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", "off")
        .args(["run", "--check-allocations"])
        .arg(&file)
        .current_dir(root)
        .output()
        .expect("failed to run prism");
    let stdout = String::from_utf8_lossy(&output.stdout);
    if output.status.code() != Some(0) || stdout != program.expected {
        return Err(format!(
            "seed {}: status {:?}\n--- program\n{}\n--- stderr\n{}\n--- expected\n{}\n--- actual\n{}",
            seed,
            output.status.code(),
            program.source,
            String::from_utf8_lossy(&output.stderr),
            program.expected,
            stdout
        ));
    }
    Ok(())
}

/// The seeds to run: twelve fixed ones, or as many as `PRISM_FUZZ_SECONDS` allows from
/// `PRISM_FUZZ_SEED`.
fn seeds_and_deadline() -> (Vec<u64>, Option<Instant>) {
    match std::env::var("PRISM_FUZZ_SECONDS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
    {
        Some(seconds) => {
            let first = std::env::var("PRISM_FUZZ_SEED")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or_else(|| {
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap()
                        .as_secs()
                });
            (
                (first..first + 10_000_000).collect(),
                Some(Instant::now() + Duration::from_secs(seconds)),
            )
        }
        None => {
            let count = std::env::var("PRISM_FUZZ_PROGRAMS")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(12);
            ((1..=count).collect(), None)
        }
    }
}

/// Sealed hierarchies, enum classes and `when`s print what Kotlin prints.
#[test]
fn sealed_hierarchies_and_whens_match_kotlin() {
    let root = unique_temp_dir("suite");
    let (seeds, deadline) = seeds_and_deadline();
    let mut ran = 0;
    let mut failures = Vec::new();
    for seed in seeds {
        if deadline.is_some_and(|deadline| Instant::now() > deadline) {
            break;
        }
        if let Err(failure) = check(seed, &root) {
            failures.push(failure);
            if failures.len() >= 5 {
                break;
            }
        }
        ran += 1;
    }
    if deadline.is_some() {
        println!("ran {} programs, {} failed", ran, failures.len());
    }
    let _ = fs::remove_dir_all(&root);
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// One seed, for reproducing a failure: `PRISM_FUZZ_ONE_SEALED=<seed>` prints the program and
/// what the oracle expects.
#[test]
fn one_sealed_program() {
    let Some(seed) = std::env::var("PRISM_FUZZ_ONE_SEALED")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
    else {
        return;
    };
    let program = program(seed);
    // `PRISM_SEALED_OUT=<dir>` writes the program and its expected output there instead.
    if let Ok(dir) = std::env::var("PRISM_SEALED_OUT") {
        let dir = Path::new(&dir);
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("main.prism"), &program.source).unwrap();
        fs::write(dir.join("expected.txt"), &program.expected).unwrap();
        return;
    }
    println!("{}\n--- expected\n{}", program.source, program.expected);
}
