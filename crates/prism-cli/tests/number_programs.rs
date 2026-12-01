//! The differential generator of `numeric-tower` (its design's Review section): random
//! programs over Kotlin's six number types, whose output an oracle written here computes by
//! Kotlin's rules, independently of the compiler.
//!
//! A program declares `val` and `var` locals of `Byte`, `Short`, `Int`, `Long`, `Float` and
//! `Double` and prints expressions over them: literals of every form (decimal, `_`, hexadecimal,
//! binary, `L` and `f` suffixes, the limits of each type, a negated literal), the five
//! arithmetic operators on any two numbers (the operand of the lower rank converted), unary
//! `-`, the conversions, the infix bit functions with counts at and beyond the width or
//! negative, `inv()`, comparisons across types, `==` within one, values passed through `Any`
//! and cast back, compared as words and hashed, `if` expressions, list elements and sizes,
//! character codes, compound assignments, `++` and `--`, and loops over `Int` ranges that end
//! at the largest `Int` or start at the smallest. Literals meet expected types too: a literal
//! declared `Byte` or `Short`, and an expression of literals declared or passed as a `Long`,
//! which Kotlin computes in `Int` and widens.
//!
//! The oracle is an interpreter of the generated tree with Rust's fixed-width arithmetic:
//! wrapping `i8` to `i64`, IEEE `f32` and `f64`, Kotlin's conversions (saturating, NaN to 0),
//! its shifts (the count masked to the width), the hash codes of its boxed numbers, and the
//! text of Java's `Float.toString` and `Double.toString`, built from the shortest decimal that
//! reads back. An integer division by zero ends the program: the oracle expects the lines
//! printed before it, `division by zero` on stderr and status 101. Every program runs under
//! `prism run --check-allocations`, so a box of a `Long` or a `Double` that leaks or is freed
//! twice fails it too.
//!
//! The oracle itself was checked against Kotlin 2.1: `PRISM_NUMBER_KOTLIN=<file>` writes the
//! programs of the run as one Kotlin file whose `main` prints each program's output after a
//! line naming its seed, for comparison with `kotlinc`'s output.
//!
//! A fixed set of seeds runs in the suite. `PRISM_FUZZ_SECONDS=<n>` runs new seeds for `n`
//! seconds instead, from `PRISM_FUZZ_SEED` (default: the time); `PRISM_FUZZ_PROGRAMS=<n>`
//! changes the size of the fixed set; `PRISM_FUZZ_ONE=<seed>` prints one program and what the
//! oracle expects of it. A failure names its seed and leaves its program under the test's
//! temporary directory.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// The types and values of the oracle.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ty {
    Byte,
    Short,
    Int,
    Long,
    Float,
    Double,
    Bool,
}

const NUMBERS: [Ty; 6] = [
    Ty::Byte,
    Ty::Short,
    Ty::Int,
    Ty::Long,
    Ty::Float,
    Ty::Double,
];
const INTEGERS: [Ty; 4] = [Ty::Byte, Ty::Short, Ty::Int, Ty::Long];

impl Ty {
    fn name(self) -> &'static str {
        match self {
            Ty::Byte => "Byte",
            Ty::Short => "Short",
            Ty::Int => "Int",
            Ty::Long => "Long",
            Ty::Float => "Float",
            Ty::Double => "Double",
            Ty::Bool => "Boolean",
        }
    }

    fn is_floating(self) -> bool {
        matches!(self, Ty::Float | Ty::Double)
    }

    /// Kotlin's rank of a number type in arithmetic: `Byte`, `Short` and `Int` compute in `Int`.
    fn rank(self) -> u8 {
        match self {
            Ty::Byte | Ty::Short | Ty::Int => 0,
            Ty::Long => 1,
            Ty::Float => 2,
            Ty::Double => 3,
            Ty::Bool => unreachable!("a Boolean has no rank"),
        }
    }

    /// The type of an arithmetic operation on `self` and `other`.
    fn with(self, other: Ty) -> Ty {
        match self.rank().max(other.rank()) {
            0 => Ty::Int,
            1 => Ty::Long,
            2 => Ty::Float,
            _ => Ty::Double,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum V {
    B(i8),
    S(i16),
    I(i32),
    L(i64),
    F(f32),
    D(f64),
    Z(bool),
}

impl V {
    fn ty(self) -> Ty {
        match self {
            V::B(_) => Ty::Byte,
            V::S(_) => Ty::Short,
            V::I(_) => Ty::Int,
            V::L(_) => Ty::Long,
            V::F(_) => Ty::Float,
            V::D(_) => Ty::Double,
            V::Z(_) => Ty::Bool,
        }
    }

    fn integer(self) -> Option<i64> {
        match self {
            V::B(v) => Some(v.into()),
            V::S(v) => Some(v.into()),
            V::I(v) => Some(v.into()),
            V::L(v) => Some(v),
            _ => None,
        }
    }

    fn int(self) -> i32 {
        match self {
            V::I(v) => v,
            other => panic!("not an Int: {:?}", other),
        }
    }

    fn boolean(self) -> bool {
        match self {
            V::Z(v) => v,
            other => panic!("not a Boolean: {:?}", other),
        }
    }

    /// Kotlin's conversion of the number `self` to the number type `to`: the low bits of an
    /// integer, sign-extended when widening; the nearest floating-point value; truncation
    /// toward zero, saturating, NaN giving 0.
    fn convert(self, to: Ty) -> V {
        if let Some(value) = self.integer() {
            return match to {
                Ty::Byte => V::B(value as i8),
                Ty::Short => V::S(value as i16),
                Ty::Int => V::I(value as i32),
                Ty::Long => V::L(value),
                Ty::Float => V::F(value as f32),
                Ty::Double => V::D(value as f64),
                Ty::Bool => unreachable!(),
            };
        }
        let value = match self {
            V::F(v) => v as f64,
            V::D(v) => v,
            other => panic!("not a number: {:?}", other),
        };
        match (self, to) {
            (V::F(v), Ty::Float) => V::F(v),
            (V::F(v), Ty::Int) => V::I(v as i32),
            (V::F(v), Ty::Long) => V::L(v as i64),
            (_, Ty::Int) => V::I(value as i32),
            (_, Ty::Long) => V::L(value as i64),
            (_, Ty::Float) => V::F(value as f32),
            (_, Ty::Double) => V::D(value),
            // Kotlin has no `toByte()` or `toShort()` on floating-point numbers: the generator
            // goes through an `Int`.
            _ => unreachable!("a floating-point number converted to {:?}", to),
        }
    }

    /// `hashCode()` of the value boxed as Kotlin boxes it.
    fn hash(self) -> i32 {
        match self {
            V::B(v) => v.into(),
            V::S(v) => v.into(),
            V::I(v) => v,
            V::L(v) => (v ^ ((v as u64) >> 32) as i64) as i32,
            V::F(v) => float_bits(v) as i32,
            V::D(v) => {
                let bits = double_bits(v);
                (bits ^ (bits >> 32)) as i32
            }
            V::Z(v) => {
                if v {
                    1231
                } else {
                    1237
                }
            }
        }
    }

    /// `equals` of two boxed values: one type, and the same value, every NaN being one and the
    /// two zeros two.
    fn boxed_equals(self, other: V) -> bool {
        match (self, other) {
            (V::F(a), V::F(b)) => float_bits(a) == float_bits(b),
            (V::D(a), V::D(b)) => double_bits(a) == double_bits(b),
            (V::Z(a), V::Z(b)) => a == b,
            (a, b) if a.ty() == b.ty() => a.integer() == b.integer(),
            _ => false,
        }
    }

    /// The text `println` writes, or `None` for a number whose text this oracle does not
    /// compute: a subnormal whose shortest decimal has one digit, where Java chooses among the
    /// decimals of two digits.
    fn text(self) -> Option<String> {
        Some(match self {
            V::Z(v) => v.to_string(),
            V::F(v) => java_floating(
                v.is_nan(),
                v.is_infinite(),
                v == 0.0,
                v.is_sign_negative(),
                v.is_subnormal(),
                &shortest_even(&format!("{:e}", v), &format!("{:.200e}", v), |text| {
                    text.parse::<f32>() == Ok(v.abs())
                }),
                v as f64,
            )?,
            V::D(v) => java_floating(
                v.is_nan(),
                v.is_infinite(),
                v == 0.0,
                v.is_sign_negative(),
                v.is_subnormal(),
                &shortest_even(&format!("{:e}", v), &format!("{:.1100e}", v), |text| {
                    text.parse::<f64>() == Ok(v.abs())
                }),
                v,
            )?,
            other => other.integer().unwrap().to_string(),
        })
    }
}

fn float_bits(v: f32) -> u32 {
    if v.is_nan() {
        0x7fc0_0000
    } else {
        v.to_bits()
    }
}

fn double_bits(v: f64) -> u64 {
    if v.is_nan() {
        0x7ff8_0000_0000_0000
    } else {
        v.to_bits()
    }
}

/// The shortest decimal that reads back (`shortest`, as `{:e}` writes it), made Java's: of two
/// shortest decimals equally close to the value (`exact`, its whole expansion), the one whose
/// last digit is even.
fn shortest_even(shortest: &str, exact: &str, reads_back: impl Fn(&str) -> bool) -> String {
    // NaN and the infinities have no digits.
    if !shortest.contains('e') {
        return shortest.to_string();
    }
    let split = |text: &str| -> (String, String, i32) {
        let (mantissa, exponent) = text.split_once('e').unwrap();
        let sign = if mantissa.starts_with('-') { "-" } else { "" };
        let mut digits: String = mantissa.chars().filter(|c| c.is_ascii_digit()).collect();
        while digits.len() > 1 && digits.ends_with('0') {
            digits.pop();
        }
        (sign.to_string(), digits, exponent.parse().unwrap())
    };
    let (sign, digits, exponent) = split(shortest);
    let (_, exact_digits, exact_exponent) = split(exact);
    let n = digits.len();
    if exact_exponent != exponent || exact_digits.len() != n + 1 || !exact_digits.ends_with('5') {
        return shortest.to_string();
    }
    let lower: u128 = exact_digits[..n].parse().unwrap();
    let candidates: Vec<u128> = [lower, lower + 1]
        .into_iter()
        .filter(|candidate| candidate.to_string().len() == n)
        .filter(|candidate| {
            let text = candidate.to_string();
            reads_back(&format!("{}.{}e{}", &text[..1], &text[1..], exponent))
        })
        .collect();
    match candidates.iter().find(|candidate| *candidate % 2 == 0) {
        Some(even) if candidates.len() == 2 => {
            let text = even.to_string();
            format!("{}{}.{}e{}", sign, &text[..1], &text[1..], exponent)
        }
        _ => shortest.to_string(),
    }
}

/// Java's `Float.toString` and `Double.toString` from Rust's shortest decimal that reads back
/// (`scientific`, as `{:e}` writes it): plain with at least one digit after the point from
/// 10^-3 to below 10^7, `d.dddE<n>` beyond.
fn java_floating(
    nan: bool,
    infinite: bool,
    zero: bool,
    negative: bool,
    subnormal: bool,
    scientific: &str,
    magnitude: f64,
) -> Option<String> {
    if nan {
        return Some("NaN".to_string());
    }
    let sign = if negative { "-" } else { "" };
    if infinite {
        return Some(format!("{}Infinity", sign));
    }
    if zero {
        return Some(format!("{}0.0", sign));
    }
    let (mantissa, exponent) = scientific.split_once('e').unwrap();
    let exponent: i32 = exponent.parse().unwrap();
    let digits: String = mantissa.chars().filter(|c| c.is_ascii_digit()).collect();
    if subnormal && digits.len() == 1 {
        // Java writes the smallest values with two digits; this oracle knows no other such.
        return match scientific.trim_start_matches('-') {
            "5e-324" => Some(format!("{}4.9E-324", sign)),
            "1e-45" => Some(format!("{}1.4E-45", sign)),
            _ => None,
        };
    }
    let magnitude = magnitude.abs();
    let text = if (1e-3..1e7).contains(&magnitude) {
        if exponent >= 0 {
            let whole = exponent as usize + 1;
            let mut integer = digits.chars().take(whole).collect::<String>();
            while integer.len() < whole {
                integer.push('0');
            }
            let fraction: String = digits.chars().skip(whole).collect();
            let fraction = if fraction.is_empty() {
                "0".to_string()
            } else {
                fraction
            };
            format!("{}.{}", integer, fraction)
        } else {
            format!("0.{}{}", "0".repeat((-exponent - 1) as usize), digits)
        }
    } else {
        let rest = &digits[1..];
        let rest = if rest.is_empty() { "0" } else { rest };
        format!("{}.{}E{}", &digits[..1], rest, exponent)
    };
    Some(format!("{}{}", sign, text))
}

// The generated programs.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Arith {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
}

impl Arith {
    const ALL: [Arith; 5] = [
        Arith::Add,
        Arith::Subtract,
        Arith::Multiply,
        Arith::Divide,
        Arith::Remainder,
    ];

    fn text(self) -> &'static str {
        match self {
            Arith::Add => "+",
            Arith::Subtract => "-",
            Arith::Multiply => "*",
            Arith::Divide => "/",
            Arith::Remainder => "%",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shift {
    Left,
    Right,
    Unsigned,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Bits {
    And,
    Or,
    Xor,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Compare {
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    Equal,
    NotEqual,
}

impl Compare {
    fn text(self) -> &'static str {
        match self {
            Compare::Less => "<",
            Compare::LessOrEqual => "<=",
            Compare::Greater => ">",
            Compare::GreaterOrEqual => ">=",
            Compare::Equal => "==",
            Compare::NotEqual => "!=",
        }
    }
}

#[derive(Clone, Debug)]
enum Expr {
    /// A literal token as written, with its value; its type is the value's.
    Literal(String, V),
    Variable(usize),
    Arith(Arith, Box<Expr>, Box<Expr>),
    Negate(Box<Expr>),
    Convert(Box<Expr>, Ty),
    Shift(Shift, Box<Expr>, Box<Expr>),
    Bits(Bits, Box<Expr>, Box<Expr>),
    Invert(Box<Expr>),
    /// An ordering of any two numbers, or `==` and `!=` of one type.
    Compare(Compare, Box<Expr>, Box<Expr>),
    /// `&&` (true) or `||` (false).
    Logic(bool, Box<Expr>, Box<Expr>),
    /// `pass(a) == pass(b)`: two words.
    WordsEqual(Box<Expr>, Box<Expr>),
    /// `(pass(e) as T)`.
    ThroughAny(Box<Expr>),
    /// `pass(e).hashCode()`.
    Hash(Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Element(usize, usize),
    Size(usize),
    /// `(e).toChar().code`.
    CharCode(Box<Expr>),
    /// `('a' + e).code`.
    CharPlus(Box<Expr>),
    /// `takeT(literals)`: an expression of literals given for a parameter of type `T`, with the
    /// value Kotlin gives it there.
    Argument(Ty, String, V),
}

#[derive(Clone, Copy, Debug)]
enum PrintForm {
    Plain,
    Template,
    ToString,
}

#[derive(Clone, Debug)]
enum Statement {
    Declare(usize, Expr),
    /// `val v: T = <literals>`, with the value Kotlin gives it.
    DeclareLiterals(usize, String, V),
    Print(PrintForm, Expr),
    Assign(usize, Expr),
    Compound(usize, Arith, Expr),
    Step(usize, bool),
    For {
        variable: usize,
        start: i32,
        end: i32,
        until: bool,
        body: Vec<Statement>,
    },
    DeclareList(usize, Vec<Expr>),
    SetElement(usize, usize, Expr),
    AddElement(usize, Expr),
}

struct Variable {
    name: String,
    ty: Ty,
    mutable: bool,
    /// Whether the variable may be read where the generator is: a loop's variable stops being
    /// visible after its loop.
    visible: bool,
}

struct ListVariable {
    name: String,
    ty: Ty,
    /// The size the list has at least from here on: it only grows.
    size: usize,
}

/// A deterministic generator (xorshift), so that a failure names the seed that reproduces it.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }
}

struct Generator {
    rng: Rng,
    variables: Vec<Variable>,
    lists: Vec<ListVariable>,
    in_loop: bool,
}

impl Generator {
    fn number(&mut self) -> Ty {
        // `Int` most often, as in code.
        if self.rng.chance(30) {
            Ty::Int
        } else {
            self.rng.pick(&NUMBERS)
        }
    }

    fn visible_of(&mut self, ty: Ty) -> Option<usize> {
        let found: Vec<usize> = (0..self.variables.len())
            .filter(|&index| self.variables[index].visible && self.variables[index].ty == ty)
            .collect();
        (!found.is_empty()).then(|| self.rng.pick(&found))
    }

    fn mutable_variables(&mut self) -> Vec<usize> {
        (0..self.variables.len())
            .filter(|&index| self.variables[index].visible && self.variables[index].mutable)
            .collect()
    }

    fn list_of(&mut self, ty: Ty) -> Option<usize> {
        let found: Vec<usize> = (0..self.lists.len())
            .filter(|&index| self.lists[index].ty == ty && self.lists[index].size > 0)
            .collect();
        (!found.is_empty()).then(|| self.rng.pick(&found))
    }

    /// A literal token of `ty`, an `Int`, `Long`, `Float`, `Double` or `Boolean`.
    fn literal(&mut self, ty: Ty) -> Expr {
        let rng = &mut self.rng;
        match ty {
            Ty::Int => {
                let pool: [i32; 26] = [
                    0,
                    1,
                    2,
                    3,
                    7,
                    10,
                    31,
                    100,
                    127,
                    128,
                    255,
                    256,
                    1000,
                    32767,
                    32768,
                    65535,
                    1 << 20,
                    i32::MAX,
                    -1,
                    -2,
                    -128,
                    -129,
                    -32768,
                    -i32::MAX,
                    i32::MIN,
                    rng.next() as i32,
                ];
                let value = rng.pick(&pool);
                Expr::Literal(int_text(rng, value.into(), false), V::I(value))
            }
            Ty::Long => {
                let pool: [i64; 16] = [
                    0,
                    1,
                    -1,
                    31,
                    100,
                    i32::MAX as i64,
                    i32::MAX as i64 + 1,
                    i32::MIN as i64 - 1,
                    u32::MAX as i64,
                    1 << 32,
                    1 << 40,
                    i64::MAX,
                    i64::MIN,
                    -(1 << 50),
                    rng.next() as i64,
                    (rng.next() as i32) as i64,
                ];
                let value = rng.pick(&pool);
                if value == i64::MIN {
                    // Kotlin has no literal of the smallest `Long`: 9223372036854775808 is out
                    // of range even negated.
                    return Expr::Arith(
                        Arith::Subtract,
                        Box::new(Expr::Literal(
                            "(-9223372036854775807L)".into(),
                            V::L(-i64::MAX),
                        )),
                        Box::new(Expr::Literal("1L".into(), V::L(1))),
                    );
                }
                let fits = i32::try_from(value).is_ok();
                // A literal past an `Int` is a `Long` without its suffix.
                let suffix = fits || rng.chance(50);
                Expr::Literal(int_text(rng, value, suffix), V::L(value))
            }
            Ty::Float => {
                let pool = [
                    "0.0",
                    "1.0",
                    "1.5",
                    "0.1",
                    "2.5E-3",
                    "1e10",
                    "3.4028235E38",
                    "1.0E-5",
                    "16777217",
                    "100",
                    "0.001",
                    "7",
                    "1e-3",
                    "123456.79",
                    "9.999999E-4",
                    "0.3",
                ];
                let text = rng.pick(&pool);
                let value: f32 = text.parse().unwrap();
                let suffix = if rng.chance(50) { "f" } else { "F" };
                if rng.chance(25) {
                    Expr::Literal(format!("(-{}{})", text, suffix), V::F(-value))
                } else {
                    Expr::Literal(format!("{}{}", text, suffix), V::F(value))
                }
            }
            Ty::Double => {
                let pool = [
                    "0.0",
                    "1.0",
                    "0.1",
                    "0.2",
                    "1.5",
                    "1e300",
                    "1.0E7",
                    "9999999.0",
                    "1.0E-4",
                    "0.001",
                    "2.5e-3",
                    "123456789.0",
                    "1.7976931348623157E308",
                    "3.0",
                    "4.9E-324",
                    "1.0e-300",
                ];
                let text = rng.pick(&pool);
                let value: f64 = text.parse().unwrap();
                if rng.chance(25) {
                    Expr::Literal(format!("(-{})", text), V::D(-value))
                } else {
                    Expr::Literal(text.to_string(), V::D(value))
                }
            }
            Ty::Bool => {
                let value = rng.chance(50);
                Expr::Literal(value.to_string(), V::Z(value))
            }
            Ty::Byte | Ty::Short => unreachable!("no literal token of {:?}", ty),
        }
    }

    /// A leaf of type `ty`: a visible variable, or a literal (converted for `Byte` and
    /// `Short`), or the not-a-number or an infinity of a floating-point type.
    fn leaf(&mut self, ty: Ty) -> Expr {
        if self.rng.chance(50) {
            if let Some(variable) = self.visible_of(ty) {
                return Expr::Variable(variable);
            }
        }
        match ty {
            Ty::Byte | Ty::Short => {
                if self.rng.chance(30) {
                    let (text, value) = self.literals_for(ty);
                    return Expr::Argument(ty, text, value);
                }
                Expr::Convert(Box::new(self.literal(Ty::Int)), ty)
            }
            Ty::Float | Ty::Double if self.rng.chance(8) => {
                let zero = |ty| {
                    if ty == Ty::Float {
                        Expr::Literal("0.0f".into(), V::F(0.0))
                    } else {
                        Expr::Literal("0.0".into(), V::D(0.0))
                    }
                };
                let one = |ty| {
                    if ty == Ty::Float {
                        Expr::Literal("1.0f".into(), V::F(1.0))
                    } else {
                        Expr::Literal("1.0".into(), V::D(1.0))
                    }
                };
                let numerator = if self.rng.chance(50) {
                    zero(ty)
                } else {
                    one(ty)
                };
                Expr::Arith(Arith::Divide, Box::new(numerator), Box::new(zero(ty)))
            }
            Ty::Long if self.rng.chance(15) => {
                let (text, value) = self.literals_for(Ty::Long);
                Expr::Argument(Ty::Long, text, value)
            }
            _ => self.literal(ty),
        }
    }

    /// Literals given where `ty` is expected, as Kotlin types them: one literal of `ty`'s
    /// range for a `Byte` or a `Short`, and for a `Long` an expression of literals computed in
    /// `Int` (or in `Long` when a literal is past an `Int`) and widened.
    fn literals_for(&mut self, ty: Ty) -> (String, V) {
        match ty {
            Ty::Byte | Ty::Short => {
                let (low, high) = if ty == Ty::Byte {
                    (i8::MIN as i64, i8::MAX as i64)
                } else {
                    (i16::MIN as i64, i16::MAX as i64)
                };
                let value = match self.rng.below(4) {
                    0 => low,
                    1 => high,
                    _ => low + (self.rng.next() % (high - low + 1) as u64) as i64,
                };
                let text = if value < 0 {
                    format!("-{}", -value)
                } else if self.rng.chance(30) {
                    format!("0x{:X}", value)
                } else {
                    value.to_string()
                };
                let value = V::L(value).convert(ty);
                (text, value)
            }
            Ty::Long => {
                let expr = self.literal_arithmetic(2);
                let value = match evaluate_pure(&expr) {
                    Some(value) => value,
                    None => return ("0".to_string(), V::L(0)),
                };
                (expr_text(&expr, &self.names()), value.convert(Ty::Long))
            }
            _ => unreachable!(),
        }
    }

    /// An expression of unsuffixed integer literals and the arithmetic operators, with no
    /// division by zero.
    fn literal_arithmetic(&mut self, depth: usize) -> Expr {
        if depth == 0 || self.rng.chance(30) {
            let pool: [i64; 12] = [
                1,
                2,
                7,
                24,
                60,
                1000,
                1_000_000,
                i32::MAX as i64,
                3_000_000_000,
                -2147483648,
                -5,
                65536,
            ];
            let value = self.rng.pick(&pool);
            let text = if value < 0 {
                format!("(-{})", -value)
            } else {
                value.to_string()
            };
            let literal = if i32::try_from(value).is_ok() {
                V::I(value as i32)
            } else {
                V::L(value)
            };
            return Expr::Literal(text, literal);
        }
        let mut operator = self.rng.pick(&Arith::ALL);
        let left = self.literal_arithmetic(depth - 1);
        let right = self.literal_arithmetic(depth - 1);
        if matches!(operator, Arith::Divide | Arith::Remainder)
            && evaluate_pure(&right).and_then(V::integer) == Some(0)
        {
            operator = Arith::Add;
        }
        Expr::Arith(operator, Box::new(left), Box::new(right))
    }

    fn names(&self) -> Names {
        Names {
            variables: self.variables.iter().map(|v| v.name.clone()).collect(),
            lists: self.lists.iter().map(|l| l.name.clone()).collect(),
            types: self.variables.iter().map(|v| v.ty).collect(),
            list_types: self.lists.iter().map(|l| l.ty).collect(),
        }
    }

    /// An expression of type `ty`.
    fn expr(&mut self, ty: Ty, depth: usize) -> Expr {
        if depth == 0 || self.rng.chance(20) {
            return if ty == Ty::Bool {
                self.boolean_leaf(depth)
            } else {
                self.leaf(ty)
            };
        }
        let depth = depth - 1;
        if ty == Ty::Bool {
            return match self.rng.below(7) {
                0 | 1 => {
                    let (a, b) = (self.number(), self.number());
                    let operator = self.rng.pick(&[
                        Compare::Less,
                        Compare::LessOrEqual,
                        Compare::Greater,
                        Compare::GreaterOrEqual,
                    ]);
                    Expr::Compare(
                        operator,
                        Box::new(self.expr(a, depth)),
                        Box::new(self.expr(b, depth)),
                    )
                }
                2 => {
                    let a = if self.rng.chance(15) {
                        Ty::Bool
                    } else {
                        self.number()
                    };
                    let operator = self.rng.pick(&[Compare::Equal, Compare::NotEqual]);
                    Expr::Compare(
                        operator,
                        Box::new(self.expr(a, depth)),
                        Box::new(self.expr(a, depth)),
                    )
                }
                3 => {
                    let a = self.number();
                    let b = if self.rng.chance(50) {
                        a
                    } else {
                        self.number()
                    };
                    Expr::WordsEqual(Box::new(self.expr(a, depth)), Box::new(self.expr(b, depth)))
                }
                4 => {
                    let operator = self.rng.pick(&[Bits::And, Bits::Or, Bits::Xor]);
                    Expr::Bits(
                        operator,
                        Box::new(self.expr(Ty::Bool, depth)),
                        Box::new(self.expr(Ty::Bool, depth)),
                    )
                }
                5 => Expr::Logic(
                    self.rng.chance(50),
                    Box::new(self.expr(Ty::Bool, depth)),
                    Box::new(self.expr(Ty::Bool, depth)),
                ),
                _ => self.boolean_leaf(depth),
            };
        }
        let integer = matches!(ty, Ty::Int | Ty::Long);
        loop {
            match self.rng.below(16) {
                0..=4 if !matches!(ty, Ty::Byte | Ty::Short) => {
                    let (a, b) = self.operands_for(ty);
                    let operator = self.rng.pick(&Arith::ALL);
                    let left = self.expr(a, depth);
                    let right = self.expr(b, depth);
                    let right = self.divisor(operator, ty, right);
                    return Expr::Arith(operator, Box::new(left), Box::new(right));
                }
                5 if !matches!(ty, Ty::Byte | Ty::Short) => {
                    let operand = if ty == Ty::Int {
                        self.rng.pick(&[Ty::Byte, Ty::Short, Ty::Int])
                    } else {
                        ty
                    };
                    let inner = self.expr(operand, depth);
                    // A negated literal is a literal of its own (rule 3 of D3): the generator
                    // writes negative literals as such.
                    if !matches!(inner, Expr::Literal(..)) {
                        return Expr::Negate(Box::new(inner));
                    }
                }
                6 | 7 => {
                    let from = self.number();
                    let inner = self.expr(from, depth);
                    return if matches!(ty, Ty::Byte | Ty::Short) && from.is_floating() {
                        Expr::Convert(Box::new(Expr::Convert(Box::new(inner), Ty::Int)), ty)
                    } else {
                        Expr::Convert(Box::new(inner), ty)
                    };
                }
                8 => return Expr::ThroughAny(Box::new(self.expr(ty, depth))),
                9 => {
                    let condition = self.expr(Ty::Bool, depth);
                    return Expr::If(
                        Box::new(condition),
                        Box::new(self.expr(ty, depth)),
                        Box::new(self.expr(ty, depth)),
                    );
                }
                10 => {
                    if let Some(list) = self.list_of(ty) {
                        let index = self.rng.below(self.lists[list].size);
                        return Expr::Element(list, index);
                    }
                }
                11 if integer => {
                    let operator = self.rng.pick(&[Shift::Left, Shift::Right, Shift::Unsigned]);
                    let count = if self.rng.chance(50) {
                        let count = self.rng.pick(&[0, 1, 5, 31, 32, 33, 63, 64, 65, -1, -31]);
                        let text = if count < 0 {
                            format!("(-{})", -count)
                        } else {
                            count.to_string()
                        };
                        Expr::Literal(text, V::I(count))
                    } else {
                        self.expr(Ty::Int, depth)
                    };
                    return Expr::Shift(operator, Box::new(self.expr(ty, depth)), Box::new(count));
                }
                12 if integer => {
                    let operator = self.rng.pick(&[Bits::And, Bits::Or, Bits::Xor]);
                    return Expr::Bits(
                        operator,
                        Box::new(self.expr(ty, depth)),
                        Box::new(self.expr(ty, depth)),
                    );
                }
                13 if integer => return Expr::Invert(Box::new(self.expr(ty, depth))),
                14 if ty == Ty::Int => {
                    return match self.rng.below(4) {
                        0 => {
                            let from = self.number();
                            Expr::Hash(Box::new(self.expr(from, depth)))
                        }
                        1 => match (0..self.lists.len()).last() {
                            Some(_) => Expr::Size(self.rng.below(self.lists.len())),
                            None => self.leaf(ty),
                        },
                        2 => Expr::CharCode(Box::new(self.expr(Ty::Int, depth))),
                        _ => Expr::CharPlus(Box::new(self.expr(Ty::Int, depth))),
                    };
                }
                15 => {
                    if matches!(ty, Ty::Byte | Ty::Short | Ty::Long) {
                        let (text, value) = self.literals_for(ty);
                        return Expr::Argument(ty, text, value);
                    }
                }
                _ => {}
            }
        }
    }

    /// `right` as the divisor of an integer division of type `ty`: mostly made odd with
    /// `or 1`, so that a division by zero ends some programs and not most.
    fn divisor(&mut self, operator: Arith, ty: Ty, right: Expr) -> Expr {
        let ty = match ty {
            Ty::Int | Ty::Long => ty,
            _ => return right,
        };
        if !matches!(operator, Arith::Divide | Arith::Remainder) || self.rng.chance(15) {
            return right;
        }
        let names = self.names();
        let right = if type_of(&right, &names) == ty {
            right
        } else {
            Expr::Convert(Box::new(right), ty)
        };
        let one = if ty == Ty::Int {
            Expr::Literal("1".into(), V::I(1))
        } else {
            Expr::Literal("1L".into(), V::L(1))
        };
        Expr::Bits(Bits::Or, Box::new(right), Box::new(one))
    }

    fn boolean_leaf(&mut self, depth: usize) -> Expr {
        if self.rng.chance(40) {
            if let Some(variable) = self.visible_of(Ty::Bool) {
                return Expr::Variable(variable);
            }
        }
        if depth > 0 || self.rng.chance(50) {
            let (a, b) = (self.number(), self.number());
            Expr::Compare(
                Compare::Less,
                Box::new(self.leaf(a)),
                Box::new(self.leaf(b)),
            )
        } else {
            self.literal(Ty::Bool)
        }
    }

    /// Two operand types whose arithmetic has type `ty`.
    fn operands_for(&mut self, ty: Ty) -> (Ty, Ty) {
        let below: Vec<Ty> = NUMBERS
            .iter()
            .copied()
            .filter(|other| other.rank() <= ty.rank())
            .collect();
        let narrow = [Ty::Byte, Ty::Short, Ty::Int, Ty::Int];
        let (a, b) = if ty == Ty::Int {
            (self.rng.pick(&narrow), self.rng.pick(&narrow))
        } else {
            (ty, self.rng.pick(&below))
        };
        if self.rng.chance(50) {
            (a, b)
        } else {
            (b, a)
        }
    }

    fn declare(&mut self, ty: Ty, mutable: bool) -> usize {
        let index = self.variables.len();
        self.variables.push(Variable {
            name: format!("v{}", index),
            ty,
            mutable,
            visible: true,
        });
        index
    }

    fn statement(&mut self, statements: &mut Vec<Statement>) {
        let depth = 3;
        match self.rng.below(20) {
            0..=5 => {
                let ty = if self.rng.chance(15) {
                    Ty::Bool
                } else {
                    self.number()
                };
                let form =
                    self.rng
                        .pick(&[PrintForm::Plain, PrintForm::Template, PrintForm::ToString]);
                let expr = self.expr(ty, depth);
                statements.push(Statement::Print(form, expr));
            }
            6..=9 if !self.in_loop => {
                let ty = if self.rng.chance(10) {
                    Ty::Bool
                } else {
                    self.number()
                };
                let expr = self.expr(ty, depth);
                let mutable = self.rng.chance(60);
                let variable = self.declare(ty, mutable);
                statements.push(Statement::Declare(variable, expr));
            }
            10 if !self.in_loop => {
                let ty = self.rng.pick(&INTEGERS);
                let (text, value) = if ty == Ty::Int {
                    match self.literal(Ty::Int) {
                        Expr::Literal(text, value) => (text, value),
                        _ => unreachable!(),
                    }
                } else {
                    self.literals_for(ty)
                };
                let mutable = self.rng.chance(60);
                let variable = self.declare(ty, mutable);
                statements.push(Statement::DeclareLiterals(variable, text, value));
            }
            11 | 12 => {
                let mutable = self.mutable_variables();
                if mutable.is_empty() {
                    return;
                }
                let variable = self.rng.pick(&mutable);
                let ty = self.variables[variable].ty;
                if ty == Ty::Bool || matches!(ty, Ty::Byte | Ty::Short) || self.rng.chance(30) {
                    let expr = self.expr(ty, depth);
                    statements.push(Statement::Assign(variable, expr));
                } else {
                    // `v op= e` keeps `v`'s type exactly when `e` ranks no higher, and for an
                    // `Int` when `e` computes in `Int`.
                    let operand = loop {
                        let candidate = self.number();
                        if candidate.with(ty) == ty {
                            break candidate;
                        }
                    };
                    let operator = self.rng.pick(&Arith::ALL);
                    let expr = self.expr(operand, depth - 1);
                    let expr = self.divisor(operator, ty, expr);
                    statements.push(Statement::Compound(variable, operator, expr));
                }
            }
            13 => {
                let mutable: Vec<usize> = self
                    .mutable_variables()
                    .into_iter()
                    .filter(|&index| self.variables[index].ty != Ty::Bool)
                    .collect();
                if mutable.is_empty() {
                    return;
                }
                let variable = self.rng.pick(&mutable);
                statements.push(Statement::Step(variable, self.rng.chance(50)));
            }
            14 | 15 if !self.in_loop => {
                let starts = [
                    0,
                    1,
                    -3,
                    100,
                    i32::MAX - 2,
                    i32::MAX - 1,
                    i32::MAX,
                    i32::MIN,
                    i32::MIN + 1,
                ];
                let start = self.rng.pick(&starts);
                let length = self.rng.below(5) as i32 - 1;
                let until = self.rng.chance(30);
                let end = if until {
                    start.saturating_add(length)
                } else {
                    start.saturating_add(length - 1)
                };
                let variable = self.declare(Ty::Int, false);
                self.in_loop = true;
                let mut body = Vec::new();
                for _ in 0..1 + self.rng.below(3) {
                    self.statement(&mut body);
                }
                self.in_loop = false;
                self.variables[variable].visible = false;
                statements.push(Statement::For {
                    variable,
                    start,
                    end,
                    until,
                    body,
                });
            }
            16 if !self.in_loop => {
                let ty = self.number();
                let count = 1 + self.rng.below(3);
                let elements = (0..count).map(|_| self.expr(ty, 2)).collect();
                let index = self.lists.len();
                self.lists.push(ListVariable {
                    name: format!("xs{}", index),
                    ty,
                    size: count,
                });
                statements.push(Statement::DeclareList(index, elements));
            }
            17 | 18 => {
                if self.lists.is_empty() {
                    return;
                }
                let list = self.rng.below(self.lists.len());
                let ty = self.lists[list].ty;
                let value = self.expr(ty, 2);
                if self.rng.chance(50) && self.lists[list].size > 0 {
                    let index = self.rng.below(self.lists[list].size);
                    statements.push(Statement::SetElement(list, index, value));
                } else {
                    if !self.in_loop {
                        self.lists[list].size += 1;
                    }
                    statements.push(Statement::AddElement(list, value));
                }
            }
            _ => {
                let ty = self.number();
                let expr = self.expr(ty, depth);
                statements.push(Statement::Print(PrintForm::Plain, expr));
            }
        }
    }
}

/// The value of an expression of literals alone, or `None` for a division by zero.
fn evaluate_pure(expr: &Expr) -> Option<V> {
    let mut state = State::default();
    state.evaluate(expr).ok()
}

fn int_text(rng: &mut Rng, value: i64, suffix: bool) -> String {
    let suffix = if suffix { "L" } else { "" };
    if value < 0 {
        let magnitude = (value as i128).unsigned_abs();
        return format!("(-{}{})", magnitude, suffix);
    }
    let text = match rng.below(6) {
        0 if value < 1 << 16 => format!("0b{:b}", value),
        1 => format!("0x{:X}", value),
        2 => format!("0x{:x}", value),
        3 => {
            // Underscores between groups of three digits.
            let digits = value.to_string();
            let mut grouped = String::new();
            for (position, digit) in digits.chars().enumerate() {
                if position > 0 && (digits.len() - position).is_multiple_of(3) {
                    grouped.push('_');
                }
                grouped.push(digit);
            }
            grouped
        }
        _ => value.to_string(),
    };
    format!("{}{}", text, suffix)
}

struct Names {
    variables: Vec<String>,
    lists: Vec<String>,
    types: Vec<Ty>,
    list_types: Vec<Ty>,
}

fn expr_text(expr: &Expr, names: &Names) -> String {
    let text = |e: &Expr| expr_text(e, names);
    match expr {
        Expr::Literal(text, _) => text.clone(),
        Expr::Variable(index) => names.variables[*index].clone(),
        Expr::Arith(operator, a, b) => format!("({} {} {})", text(a), operator.text(), text(b)),
        Expr::Negate(a) => format!("(-{})", text(a)),
        Expr::Convert(a, ty) => format!("({}).to{}()", text(a), ty.name()),
        Expr::Shift(operator, a, b) => {
            let name = match operator {
                Shift::Left => "shl",
                Shift::Right => "shr",
                Shift::Unsigned => "ushr",
            };
            format!("({} {} {})", text(a), name, text(b))
        }
        Expr::Bits(operator, a, b) => {
            let name = match operator {
                Bits::And => "and",
                Bits::Or => "or",
                Bits::Xor => "xor",
            };
            format!("({} {} {})", text(a), name, text(b))
        }
        Expr::Invert(a) => format!("({}).inv()", text(a)),
        Expr::Compare(operator, a, b) => format!("({} {} {})", text(a), operator.text(), text(b)),
        Expr::Logic(and, a, b) => {
            format!(
                "({} {} {})",
                text(a),
                if *and { "&&" } else { "||" },
                text(b)
            )
        }
        Expr::WordsEqual(a, b) => format!("(pass({}) == pass({}))", text(a), text(b)),
        Expr::ThroughAny(a) => {
            let ty = type_of(a, names);
            format!("(pass({}) as {})", text(a), ty.name())
        }
        Expr::Hash(a) => format!("pass({}).hashCode()", text(a)),
        Expr::If(c, a, b) => format!("(if ({}) {} else {})", text(c), text(a), text(b)),
        Expr::Element(list, index) => format!("{}[{}]", names.lists[*list], index),
        Expr::Size(list) => format!("{}.size", names.lists[*list]),
        Expr::CharCode(a) => format!("({}).toChar().code", text(a)),
        Expr::CharPlus(a) => format!("('a' + {}).code", text(a)),
        Expr::Argument(ty, literals, _) => format!("take{}({})", ty.name(), literals),
    }
}

fn type_of(expr: &Expr, names: &Names) -> Ty {
    match expr {
        Expr::Literal(_, value) => value.ty(),
        Expr::Variable(index) => names.types[*index],
        Expr::Arith(_, a, b) => type_of(a, names).with(type_of(b, names)),
        Expr::Negate(a) => {
            let ty = type_of(a, names);
            ty.with(ty)
        }
        Expr::Convert(_, ty) | Expr::Argument(ty, _, _) => *ty,
        Expr::Shift(_, a, _) | Expr::Bits(_, a, _) | Expr::Invert(a) | Expr::ThroughAny(a) => {
            type_of(a, names)
        }
        Expr::If(_, a, _) => type_of(a, names),
        Expr::Compare(..) | Expr::Logic(..) | Expr::WordsEqual(..) => Ty::Bool,
        Expr::Hash(_) | Expr::Size(_) | Expr::CharCode(_) | Expr::CharPlus(_) => Ty::Int,
        Expr::Element(list, _) => names.list_types[*list],
    }
}

fn statement_text(statement: &Statement, names: &Names, indent: usize, out: &mut String) {
    let pad = "    ".repeat(indent);
    let text = |e: &Expr| expr_text(e, names);
    let declared = |variable: usize| {
        // A declaration's keyword follows whether anything assigns the variable; the
        // generator decided it when it declared the variable.
        names.variables[variable].clone()
    };
    match statement {
        Statement::Declare(variable, expr) => {
            let ty = names.types[*variable];
            let _ = writeln!(
                out,
                "{}KEYWORD{} {}: {} = {}",
                pad,
                variable,
                declared(*variable),
                ty.name(),
                text(expr)
            );
        }
        Statement::DeclareLiterals(variable, literals, _) => {
            let ty = names.types[*variable];
            let _ = writeln!(
                out,
                "{}KEYWORD{} {}: {} = {}",
                pad,
                variable,
                declared(*variable),
                ty.name(),
                literals
            );
        }
        Statement::Print(form, expr) => {
            let _ = match form {
                PrintForm::Plain => writeln!(out, "{}println({})", pad, text(expr)),
                PrintForm::Template => writeln!(out, "{}println(\"<${{{}}}>\")", pad, text(expr)),
                PrintForm::ToString => writeln!(out, "{}println(({}).toString())", pad, text(expr)),
            };
        }
        Statement::Assign(variable, expr) => {
            let _ = writeln!(
                out,
                "{}{} = {}",
                pad,
                names.variables[*variable],
                text(expr)
            );
        }
        Statement::Compound(variable, operator, expr) => {
            let _ = writeln!(
                out,
                "{}{} {}= {}",
                pad,
                names.variables[*variable],
                operator.text(),
                text(expr)
            );
        }
        Statement::Step(variable, increment) => {
            let _ = writeln!(
                out,
                "{}{}{}",
                pad,
                names.variables[*variable],
                if *increment { "++" } else { "--" }
            );
        }
        Statement::For {
            variable,
            start,
            end,
            until,
            body,
        } => {
            let bound = |value: i32| {
                if value < 0 {
                    format!("({})", value)
                } else {
                    value.to_string()
                }
            };
            let _ = writeln!(
                out,
                "{}for ({} in {}{}{}) {{",
                pad,
                names.variables[*variable],
                bound(*start),
                if *until { "..<" } else { ".." },
                bound(*end)
            );
            for inner in body {
                statement_text(inner, names, indent + 1, out);
            }
            let _ = writeln!(out, "{}}}", pad);
        }
        Statement::DeclareList(list, elements) => {
            let elements: Vec<String> = elements.iter().map(text).collect();
            let _ = writeln!(
                out,
                "{}val {} = mutableListOf<{}>({})",
                pad,
                names.lists[*list],
                names.list_types[*list].name(),
                elements.join(", ")
            );
        }
        Statement::SetElement(list, index, expr) => {
            let _ = writeln!(
                out,
                "{}{}[{}] = {}",
                pad,
                names.lists[*list],
                index,
                text(expr)
            );
        }
        Statement::AddElement(list, expr) => {
            let _ = writeln!(out, "{}{}.add({})", pad, names.lists[*list], text(expr));
        }
    }
}

/// The variables something assigns, which are declared `var`.
fn assigned(statements: &[Statement], into: &mut Vec<bool>) {
    for statement in statements {
        match statement {
            Statement::Assign(variable, _)
            | Statement::Compound(variable, _, _)
            | Statement::Step(variable, _) => into[*variable] = true,
            Statement::For { body, .. } => assigned(body, into),
            _ => {}
        }
    }
}

/// A program: its declarations and statements, and its source.
struct Program {
    statements: Vec<Statement>,
    body: String,
}

fn program(seed: u64) -> Program {
    let mut generator = Generator {
        rng: Rng::new(seed),
        variables: Vec::new(),
        lists: Vec::new(),
        in_loop: false,
    };
    let mut statements = Vec::new();
    let count = 8 + generator.rng.below(20);
    for _ in 0..count {
        generator.statement(&mut statements);
    }
    let names = generator.names();
    let mut body = String::new();
    for statement in &statements {
        statement_text(statement, &names, 1, &mut body);
    }
    let mut mutable = vec![false; generator.variables.len()];
    assigned(&statements, &mut mutable);
    for (variable, assigned) in mutable.iter().enumerate() {
        let keyword = if *assigned { "var" } else { "val" };
        body = body.replace(&format!("KEYWORD{} ", variable), &format!("{} ", keyword));
    }
    Program { statements, body }
}

const HELPERS: &str = "fun pass(x: Any): Any = x\n\
fun takeByte(x: Byte): Byte = x\n\
fun takeShort(x: Short): Short = x\n\
fun takeLong(x: Long): Long = x\n";

fn prism_source(program: &Program) -> String {
    format!(
        "import /prism/collections/mutable_list_of\nimport /prism/core\n\n{}\nfun main() {{\n{}}}\n",
        HELPERS, program.body
    )
}

// The oracle.

#[derive(Debug)]
struct DivisionByZero;

#[derive(Default)]
struct State {
    variables: Vec<Option<V>>,
    lists: Vec<Vec<V>>,
    output: Vec<Option<String>>,
}

impl State {
    fn evaluate(&mut self, expr: &Expr) -> Result<V, DivisionByZero> {
        Ok(match expr {
            Expr::Literal(_, value) | Expr::Argument(_, _, value) => *value,
            Expr::Variable(index) => {
                self.variables[*index].expect("a variable read before it is set")
            }
            Expr::Arith(operator, a, b) => {
                let (a, b) = (self.evaluate(a)?, self.evaluate(b)?);
                arith(*operator, a, b)?
            }
            Expr::Negate(a) => {
                let a = self.evaluate(a)?;
                let a = a.convert(a.ty().with(a.ty()));
                match a {
                    V::I(v) => V::I(v.wrapping_neg()),
                    V::L(v) => V::L(v.wrapping_neg()),
                    V::F(v) => V::F(-v),
                    V::D(v) => V::D(-v),
                    _ => unreachable!(),
                }
            }
            Expr::Convert(a, ty) => self.evaluate(a)?.convert(*ty),
            Expr::Shift(operator, a, b) => {
                let (a, count) = (self.evaluate(a)?, self.evaluate(b)?.int() as u32);
                match (a, operator) {
                    (V::I(v), Shift::Left) => V::I(v.wrapping_shl(count)),
                    (V::I(v), Shift::Right) => V::I(v.wrapping_shr(count)),
                    (V::I(v), Shift::Unsigned) => V::I((v as u32).wrapping_shr(count) as i32),
                    (V::L(v), Shift::Left) => V::L(v.wrapping_shl(count)),
                    (V::L(v), Shift::Right) => V::L(v.wrapping_shr(count)),
                    (V::L(v), Shift::Unsigned) => V::L((v as u64).wrapping_shr(count) as i64),
                    _ => unreachable!(),
                }
            }
            Expr::Bits(operator, a, b) => {
                let (a, b) = (self.evaluate(a)?, self.evaluate(b)?);
                match (a, b) {
                    (V::I(a), V::I(b)) => V::I(bits(*operator, a.into(), b.into()) as i32),
                    (V::L(a), V::L(b)) => V::L(bits(*operator, a, b)),
                    (V::Z(a), V::Z(b)) => V::Z(bits(*operator, a.into(), b.into()) != 0),
                    _ => unreachable!(),
                }
            }
            Expr::Invert(a) => match self.evaluate(a)? {
                V::I(v) => V::I(!v),
                V::L(v) => V::L(!v),
                _ => unreachable!(),
            },
            Expr::Compare(operator, a, b) => {
                let (a, b) = (self.evaluate(a)?, self.evaluate(b)?);
                V::Z(compare(*operator, a, b))
            }
            Expr::Logic(and, a, b) => {
                let a = self.evaluate(a)?.boolean();
                if a != *and {
                    V::Z(a)
                } else {
                    self.evaluate(b)?
                }
            }
            Expr::WordsEqual(a, b) => {
                let (a, b) = (self.evaluate(a)?, self.evaluate(b)?);
                V::Z(a.boxed_equals(b))
            }
            Expr::ThroughAny(a) => self.evaluate(a)?,
            Expr::Hash(a) => V::I(self.evaluate(a)?.hash()),
            Expr::If(c, a, b) => {
                if self.evaluate(c)?.boolean() {
                    self.evaluate(a)?
                } else {
                    self.evaluate(b)?
                }
            }
            Expr::Element(list, index) => self.lists[*list][*index],
            Expr::Size(list) => V::I(self.lists[*list].len() as i32),
            Expr::CharCode(a) => V::I(self.evaluate(a)?.int() as u16 as i32),
            Expr::CharPlus(a) => V::I(97i32.wrapping_add(self.evaluate(a)?.int()) as u16 as i32),
        })
    }

    fn execute(&mut self, statements: &[Statement]) -> Result<(), DivisionByZero> {
        for statement in statements {
            match statement {
                Statement::Declare(variable, expr) | Statement::Assign(variable, expr) => {
                    let value = self.evaluate(expr)?;
                    self.set(*variable, value);
                }
                Statement::DeclareLiterals(variable, _, value) => self.set(*variable, *value),
                Statement::Print(form, expr) => {
                    let value = self.evaluate(expr)?;
                    let text = value.text().map(|text| match form {
                        PrintForm::Template => format!("<{}>", text),
                        _ => text,
                    });
                    self.output.push(text);
                }
                Statement::Compound(variable, operator, expr) => {
                    let current = self.variables[*variable].unwrap();
                    let operand = self.evaluate(expr)?;
                    let value = arith(*operator, current, operand)?;
                    self.set(*variable, value);
                }
                Statement::Step(variable, increment) => {
                    let delta = if *increment { 1 } else { -1 };
                    let value = match self.variables[*variable].unwrap() {
                        V::B(v) => V::B(v.wrapping_add(delta as i8)),
                        V::S(v) => V::S(v.wrapping_add(delta as i16)),
                        V::I(v) => V::I(v.wrapping_add(delta)),
                        V::L(v) => V::L(v.wrapping_add(delta.into())),
                        V::F(v) => V::F(v + delta as f32),
                        V::D(v) => V::D(v + f64::from(delta)),
                        V::Z(_) => unreachable!(),
                    };
                    self.set(*variable, value);
                }
                Statement::For {
                    variable,
                    start,
                    end,
                    until,
                    body,
                } => {
                    let last = if *until {
                        if *end == i32::MIN {
                            continue;
                        }
                        end - 1
                    } else {
                        *end
                    };
                    let mut i = i64::from(*start);
                    while i <= i64::from(last) {
                        self.set(*variable, V::I(i as i32));
                        self.execute(body)?;
                        i += 1;
                    }
                }
                Statement::DeclareList(list, elements) => {
                    let mut values = Vec::new();
                    for element in elements {
                        values.push(self.evaluate(element)?);
                    }
                    if self.lists.len() <= *list {
                        self.lists.resize(*list + 1, Vec::new());
                    }
                    self.lists[*list] = values;
                }
                Statement::SetElement(list, index, expr) => {
                    let value = self.evaluate(expr)?;
                    self.lists[*list][*index] = value;
                }
                Statement::AddElement(list, expr) => {
                    let value = self.evaluate(expr)?;
                    self.lists[*list].push(value);
                }
            }
        }
        Ok(())
    }

    fn set(&mut self, variable: usize, value: V) {
        if self.variables.len() <= variable {
            self.variables.resize(variable + 1, None);
        }
        self.variables[variable] = Some(value);
    }
}

fn arith(operator: Arith, a: V, b: V) -> Result<V, DivisionByZero> {
    let ty = a.ty().with(b.ty());
    let (a, b) = (a.convert(ty), b.convert(ty));
    Ok(match (a, b) {
        (V::I(a), V::I(b)) => V::I(match operator {
            Arith::Add => a.wrapping_add(b),
            Arith::Subtract => a.wrapping_sub(b),
            Arith::Multiply => a.wrapping_mul(b),
            Arith::Divide if b == 0 => return Err(DivisionByZero),
            Arith::Divide => a.wrapping_div(b),
            Arith::Remainder if b == 0 => return Err(DivisionByZero),
            Arith::Remainder => a.wrapping_rem(b),
        }),
        (V::L(a), V::L(b)) => V::L(match operator {
            Arith::Add => a.wrapping_add(b),
            Arith::Subtract => a.wrapping_sub(b),
            Arith::Multiply => a.wrapping_mul(b),
            Arith::Divide if b == 0 => return Err(DivisionByZero),
            Arith::Divide => a.wrapping_div(b),
            Arith::Remainder if b == 0 => return Err(DivisionByZero),
            Arith::Remainder => a.wrapping_rem(b),
        }),
        (V::F(a), V::F(b)) => V::F(match operator {
            Arith::Add => a + b,
            Arith::Subtract => a - b,
            Arith::Multiply => a * b,
            Arith::Divide => a / b,
            Arith::Remainder => a % b,
        }),
        (V::D(a), V::D(b)) => V::D(match operator {
            Arith::Add => a + b,
            Arith::Subtract => a - b,
            Arith::Multiply => a * b,
            Arith::Divide => a / b,
            Arith::Remainder => a % b,
        }),
        _ => unreachable!(),
    })
}

fn bits(operator: Bits, a: i64, b: i64) -> i64 {
    match operator {
        Bits::And => a & b,
        Bits::Or => a | b,
        Bits::Xor => a ^ b,
    }
}

/// An ordering at the higher rank of the two operands, or `==` and `!=` of one type: IEEE
/// comparisons for floating-point numbers, false with a NaN but for `!=`.
fn compare(operator: Compare, a: V, b: V) -> bool {
    let ordering = match (a, b) {
        (V::Z(a), V::Z(b)) => Some(a.cmp(&b)),
        _ => {
            let ty = a.ty().with(b.ty());
            match (a.convert(ty), b.convert(ty)) {
                (V::F(a), V::F(b)) => a.partial_cmp(&b),
                (V::D(a), V::D(b)) => a.partial_cmp(&b),
                (a, b) => Some(a.integer().unwrap().cmp(&b.integer().unwrap())),
            }
        }
    };
    use std::cmp::Ordering::*;
    match (operator, ordering) {
        (Compare::NotEqual, ordering) => ordering != Some(Equal),
        (_, None) => false,
        (Compare::Less, Some(o)) => o == Less,
        (Compare::LessOrEqual, Some(o)) => o != Greater,
        (Compare::Greater, Some(o)) => o == Greater,
        (Compare::GreaterOrEqual, Some(o)) => o != Less,
        (Compare::Equal, Some(o)) => o == Equal,
    }
}

/// What the oracle expects of a program: its lines (`None` for one it does not compute), and
/// whether a division by zero ends it.
fn expected(program: &Program) -> (Vec<Option<String>>, bool) {
    let mut state = State::default();
    let divided = state.execute(&program.statements).is_err();
    (state.output, divided)
}

// Running the programs.

fn unique_temp_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "prism_number_programs_{}_{}_{}",
        name,
        nanos,
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ending {
    /// The program ran to its end, printing what the oracle computed.
    Clean,
    /// A division by zero ended it where the oracle said.
    Divided,
}

fn check_seed(seed: u64, root: &Path, cache: &Path) -> Result<Ending, String> {
    let program = program(seed);
    let source = prism_source(&program);
    let (lines, divided) = expected(&program);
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
    let expected_status = if divided { 101 } else { 0 };
    let mut problem = None;
    if output.status.code() != Some(expected_status) {
        problem = Some(format!(
            "status {:?}, expected {}",
            output.status.code(),
            expected_status
        ));
    } else if divided && !stderr.contains("ArithmeticException: / by zero") {
        problem = Some("no ArithmeticException: / by zero on stderr".to_string());
    } else if !divided && !stderr.is_empty() {
        problem = Some("something on stderr".to_string());
    } else if actual.len() != lines.len() {
        problem = Some(format!("{} lines, expected {}", actual.len(), lines.len()));
    } else if let Some((number, (line, want))) = actual
        .iter()
        .zip(&lines)
        .enumerate()
        .find(|(_, (line, want))| want.as_ref().is_some_and(|want| want != *line))
    {
        problem = Some(format!(
            "line {} is `{}`, expected `{}`",
            number + 1,
            line,
            want.as_ref().unwrap()
        ));
    }
    match problem {
        None => {
            let _ = fs::remove_dir_all(&directory);
            Ok(if divided {
                Ending::Divided
            } else {
                Ending::Clean
            })
        }
        Some(problem) => {
            let expected: Vec<String> = lines
                .iter()
                .map(|line| line.clone().unwrap_or_else(|| "<any>".to_string()))
                .collect();
            Err(format!(
                "seed {}: {}\n  stderr:\n{}\n  expected:\n{}\n  the program is {}",
                seed,
                problem,
                indent(&stderr),
                indent(&expected.join("\n")),
                directory.join("main.prism").display()
            ))
        }
    }
}

fn indent(text: &str) -> String {
    text.lines()
        .take(12)
        .map(|line| format!("    {}", line))
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Default)]
struct Tally {
    checked: usize,
    clean: usize,
    divided: usize,
    failures: Vec<String>,
}

fn check_seeds(seeds: Vec<u64>, deadline: Option<Instant>) -> Tally {
    let root = unique_temp_dir("run");
    let queue = Arc::new(Mutex::new(seeds.into_iter()));
    let tally = Arc::new(Mutex::new(Tally::default()));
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
                    tally.checked += 1;
                    match result {
                        Ok(Ending::Clean) => tally.clean += 1,
                        Ok(Ending::Divided) => tally.divided += 1,
                        Err(failure) => tally.failures.push(failure),
                    }
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    let tally = std::mem::take(&mut *tally.lock().unwrap());
    if tally.failures.is_empty() {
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
            println!("number programs: seeds from {} for {} s", first, seconds);
            (
                (first..first + 10_000_000).collect(),
                Some(Instant::now() + Duration::from_secs(seconds)),
            )
        }
        None => {
            let count = std::env::var("PRISM_FUZZ_PROGRAMS")
                .ok()
                .and_then(|count| count.parse::<u64>().ok())
                .unwrap_or(300);
            ((1..=count).collect(), None)
        }
    }
}

/// numeric-tower: Kotlin's numbers, end to end. Each generated program prints what the oracle,
/// which follows Kotlin's rules, computes.
#[test]
fn number_programs_print_what_kotlin_computes() {
    let (seeds, deadline) = seeds_and_deadline();
    if let Ok(path) = std::env::var("PRISM_NUMBER_KOTLIN") {
        write_kotlin(&seeds[..seeds.len().min(2000)], Path::new(&path));
        return;
    }
    let tally = check_seeds(seeds, deadline);
    println!(
        "number programs: {} programs checked: {} ran to their end, {} ended by a division by zero",
        tally.checked, tally.clean, tally.divided
    );
    assert!(
        tally.failures.is_empty(),
        "{} of {} programs differ from the oracle:\n{}",
        tally.failures.len(),
        tally.checked,
        tally.failures.join("\n")
    );
    // The generator still writes programs that run to their end: most of them.
    assert!(
        tally.clean * 3 >= tally.checked * 2,
        "too few programs run to their end"
    );
}

/// One seed: `PRISM_FUZZ_ONE=<seed>` prints its program and what the oracle expects.
#[test]
fn one_number_program() {
    let Some(seed) = std::env::var("PRISM_FUZZ_ONE")
        .ok()
        .and_then(|seed| seed.parse::<u64>().ok())
    else {
        return;
    };
    let program = program(seed);
    println!("{}", prism_source(&program));
    let (lines, divided) = expected(&program);
    for line in lines {
        println!("> {}", line.unwrap_or_else(|| "<any>".to_string()));
    }
    if divided {
        println!("> ArithmeticException: / by zero");
    }
}

/// The programs of `seeds` as one Kotlin file, `main` running each after a line naming its
/// seed, and beside it the oracle's output (`<file>.expected`), for checking the oracle
/// against `kotlinc`: lines the oracle does not compute are written `<any>`.
fn write_kotlin(seeds: &[u64], path: &Path) {
    let mut kotlin = String::new();
    let mut expected_text = String::new();
    kotlin.push_str(HELPERS);
    let mut main = String::from("fun main() {\n");
    for &seed in seeds {
        let program = program(seed);
        let body = program.body.replace("listOf<", "mutableListOf<");
        let _ = writeln!(kotlin, "fun program{}() {{\n{}}}\n", seed, body);
        let _ = writeln!(
            main,
            "    println(\"seed {}\")\n    try {{ program{}() }} catch (e: ArithmeticException) {{ println(\"ArithmeticException: / by zero\") }}",
            seed, seed
        );
        let _ = writeln!(expected_text, "seed {}", seed);
        let (lines, divided) = expected(&program);
        for line in lines {
            let _ = writeln!(
                expected_text,
                "{}",
                line.unwrap_or_else(|| "<any>".to_string())
            );
        }
        if divided {
            let _ = writeln!(expected_text, "ArithmeticException: / by zero");
        }
    }
    main.push_str("}\n");
    kotlin.push_str(&main);
    fs::write(path, kotlin).unwrap();
    fs::write(path.with_extension("expected"), expected_text).unwrap();
}
