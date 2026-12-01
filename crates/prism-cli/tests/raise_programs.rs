//! The generator of `error-unwinding`'s review: programs that hold every kind of value needing
//! cleanup across raise sites of every kind, several frames deep under each kind of boundary,
//! and must release exactly what their frames hold.
//!
//! **The programs.** A chain of two to five functions `lv1` .. `lvK`, each taking an owned
//! argument of one kind (a struct with a drop hook, a list, a struct of a struct and a string, a
//! share, a word, an object of an open class, a string, a function value owning a capture) and
//! holding locals of every kind: those, nullable ones, objects of final classes and of a generic
//! class, closures owning a capture, function values, a value moved on one branch, a `var`
//! replaced whole and through a `mut` member, a destructured struct, values made in a loop.
//! Each calls the next level inside an expression that holds temporaries (a moved argument
//! before it, a string temporary beside it, a moved argument after it). One site of the chain
//! raises when `mode` is 1 and not when it is 0: integer division by zero, an element read out
//! of range, a failed cast to a class, a substring's range, a string's character, a number's
//! format, a dispatched call whose override divides, a property initializer (a half-built
//! object, D13), the checked early read, a top-level value's initializer, a stack overflow, an
//! `insert` out of range beside its moved element, a `removeAt` out of range. The site is
//! before the call of the next level, in an argument beside a moved temporary, inside a loop on
//! its third iteration, after the next level returned, or in the deepest level. The chain runs
//! under one boundary: `main`, an event handler, a composable's body, a side effect or a
//! measure policy.
//!
//! **The oracle.** Every struct with a hook is made by `mk`, which names it uniquely and prints
//! `new <name>`; its hook prints `drop <name>`. A run must print each name made exactly once in
//! a `drop` line (no leak, no double release), print its `P` lines as the boundary's protocol
//! says up to the raise, report the error with its message (and the boundary's line where the
//! program goes on), exit with status 101, and pass `--check-allocations` (the pool's
//! quarantine and the frame check of checked runs armed).
//!
//! With `PRISM_RAISE_INJECT=<n>` each program is also run with an error injected at up to `n`
//! function entries (`--inject-error`, every entry when the program has fewer): no leak, no
//! internal error, no signal, and every name dropped once unless the error was injected into
//! a drop hook, which is fatal by design.
//!
//! A fixed set of seeds runs in the suite. `PRISM_FUZZ_SECONDS=<n>` runs new seeds for `n`
//! seconds from `PRISM_FUZZ_SEED`; `PRISM_FUZZ_PROGRAMS=<n>` changes the fixed set's size;
//! `PRISM_FUZZ_ONE_RAISE=<seed>` prints one program. A failure names its seed and leaves its
//! program under the test's temporary directory.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
}

/// The declarations every program shares. `mk` names each struct with a hook uniquely.
const PRELUDE: &str = "import /prism/core
import /prism/collections/list
import /prism/collections/list_of
import /prism/collections/map_of
import /prism/collections/mutable_list_of
import /prism/collections/set_of
import /prism/text/substring
import /prism/text/to_number
import /prism/compose/layout/column
import /prism/compose/material3/button
import /prism/compose/material3/text
import /prism/compose/runtime/effects
import /prism/compose/runtime/remember
import /prism/compose/runtime/state
import /prism/compose/ui/constraints
import /prism/compose/ui/layout
import /prism/compose/ui/measure_scope
import /prism/compose/ui/run_app

class Ids { var next: Int = 0 }
struct Noisy { val name: String }
operator mut fun Noisy.drop() { println(\"drop \" + name) }
fun mk(ids: Ids, tag: String): Noisy {
    ids.next = ids.next + 1
    val name = tag + ids.next.toString()
    println(\"new \" + name)
    return Noisy(name)
}
fun mkPlain(name: String): Noisy {
    println(\"new \" + name)
    return Noisy(name)
}
struct Two { val a: Noisy, val b: String }
struct Slot { var n: Noisy }
mut fun Slot.change(v: Noisy, z: Int): Int {
    n = v
    return z
}
open class Animal(val name: String, val pet: Noisy) {
    open fun sound(k: Int): Int = 10 / k
}
class Dog(name: String, pet: Noisy) : Animal(name, pet) {
    override fun sound(k: Int): Int = 20 / k
}
class Cat(pet: Noisy) : Animal(\"cat\", pet) {
    override fun sound(k: Int): Int = 30 / k + name.length
}
class Tag(val n: Noisy)
class GBox<T>(val v: T)
class Cell<T>(var v: T)
class Frail(z: Int, val keep: Noisy) {
    val before: String = \"before\" + z.toString()
    val q: Int = 10 / z
    val after: Tag = Tag(mkPlain(\"never\"))
}
class Early(val keep: Noisy) {
    val first: Int = other().length
    val name: String = \"x\" + \"y\"
    fun other(): String = name
}
val BROKEN: Int = 10 / zeroTop()
fun zeroTop(): Int = 0
fun deep(n: Int): Int {
    val s = \"deep\" + n.toString()
    return deep(n + 1) + s.length
}
fun pick(mode: Int, ids: Ids): Animal = if (mode == 0) Dog(\"rex\", mk(ids, \"pd\")) else Cat(mk(ids, \"pc\"))
fun use1(n: Noisy, k: Int): Int = n.name.length * 0 + k
fun use2(n: Noisy, k: Int, m: Noisy): Int = n.name.length * 0 + k + m.name.length * 0
fun sinkNoisy(n: Noisy): Int = 0
fun sinkList(xs: List<Rc<Noisy>>): Int = xs.size * 0
fun sinkTwo(t: Two): Int = t.b.length * 0
fun plusOne(k: Int): Int = k + 1
fun withDefault(n: Noisy, k: Int = 10 / zeroTop()): Int = n.name.length + k
compose fun Keeper(n: Noisy, r: Int) { Text(n.name + r.toString()) }
interface Source<T> { fun get(k: Int): T }
class Tags(val base: Noisy) : Source<Tag> {
    override fun get(k: Int): Tag {
        val held = mkPlain(\"held\")
        return Tag(mkPlain(\"th\" + (10 / k).toString() + held.name))
    }
}
open class Shelf<T>(val item: T) {
    open fun pick(k: Int): T = item
}
class Strict(item: Tag) : Shelf<Tag>(item) {
    override fun pick(k: Int): Tag = if (k == 1) Tag(mkPlain(\"z\" + (5 / (k - 1)).toString())) else item
}
fun viaSource(s: Source<Tag>, k: Int): Int = s.get(k).n.name.length
fun viaShelf(s: Shelf<Tag>, k: Int): Int = s.pick(k).n.name.length
";

/// The line of the drop hook in [`PRELUDE`], one-based: an error injected there is fatal.
fn hook_line() -> usize {
    PRELUDE
        .lines()
        .position(|line| line.starts_with("operator mut fun Noisy.drop"))
        .unwrap()
        + 1
}

/// The kinds of value a level takes as its owned argument and holds as locals.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Noisy,
    List,
    Two,
    Share,
    Word,
    Animal,
    Text,
    Function,
    GenericWord,
    WordCell,
}

const KINDS: [Kind; 10] = [
    Kind::Noisy,
    Kind::List,
    Kind::Two,
    Kind::Share,
    Kind::Word,
    Kind::Animal,
    Kind::Text,
    Kind::Function,
    Kind::GenericWord,
    Kind::WordCell,
];

impl Kind {
    fn type_name(self) -> &'static str {
        match self {
            Kind::Noisy => "Noisy",
            // A struct is no element since the flag day of `kotlin-collections`: its shares are.
            Kind::List => "List<Rc<Noisy>>",
            Kind::Two => "Two",
            Kind::Share => "Rc<Noisy>",
            Kind::Word => "Any",
            Kind::Animal => "Animal",
            Kind::Text => "String",
            Kind::Function => "(Int) -> Int",
            Kind::GenericWord => "GBox<Any>",
            Kind::WordCell => "Cell<Any>",
        }
    }

    /// An expression of a new value of this kind; `prelude` receives statements it needs
    /// first (a function value's capture).
    fn make(self, tag: &str, rng: &mut Rng, prelude: &mut String) -> String {
        match self {
            Kind::Noisy => format!("mk(ids, \"{}\")", tag),
            Kind::List => {
                if rng.chance(50) {
                    format!(
                        "listOf(Rc(mk(ids, \"{}a\")), Rc(mk(ids, \"{}b\")))",
                        tag, tag
                    )
                } else {
                    format!("listOf(Rc(mk(ids, \"{}\")))", tag)
                }
            }
            Kind::Two => format!("Two(mk(ids, \"{}\"), \"s\" + mode.toString())", tag),
            Kind::Share => format!("Rc(mk(ids, \"{}\"))", tag),
            Kind::Word => match rng.below(4) {
                0 => format!("Rc(mk(ids, \"{}\"))", tag),
                1 => format!("Tag(mk(ids, \"{}\"))", tag),
                2 => "\"w\" + mode.toString()".to_string(),
                _ => "(41 + mode)".to_string(),
            },
            Kind::Animal => {
                if rng.chance(50) {
                    format!("Dog(\"d\", mk(ids, \"{}\"))", tag)
                } else {
                    format!("Cat(mk(ids, \"{}\"))", tag)
                }
            }
            Kind::Text => format!("\"t{}\" + mode.toString()", tag),
            Kind::Function => {
                let capture = format!("c{}", tag);
                let _ = writeln!(prelude, "    val {} = mk(ids, \"{}\")", capture, tag);
                format!("{{ k: Int -> {}.name.length + k }}", capture)
            }
            Kind::GenericWord => format!("GBox<Any>(Tag(mk(ids, \"{}\")))", tag),
            Kind::WordCell => format!("Cell<Any>(Rc(mk(ids, \"{}\")))", tag),
        }
    }

    /// An `Int` expression that reads `name`, a value of this kind.
    fn read(self, name: &str) -> String {
        match self {
            Kind::Noisy => format!("{}.name.length", name),
            Kind::List => format!("{}.size", name),
            Kind::Two => format!("({}.b.length + {}.a.name.length)", name, name),
            Kind::Share => format!("{}.name.length", name),
            Kind::Word => format!("(if ({} is String) 1 else 2)", name),
            Kind::Animal => format!("{}.name.length", name),
            Kind::Text => format!("{}.length", name),
            Kind::Function => format!("{}(1)", name),
            Kind::GenericWord | Kind::WordCell => format!("(if ({}.v is Tag) 1 else 2)", name),
        }
    }

    /// A call that consumes `name`, for the kinds that are moved rather than shared.
    fn sink(self, name: &str) -> Option<String> {
        match self {
            Kind::Noisy => Some(format!("sinkNoisy({})", name)),
            Kind::List => Some(format!("sinkList({})", name)),
            Kind::Two => Some(format!("sinkTwo({})", name)),
            _ => None,
        }
    }
}

/// The raise sites: an `Int` expression that raises when `mode` is 1 and not when it is 0,
/// with statements it needs before it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Site {
    Division,
    Element,
    Cast,
    Substring,
    Character,
    NumberFormat,
    Dispatched,
    Initializer,
    EarlyRead,
    TopLevel,
    Overflow,
    Insert,
    RemoveAt,
    Default,
    Thunk,
    GenericOverride,
}

const SITES: [Site; 16] = [
    Site::Division,
    Site::Element,
    Site::Cast,
    Site::Substring,
    Site::Character,
    Site::NumberFormat,
    Site::Dispatched,
    Site::Initializer,
    Site::EarlyRead,
    Site::TopLevel,
    Site::Overflow,
    Site::Insert,
    Site::RemoveAt,
    Site::Default,
    Site::Thunk,
    Site::GenericOverride,
];

impl Site {
    /// [`Site::raw`], its expression returning 0 from the level instead of raising when `mode`
    /// is 2: the twin program's `return` at the raise's point.
    fn code(self, tag: &str) -> (String, String) {
        let (before, expression) = self.raw(tag);
        (
            before,
            format!("(if (mode == 2) return 0 else {})", expression),
        )
    }

    /// The statements before the expression, and the expression.
    fn raw(self, tag: &str) -> (String, String) {
        let none = String::new();
        match self {
            Site::Division => (none, "10 / (1 - mode)".into()),
            Site::Element => (
                none,
                format!("listOf(Rc(mk(ids, \"{}\")))[mode * 3].name.length", tag),
            ),
            Site::Cast => (none, "(pick(mode, ids) as Dog).name.length".into()),
            Site::Substring => (none, "(\"ab\" + \"cd\").substring(0, 2 + mode * 9).length".into()),
            Site::Character => (
                none,
                "(if ((\"ab\" + \"cd\")[mode * 9] == 'a') 1 else 0)".into(),
            ),
            Site::NumberFormat => (
                none,
                "(if (mode == 0) \"12\" else \"1x\").toInt()".into(),
            ),
            Site::Dispatched => (none, "pick(mode, ids).sound(1 - mode)".into()),
            Site::Initializer => (
                none,
                format!("Frail(1 - mode, mk(ids, \"{}\")).q", tag),
            ),
            Site::EarlyRead => (
                none,
                format!(
                    "(if (mode == 0) 3 else Early(mk(ids, \"{}\")).first)",
                    tag
                ),
            ),
            Site::TopLevel => (none, "(if (mode == 0) 1 else BROKEN)".into()),
            Site::Overflow => (none, "(if (mode == 0) 1 else deep(0))".into()),
            Site::Insert => (
                format!(
                    "    val ys{t} = mutableListOf(Rc(mk(ids, \"{t}y\")))\n    ys{t}.add(if (mode == 2) return 0 else if (mode == 1) 6 else 1, Rc(mk(ids, \"{t}i\")))\n",
                    t = tag
                ),
                format!("ys{}.size", tag),
            ),
            Site::RemoveAt => (
                format!("    val zs{t} = mutableListOf(Rc(mk(ids, \"{t}z\")))\n", t = tag),
                format!("zs{}.removeAt(mode * 3).name.length", tag),
            ),
            Site::Thunk => (
                none,
                format!("viaSource(Tags(mk(ids, \"{}\")), 1 - mode)", tag),
            ),
            Site::GenericOverride => (
                none,
                format!("viaShelf(Strict(Tag(mk(ids, \"{}\"))), mode)", tag),
            ),
            Site::Default => (
                none,
                format!("(if (mode == 0) 1 else withDefault(mk(ids, \"{}\")))", tag),
            ),
        }
    }

    /// The first line of the error's report.
    fn message(self) -> &'static str {
        match self {
            Site::Division
            | Site::Dispatched
            | Site::Initializer
            | Site::TopLevel
            | Site::Default
            | Site::Thunk
            | Site::GenericOverride => "ArithmeticException: / by zero",
            Site::Element | Site::Insert | Site::RemoveAt => "IndexOutOfBoundsException: Index ",
            Site::Cast => "ClassCastException: ",
            Site::Substring => "IndexOutOfBoundsException: Range ",
            Site::Character => "IndexOutOfBoundsException: Index ",
            Site::NumberFormat => "NumberFormatException: For input string: \"1x\"",
            Site::EarlyRead => "UninitializedPropertyAccessException:",
            Site::Overflow => "panic: stack overflow",
        }
    }
}

/// Where in its level the raise site is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Position {
    Before,
    Argument,
    Loop,
    After,
    Reassign,
}

/// The boundary the chain runs under.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Boundary {
    Main,
    Handler,
    Composable,
    Effect,
    Measure,
}

const BOUNDARIES: [Boundary; 5] = [
    Boundary::Main,
    Boundary::Handler,
    Boundary::Composable,
    Boundary::Effect,
    Boundary::Measure,
];

impl Boundary {
    fn line(self) -> Option<&'static str> {
        match self {
            Boundary::Main => None,
            Boundary::Handler => Some("  uncaught in an event handler"),
            Boundary::Composable => Some("  uncaught in a composable"),
            Boundary::Effect => Some("  uncaught in a side effect"),
            Boundary::Measure => Some("  uncaught in a measurement"),
        }
    }
}

struct Program {
    source: String,
    /// The same program with the raise replaced by a `return` from its level.
    twin: String,
    /// The level whose site raises.
    raise_level: usize,
    events: Option<String>,
    site: Site,
    boundary: Boundary,
}

/// A local a level holds: its name, its kind, and whether it can still be read.
struct Local {
    name: String,
    kind: Kind,
    usable: bool,
}

fn level(
    rng: &mut Rng,
    index: usize,
    depth: usize,
    argument: Kind,
    next_argument: Kind,
    raise: Option<(Site, Position)>,
) -> String {
    let mut body = String::new();
    let mut locals: Vec<Local> = vec![Local {
        name: "a".into(),
        kind: argument,
        usable: true,
    }];
    let tag = |k: &str| format!("L{}{}", index, k);
    // Locals of every kind.
    for number in 0..1 + rng.below(5) {
        let kind = KINDS[rng.below(KINDS.len())];
        let name = format!("v{}", number);
        let mut before = String::new();
        let value = kind.make(&tag(&name), rng, &mut before);
        body.push_str(&before);
        let declared = if rng.chance(30) { "var" } else { "val" };
        let _ = writeln!(
            body,
            "    {} {}: {} = {}",
            declared,
            name,
            kind.type_name(),
            value
        );
        // A `var` replaced whole before anything raises past it.
        if declared == "var" && rng.chance(50) {
            let mut before = String::new();
            let value = kind.make(&tag(&format!("{}r", name)), rng, &mut before);
            body.push_str(&before);
            let _ = writeln!(body, "    {} = {}", name, value);
        }
        locals.push(Local {
            name,
            kind,
            usable: true,
        });
    }
    // A nullable, a generic box, a closure owning a capture, a destructured struct, a slot.
    if rng.chance(40) {
        let _ = writeln!(
            body,
            "    val n0: Noisy? = if (mode > 5) null else mk(ids, \"{}\")",
            tag("n")
        );
        let _ = writeln!(
            body,
            "    val n1: Noisy? = if (mode < 5) null else mk(ids, \"{}\")",
            tag("m")
        );
        locals.push(Local {
            name: "(n0?.name?.length ?: 0)".into(),
            kind: Kind::Text,
            usable: false,
        });
    }
    if rng.chance(40) {
        let _ = writeln!(
            body,
            "    val g0 = GBox(Tag(mk(ids, \"{}\")))\n    val g1: GBox<Animal> = GBox(pick(0, ids))",
            tag("g")
        );
    }
    if rng.chance(40) {
        let _ = writeln!(
            body,
            "    val k0 = mk(ids, \"{}\")\n    val f0 = {{ k: Int -> k0.name.length + k }}\n    val f1: (Int) -> Int = {{ k: Int -> plusOne(k) }}",
            tag("k")
        );
    }
    if rng.chance(40) {
        let _ = writeln!(
            body,
            "    val (a as d0, b as d1) = Two(mk(ids, \"{}\"), \"d\" + mode.toString())",
            tag("d")
        );
    }
    if rng.chance(40) {
        let _ = writeln!(
            body,
            "    var s0 = Slot(mk(ids, \"{}\"))\n    val s1 = s0.change(mk(ids, \"{}\"), 2)",
            tag("s"),
            tag("t")
        );
    }
    // Kotlin's collections holding objects (`kotlin-collections`): an `ArrayList`, a map and a
    // set, one element added after the others.
    if rng.chance(40) {
        let _ = writeln!(
            body,
            "    val k5 = mutableListOf<Tag>(Tag(mk(ids, \"{}\")))\n    val k6 = mutableMapOf<String, Tag>()\n    k6[\"k\"] = Tag(mk(ids, \"{}\"))\n    val k7 = mutableSetOf<Tag>(Tag(mk(ids, \"{}\")))\n    k5.add(Tag(mk(ids, \"{}\")))",
            tag("c"),
            tag("e"),
            tag("f"),
            tag("h")
        );
        // The `for` loop's index form over the list, reached as itself and as an `Iterable`
        // (D6 of `kotlin-collections`), its variable and the element's word held across the
        // calls of the body; and `get` and `size` inline through the interface.
        if rng.chance(70) {
            let _ = writeln!(
                body,
                "    var k8 = 0\n    val k9: Iterable<Tag> = k5\n    for (k in k5) k8 = k8 + k.n.name.length + plusOne(0)\n    for (k in k9) k8 = k8 + k.n.name.length\n    k8 = k8 + k5[k5.size - 1].n.name.length"
            );
        }
    }
    // A word read by sharing out of a cell's `var` field, then the field replaced.
    if rng.chance(30) {
        let _ = writeln!(
            body,
            "    val c0: Cell<Any> = Cell<Any>(Tag(mk(ids, \"{}\")))\n    val c1: Any = c0.v\n    c0.v = Rc(mk(ids, \"{}\"))",
            tag("c"),
            tag("q")
        );
        locals.push(Local {
            name: "c1".into(),
            kind: Kind::Word,
            usable: true,
        });
    }
    // A value moved on one branch.
    let movable: Vec<usize> = (0..locals.len())
        .filter(|&i| locals[i].kind.sink(&locals[i].name).is_some())
        .collect();
    if !movable.is_empty() && rng.chance(50) {
        let chosen = movable[rng.below(movable.len())];
        let sink = locals[chosen].kind.sink(&locals[chosen].name).unwrap();
        let condition = if rng.chance(50) {
            "mode == 0"
        } else {
            "mode != 0"
        };
        let _ = writeln!(body, "    if ({}) {{ {} }}", condition, sink);
        locals[chosen].usable = false;
    }
    let raise_here = |position: Position| match raise {
        Some((site, at)) if at == position => Some(site),
        _ => None,
    };
    let mut sum = vec!["0".to_string()];
    if let Some(site) = raise_here(Position::Before) {
        let (before, expression) = site.code(&tag("e"));
        body.push_str(&before);
        let _ = writeln!(body, "    val e0 = {}", expression);
        sum.push("e0".into());
    }
    if let Some(site) = raise_here(Position::Argument) {
        let (before, expression) = site.code(&tag("e"));
        body.push_str(&before);
        let _ = writeln!(
            body,
            "    val e1 = use2(mk(ids, \"{}\"), {}, mk(ids, \"{}\"))",
            tag("u"),
            expression,
            tag("w")
        );
        sum.push("e1".into());
    }
    // A `var` holding a value while the value that replaces it raises.
    if let Some(site) = raise_here(Position::Reassign) {
        let (before, expression) = site.code(&tag("e"));
        body.push_str(&before);
        let _ = writeln!(
            body,
            "    var h0 = mk(ids, \"{}\")\n    h0 = mk(ids, \"{}\" + ({}).toString())",
            tag("h"),
            tag("j"),
            expression
        );
        sum.push("h0.name.length".into());
    }
    // A `var` moved and replaced on each iteration of a loop around a raising call.
    if rng.chance(30) {
        let _ = writeln!(
            body,
            "    var mv = mk(ids, \"{}\")\n    for (i in 0..2) {{\n        val used = sinkNoisy(mv)\n        mv = mk(ids, \"{}\" + (used + plusOne(i)).toString())\n    }}",
            tag("mv"),
            tag("mw")
        );
        sum.push("mv.name.length".into());
    }
    // A loop that makes and moves a value on each iteration, raising on the third.
    if raise_here(Position::Loop).is_some() || rng.chance(30) {
        let _ = writeln!(body, "    var acc = 0\n    for (i in 0..2) {{");
        let _ = writeln!(body, "        val t = mk(ids, \"{}\")", tag("i"));
        match raise_here(Position::Loop) {
            Some(site) => {
                let (before, expression) = site.code(&tag("e"));
                let before = before.replace("\n    ", "\n        ");
                if !before.is_empty() {
                    let _ = write!(body, "    {}", before);
                }
                let _ = writeln!(
                    body,
                    "        acc = acc + use1(t, if (i == 2) {} else i)",
                    expression
                );
            }
            None => {
                let _ = writeln!(body, "        acc = acc + use1(t, i)");
            }
        }
        let _ = writeln!(body, "    }}");
        sum.push("acc".into());
    }
    // The call of the next level, inside an expression that holds temporaries.
    if index < depth {
        let mut before = String::new();
        let argument = next_argument.make(&tag("x"), rng, &mut before);
        body.push_str(&before);
        let call = format!("lv{}(mode, ids, {})", index + 1, argument);
        let expression = match rng.below(4) {
            0 => call,
            1 => format!("use1(mk(ids, \"{}\"), {})", tag("p"), call),
            2 => format!("(\"q\" + mode.toString()).length + {}", call),
            _ => format!(
                "use2(mk(ids, \"{}\"), {}, mk(ids, \"{}\"))",
                tag("p"),
                call,
                tag("r")
            ),
        };
        let _ = writeln!(body, "    val r0 = {}", expression);
        sum.push("r0".into());
    }
    if let Some(site) = raise_here(Position::After) {
        let (before, expression) = site.code(&tag("e"));
        body.push_str(&before);
        let _ = writeln!(body, "    val e2 = {}", expression);
        sum.push("e2".into());
    }
    for local in &locals {
        if local.usable && rng.chance(70) {
            sum.push(local.kind.read(&local.name));
        }
    }
    format!(
        "fun lv{}(mode: Int, ids: Ids, a: {}): Int {{\n{}    return {}\n}}\n",
        index,
        argument.type_name(),
        body,
        sum.join(" + ")
    )
}

fn program(seed: u64) -> Program {
    let mut rng = Rng::new(seed);
    let depth = 2 + rng.below(4);
    let arguments: Vec<Kind> = (0..=depth).map(|_| KINDS[rng.below(KINDS.len())]).collect();
    let site = SITES[rng.below(SITES.len())];
    let raise_level = 1 + rng.below(depth);
    let position = if raise_level == depth {
        [
            Position::Before,
            Position::Argument,
            Position::Loop,
            Position::Reassign,
        ][rng.below(4)]
    } else {
        [
            Position::Before,
            Position::Argument,
            Position::Loop,
            Position::After,
            Position::Reassign,
        ][rng.below(5)]
    };
    let boundary = BOUNDARIES[rng.below(BOUNDARIES.len())];
    let mut source = String::from(PRELUDE);
    for index in 1..=depth {
        let raise = (index == raise_level).then_some((site, position));
        source.push_str(&level(
            &mut rng,
            index,
            depth,
            arguments[index],
            arguments.get(index + 1).copied().unwrap_or(Kind::Noisy),
            raise,
        ));
    }
    // The chain's entry, given the mode: its argument made in place.
    let mut before = String::new();
    let argument = arguments[1].make("top", &mut rng, &mut before);
    let _ = write!(
        source,
        "fun chain(mode: Int, ids: Ids): Int {{\n{}    return lv1(mode, ids, {})\n}}\n",
        before, argument
    );
    let run = "println(\"P start\" + m.toString())\n        val r = chain(if (m == 1) 1 else 0, ids)\n        println(\"P done\" + m.toString() + \" \" + (r * 0).toString())";
    let events = "click \"go\"\nclick \"go\"\nclick \"go\"\n".to_string();
    let (main, events) = match boundary {
        Boundary::Main => (
            "fun main() {\n    val ids = Ids()\n    for (m in 0..2) {\n        RUN\n    }\n}\n"
                .replace("RUN", run),
            None,
        ),
        Boundary::Handler => (
            "compose fun Screen(ids: Ids) {\n    val clicks = remember { mutableStateOf(0) }\n    Column {\n        Text(\"Clicks: ${clicks.value}\")\n        Button(onClick = {\n        val m = clicks.value\n        clicks.value = m + 1\n        RUN\n        }) { Text(\"go\") }\n    }\n}\nfun main() {\n    val ids = Ids()\n    runApp(width = 400, height = 300) { Screen(ids) }\n}\n"
                .replace("RUN", run),
            Some(events),
        ),
        Boundary::Composable => (
            "compose fun Screen(ids: Ids) {\n    val clicks = remember { mutableStateOf(0) }\n    val kept = remember { Rc(mk(ids, \"kept\")) }\n    val m = clicks.value\n    println(\"P start\" + m.toString())\n    val r = chain(if (m == 1 && ids.next % 2 == 0) 1 else 0, ids)\n    Column {\n        Keeper(mk(ids, \"kp\"), chain(if (m == 1) 1 else 0, ids))\n        Text(\"Value: \" + (r + kept.name.length * 0).toString())\n        Button(onClick = { clicks.value = clicks.value + 1 }) { Text(\"go\") }\n    }\n}\nfun main() {\n    val ids = Ids()\n    runApp(width = 400, height = 300) { Screen(ids) }\n}\n"
                .to_string(),
            Some(events),
        ),
        Boundary::Effect => (
            "compose fun Screen(ids: Ids) {\n    val clicks = remember { mutableStateOf(0) }\n    val m = clicks.value\n    SideEffect {\n        RUN\n    }\n    Column {\n        Text(\"Clicks: \" + m.toString())\n        Button(onClick = { clicks.value = clicks.value + 1 }) { Text(\"go\") }\n    }\n}\nfun main() {\n    val ids = Ids()\n    runApp(width = 400, height = 300) { Screen(ids) }\n}\n"
                .replace("RUN", run),
            Some(events),
        ),
        Boundary::Measure => (
            "compose fun Screen(ids: Ids) {\n    val clicks = remember { mutableStateOf(0) }\n    val m = clicks.value\n    Column {\n        Button(onClick = { clicks.value = clicks.value + 1 }) { Text(\"go\") }\n        Layout(content = { Text(\"in\") }) { measurables, constraints ->\n            RUN\n            layout(10 + r * 0, 10) { }\n        }\n    }\n}\nfun main() {\n    val ids = Ids()\n    runApp(width = 400, height = 300) { Screen(ids) }\n}\n"
                .replace("RUN", run),
            Some(events),
        ),
    };
    source.push_str(&main);
    let twin = source.replace(") 1 else 0, ids)", ") 2 else 0, ids)");
    Program {
        source,
        twin,
        raise_level,
        events,
        site,
        boundary,
    }
}

fn unique_temp_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "prism_raise_programs_{}_{}_{}",
        name,
        nanos,
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn run(
    directory: &Path,
    cache: &Path,
    program: &Program,
    inject: Option<&str>,
) -> (Option<i32>, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_prism"));
    command
        .current_dir(directory)
        .env("PRISM_CACHE", cache)
        .args(["run", "--check-allocations"]);
    if let Some(inject) = inject {
        command.arg(format!("--inject-error={}", inject));
    }
    if program.events.is_some() {
        command.args(["--headless", "--events", "events.txt"]);
    }
    command.arg("main.prism");
    let output = command.output().expect("failed to execute prism CLI");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

/// Each name made printed in exactly one `drop` line, and nothing dropped that was not made.
fn balance(stdout: &str) -> Result<(), String> {
    let mut counts: BTreeMap<&str, i64> = BTreeMap::new();
    for line in stdout.lines() {
        if let Some(name) = line.strip_prefix("new ") {
            *counts.entry(name).or_default() += 1;
        } else if let Some(name) = line.strip_prefix("drop ") {
            *counts.entry(name).or_default() -= 1;
        }
    }
    let wrong: Vec<String> = counts
        .iter()
        .filter(|(_, count)| **count != 0)
        .map(|(name, count)| {
            if *count > 0 {
                format!("{} never dropped", name)
            } else {
                format!("{} dropped {} times too many", name, -count)
            }
        })
        .collect();
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join(", "))
    }
}

/// The `P` lines the boundary's protocol prints: the runs 0 and 2 finish, run 1 raises.
fn protocol(program: &Program, stdout: &str) -> Result<(), String> {
    let lines: Vec<&str> = stdout
        .lines()
        .filter(|line| line.starts_with("P "))
        .collect();
    let expected: &[&str] = match program.boundary {
        Boundary::Main => &["P start0", "P done0 0", "P start1"],
        Boundary::Handler => &["P start0", "P done0 0", "P start1", "P start2", "P done2 0"],
        Boundary::Effect | Boundary::Measure => &[
            "P start0",
            "P done0 0",
            "P start1",
            "P start2",
            "P done2 0",
            "P start3",
            "P done3 0",
        ],
        Boundary::Composable => &["P start0", "P start1", "P start2", "P start3"],
    };
    if lines == expected {
        Ok(())
    } else {
        Err(format!(
            "protocol lines {:?}, expected {:?}",
            lines, expected
        ))
    }
}

/// The `drop` lines of the raising level's own values in the run of mode 1: from its `P start1`
/// line to the next `P` line, the values made at the site itself left out (the raise makes them,
/// the twin's `return` does not).
fn released_by_level(stdout: &str, level: usize) -> Vec<String> {
    let own = format!("drop L{}", level);
    let site = format!("drop L{}e", level);
    stdout
        .lines()
        .skip_while(|line| *line != "P start1")
        .skip(1)
        .take_while(|line| !line.starts_with("P "))
        .filter(|line| line.starts_with(&own) && !line.starts_with(&site))
        .map(str::to_string)
        .collect()
}

fn check_seed(seed: u64, root: &Path, cache: &Path) -> Result<(), String> {
    let program = program(seed);
    let directory = root.join(format!("seed-{}", seed));
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("main.prism"), &program.source).unwrap();
    if let Some(events) = &program.events {
        fs::write(directory.join("events.txt"), events).unwrap();
    }
    let fail = |problem: String, stderr: &str| {
        Err(format!(
            "seed {} ({:?} under {:?}): {}\n  stderr:\n{}\n  the program is {}",
            seed,
            program.site,
            program.boundary,
            problem,
            stderr
                .lines()
                .take(14)
                .map(|line| format!("    {}", line))
                .collect::<Vec<_>>()
                .join("\n"),
            directory.join("main.prism").display()
        ))
    };
    let (status, stdout, stderr) = run(&directory, cache, &program, None);
    let first = stderr.lines().next().unwrap_or("");
    if status != Some(101) {
        return fail(format!("status {:?}", status), &stderr);
    }
    if stderr.contains("allocation check") || stderr.contains("internal error") {
        return fail("the check failed".into(), &stderr);
    }
    if !first.starts_with(program.site.message()) {
        return fail(format!("the report starts `{}`", first), &stderr);
    }
    if let Some(line) = program.boundary.line() {
        if !stderr.lines().any(|l| l == line) {
            return fail(format!("no line `{}`", line), &stderr);
        }
    }
    if let Err(problem) = balance(&stdout).and_then(|()| protocol(&program, &stdout)) {
        return fail(problem, &stderr);
    }
    // The twin returns where the program raises: the raising level releases its values in the
    // same order (D5), and the twin balances and ends normally.
    if program.boundary != Boundary::Composable {
        let twin_directory = directory.join("twin");
        fs::create_dir_all(&twin_directory).unwrap();
        fs::write(twin_directory.join("main.prism"), &program.twin).unwrap();
        if let Some(events) = &program.events {
            fs::write(twin_directory.join("events.txt"), events).unwrap();
        }
        let (twin_status, twin_stdout, twin_stderr) = run(&twin_directory, cache, &program, None);
        if twin_status != Some(0) {
            return fail(format!("the twin's status {:?}", twin_status), &twin_stderr);
        }
        if let Err(problem) = balance(&twin_stdout) {
            return fail(format!("the twin: {}", problem), &twin_stderr);
        }
        let raised = released_by_level(&stdout, program.raise_level);
        let returned = released_by_level(&twin_stdout, program.raise_level);
        if raised != returned {
            return fail(
                format!(
                    "level {} releases {:?} on the raise, {:?} on the twin's return",
                    program.raise_level, raised, returned
                ),
                &stderr,
            );
        }
    }
    // Injection at the entries of bodies.
    let limit = std::env::var("PRISM_RAISE_INJECT")
        .ok()
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or(0);
    if limit > 0 {
        let (_, _, counted) = run(&directory, cache, &program, Some("count"));
        let count = counted
            .lines()
            .rev()
            .find_map(|line| {
                line.strip_prefix("inject: ")?
                    .strip_suffix(" function entries")?
                    .parse::<u64>()
                    .ok()
            })
            .unwrap_or(0);
        let mut rng = Rng::new(seed ^ 0x5555);
        let entries: Vec<u64> = if count <= limit {
            (1..=count).collect()
        } else {
            (0..limit).map(|_| 1 + rng.next() % count).collect()
        };
        let hook = format!("  at main.prism:{}:", hook_line());
        for at in entries {
            let (status, stdout, stderr) = run(&directory, cache, &program, Some(&at.to_string()));
            let problem = if status.is_none() {
                Some("a signal".to_string())
            } else if stderr.contains("allocation check") || stderr.contains("internal error") {
                Some("the check failed".to_string())
            } else if stderr.contains(&hook) || stderr.contains("stack overflow") {
                None
            } else {
                balance(&stdout).err()
            };
            if let Some(problem) = problem {
                return fail(
                    format!("injected at entry {} of {}: {}", at, count, problem),
                    &stderr,
                );
            }
        }
    }
    let _ = fs::remove_dir_all(&directory);
    Ok(())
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
            println!("raise programs: seeds from {} for {} s", first, seconds);
            (
                (first..first + 10_000_000).collect(),
                Some(Instant::now() + Duration::from_secs(seconds)),
            )
        }
        None => {
            let count = std::env::var("PRISM_FUZZ_PROGRAMS")
                .ok()
                .and_then(|count| count.parse::<u64>().ok())
                .unwrap_or(40);
            ((1..=count).collect(), None)
        }
    }
}

/// execution: a raise releases what the frames it leaves hold, once each, as a `return` at
/// that point would, under every boundary.
#[test]
fn raise_programs_release_what_their_frames_hold() {
    let (seeds, deadline) = seeds_and_deadline();
    let (checked, failures) = check_seeds(seeds, deadline);
    println!("raise programs: {} programs checked", checked);
    assert!(
        failures.is_empty(),
        "{} of {} programs failed:\n{}",
        failures.len(),
        checked,
        failures.join("\n")
    );
}

/// An app of every kind of layout node, whose state changes twice: the source of
/// [`an_error_at_any_entry_leaves_every_layout_node_its_policy`].
const LAYOUT_NODES: &str = "import /prism/core
import /prism/compose/layout/box
import /prism/compose/layout/column
import /prism/compose/layout/row
import /prism/compose/layout/spacer
import /prism/compose/material3/button
import /prism/compose/material3/text
import /prism/compose/runtime/remember
import /prism/compose/runtime/state
import /prism/compose/ui/constraints
import /prism/compose/ui/layout
import /prism/compose/ui/measure_scope
import /prism/compose/ui/modifier
import /prism/compose/ui/run_app

compose fun Screen() {
    val clicks = remember { mutableStateOf(0) }
    Column {
        Row { Text(\"n \" + clicks.value.toString()); Spacer(Modifier) }
        Box { Text(\"box\") }
        Layout(content = { Text(\"in\") }) { measurables, constraints -> layout(10 + clicks.value, 10) { } }
        Button(onClick = { clicks.value = clicks.value + 1 }) { Text(\"go\") }
    }
}
fun main() { runApp(width = 400, height = 300) { Screen() } }
";

/// ui: "An error at any entry of a composition leaves every layout node its policy" (review R1
/// of `error-unwinding`): an error injected at each entry of an app of every kind of layout
/// node, a first composition and two recompositions, is reported and never leaves a node that
/// a layout pass finds without a measure policy, which a misuse would end the program for.
#[test]
fn an_error_at_any_entry_leaves_every_layout_node_its_policy() {
    let root = unique_temp_dir("layout-nodes");
    fs::write(root.join("main.prism"), LAYOUT_NODES).unwrap();
    fs::write(
        root.join("events.txt"),
        "click \"go\"\nclick \"go\"\ndump\n",
    )
    .unwrap();
    let program = Program {
        source: String::new(),
        twin: String::new(),
        raise_level: 0,
        events: Some(String::new()),
        site: Site::Division,
        boundary: Boundary::Handler,
    };
    let cache = root.join("cache");
    let (status, _, counted) = run(&root, &cache, &program, Some("count"));
    assert_eq!(status, Some(0), "{}", counted);
    let count = counted
        .lines()
        .find_map(|line| {
            line.strip_prefix("inject: ")?
                .strip_suffix(" function entries")?
                .parse::<u64>()
                .ok()
        })
        .expect("the count of entries");
    let queue = Arc::new(Mutex::new(1..=count));
    let failures = Arc::new(Mutex::new(Vec::new()));
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let handles: Vec<_> = (0..workers)
        .map(|worker| {
            let (queue, failures, root) = (Arc::clone(&queue), Arc::clone(&failures), root.clone());
            let events = program.events.clone();
            std::thread::spawn(move || {
                let program = Program {
                    source: String::new(),
                    twin: String::new(),
                    raise_level: 0,
                    events,
                    site: Site::Division,
                    boundary: Boundary::Handler,
                };
                let cache = root.join(format!("cache-{}", worker));
                loop {
                    let Some(at) = queue.lock().unwrap().next() else {
                        break;
                    };
                    let (status, _, stderr) = run(&root, &cache, &program, Some(&at.to_string()));
                    let fatal = stderr.contains("misuse")
                        || stderr.contains("internal error")
                        || stderr.contains("allocation check");
                    if status.is_none() || fatal {
                        failures.lock().unwrap().push(format!(
                            "entry {} of {}: {:?}\n{}",
                            at, count, status, stderr
                        ));
                    }
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    let failures = failures.lock().unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let _ = fs::remove_dir_all(&root);
}

/// One seed: `PRISM_FUZZ_ONE_RAISE=<seed>` prints its program.
#[test]
fn one_raise_program() {
    let Some(seed) = std::env::var("PRISM_FUZZ_ONE_RAISE")
        .ok()
        .and_then(|seed| seed.parse::<u64>().ok())
    else {
        return;
    };
    let program = program(seed);
    println!("{}", program.source);
    if let Some(events) = program.events {
        println!("--- events\n{}", events);
    }
}
