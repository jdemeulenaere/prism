//! The differential generator of `generic-classes` (tasks 7.1 and 7.2, "What a reviewer should
//! attack" in its design): each generated program is written twice, with generic classes,
//! generic interfaces and generic functions, and as its erasure written by hand, and the two
//! must behave alike.
//!
//! **The programs.** One to three generic classes `G<k><T>`, open or final, each holding a
//! `var a: T` and a `val b: T?`, with members that return, take and replace a `T`
//! (`get`, `put`, `orElse`, an open `pick`, `same`, a template over `T` in `toString` and
//! `text`, and `again`, which calls a generic function from the class's own body); a class
//! `H<k><T>` holding a `G<k><T>`; a class `P<A, B>` of two parameters whose `flip` swaps them;
//! subclasses of the open ones, with concrete arguments (`C<m> : G<k><Long>`) overriding `pick`
//! at the concrete type, or forwarding their own parameter (`F<m><U> : G<k><U>`); one or two
//! generic interfaces, a source `Src<j><T>` with a default body that prints a `T` and a sink
//! `Sink<j><T>` with a default body that calls the abstract member twice, implemented at a
//! concrete type (a typed override, reached through a thunk) and by a generic class; and
//! generic functions `wrap<k>`, `unwrap<k>` and `swap<k>` over each class. The type arguments
//! are `Int`, `Long`, `Double`, `Int?`, `String`, a class `Pet` and an interface `Named`.
//!
//! `main` constructs each of them at several arguments and reads, writes, replaces and
//! compound-assigns their properties; calls their members through the class, through a
//! superclass with arguments, and through the interfaces; reads values in templates whose
//! later parts write what earlier parts read; compares them with `==`; captures them in
//! closures; reads them into `Any?` and tests them with `is`; loops over reads and writes;
//! and calls the generic functions at each argument.
//!
//! **The oracle.** The erasure written by hand, in the language without generic classes: each
//! `G<k><T>` is a class `G<k>` whose type-parameter positions are `Any?`, each read at a
//! concrete type a cast (`(v.get() as Int)`), each argument given as it is, each typed override
//! a member taking `Any?` and casting on entry, each generic function an ordinary function over
//! `Any?` with the casts written at its calls, and each template over a `T` a template over
//! `(x ?: "null")`. Both forms must be accepted, and `prism run --check-allocations` must give
//! them the same exit status and output: no use after a release, no leak, every word read at
//! the type it holds.
//!
//! Group 9 adds object expressions and SAM conversions of the generic interfaces: an object of
//! `Src<j><K>` and `Sink<j><K>` written in `main` with a typed override and a capture, one made
//! by a generic class's member (`SrcG<j>.again()`) and by a generic function (`constant<j>`), a
//! `fun interface Pick<T>` made from lambdas typed by written arguments, by the expected type
//! and by the lambda's own parameter types, and by a generic function (`chooser`); the library's
//! `Comparator<K>` from a lambda, and a class `Rank : Comparable<Rank>` ordered with `<` and by
//! a generic function bounded by `Comparable` (`higher`). Their erasures are `fun interface`s
//! over `Any?` (`Pick`, `Order`), objects over `Any?` with casts, and `Rank` compared by hand.
//!
//! The review adds joins and bounded subclasses: a plain `Base<j><n>` in the first file, a
//! generic `Join<j><n><T> : Base<j><n>(...), Src<j><K>` in the second (its own unit defines
//! the thunk between the two forms), and in `main`'s file a subclass overriding the joined
//! member and one that does not, each called through its class, its base and the interface;
//! and subclasses `NB<k><T : Named>` and `PB<k><T : Pet>` of the open classes, calling their
//! bound's members on what `G<k>`'s members give and giving it where the bound is expected.
//! Erased, the base's member is `produceTyped()` and `Join`'s `produce()` calls it.
//!
//! A fixed set of seeds runs in the suite; `PRISM_FUZZ_SECONDS=<n>` runs new seeds for `n`
//! seconds from `PRISM_FUZZ_SEED`, `PRISM_FUZZ_PROGRAMS=<n>` changes the fixed set's size, and
//! `PRISM_FUZZ_ONE_GENERIC=<seed>` prints and runs one seed. A failure names its seed and
//! leaves both programs under the test's temporary directory.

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

    fn pick<T: Clone>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())].clone()
    }
}

/// A type argument.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Int,
    Long,
    Double,
    NullableInt,
    Text,
    Pet,
    Named,
}

const KINDS: [Kind; 7] = [
    Kind::Int,
    Kind::Long,
    Kind::Double,
    Kind::NullableInt,
    Kind::Text,
    Kind::Pet,
    Kind::Named,
];

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Int => "Int",
            Kind::Long => "Long",
            Kind::Double => "Double",
            Kind::NullableInt => "Int?",
            Kind::Text => "String",
            Kind::Pet => "Pet",
            Kind::Named => "Named",
        }
    }

    /// A value of the kind, as an expression of exactly that type.
    fn literal(self, rng: &mut Rng) -> String {
        let n = rng.below(20);
        match self {
            Kind::Int => format!("{}", n),
            Kind::Long => format!("{}L", n * 1000),
            Kind::Double => format!("{}.5", n),
            Kind::NullableInt => {
                if rng.chance(40) {
                    "nothing()".to_string()
                } else {
                    format!("some({})", n)
                }
            }
            Kind::Text => format!("\"t{}\"", n),
            Kind::Pet => format!("Pet({})", n),
            Kind::Named => format!("named({})", n),
        }
    }

    /// `e`, of this kind, as something `println` prints alike in both forms.
    fn show(self, e: &str) -> String {
        match self {
            Kind::Int | Kind::Long | Kind::Double | Kind::Text => e.to_string(),
            Kind::NullableInt => format!("({} ?: -1)", e),
            Kind::Pet => format!("{}.id", e),
            Kind::Named => format!("{}.name()", e),
        }
    }

    /// An `Int` measured from `e`, of this kind.
    fn measure(self, e: &str) -> String {
        match self {
            Kind::Int => e.to_string(),
            Kind::Long => format!("({}).toInt()", e),
            Kind::Double => format!("({}).toInt()", e),
            Kind::NullableInt => format!("({} ?: -1)", e),
            Kind::Text => format!("{}.length", e),
            Kind::Pet => format!("{}.id", e),
            Kind::Named => format!("{}.name().length", e),
        }
    }

    /// A value of this kind made from `a` and `b`, both of it.
    fn combine(self, a: &str, b: &str) -> String {
        match self {
            Kind::Int | Kind::Long | Kind::Double | Kind::Text => format!("{} + {}", a, b),
            Kind::NullableInt => format!("plus({}, {})", a, b),
            Kind::Pet => format!("if ({a}.id > {b}.id) {a} else {b}"),
            Kind::Named => b.to_string(),
        }
    }

    /// A compound assignment's operator and operand, for the kinds that have one.
    fn compound(self) -> Option<(&'static str, &'static str)> {
        match self {
            Kind::Int => Some(("+", "2")),
            Kind::Long => Some(("-", "3L")),
            Kind::Double => Some(("*", "2.0")),
            Kind::Text => Some(("+", "\"!\"")),
            _ => None,
        }
    }

    /// Whether a value of the kind is an object, compared by `==` as its identity.
    fn is_object(self) -> bool {
        matches!(self, Kind::Pet | Kind::Named)
    }
}

/// Text written in the two forms at once.
#[derive(Default)]
struct Two {
    generic: String,
    erased: String,
}

impl Two {
    fn line(&mut self, generic: impl AsRef<str>, erased: impl AsRef<str>) {
        let _ = writeln!(self.generic, "{}", generic.as_ref());
        let _ = writeln!(self.erased, "{}", erased.as_ref());
    }

    fn both(&mut self, text: impl AsRef<str>) {
        self.line(text.as_ref(), text.as_ref());
    }
}

/// `(e as K)`, the erased form of a read at the kind.
fn cast(e: &str, kind: Kind) -> String {
    format!("({} as {})", e, kind.name())
}

/// The erased form of `"...${x}..."` over a `T`: a word printed as its text, `null` as `null`.
fn word_text(e: &str) -> String {
    format!("({} ?: \"null\")", e)
}

/// A generic class `G<k><T>`.
struct GenericClass {
    open: bool,
    /// Whether `toString` is overridden with a template over `T`.
    text: bool,
}

/// A subclass of an open `G<k>`.
enum Subclass {
    /// `C<m> : G<k><K>`, overriding `pick` at `K`.
    Concrete { base: usize, kind: Kind },
    /// `F<m><U> : G<k><U>`, overriding `pick` over `U`.
    Forwarding { base: usize },
}

/// Whether programs are split over files, so that calls reach overrides declared in another
/// file, whose form is read from their supertypes' entries (task 10.1).
const MULTI_FILE: bool = true;

struct Program {
    classes: Vec<GenericClass>,
    /// Whether `H<k>` and `P` are declared.
    holder: bool,
    pair: bool,
    subclasses: Vec<Subclass>,
    /// Per interface index: the concrete kinds implemented, besides the generic implementation.
    sources: Vec<Vec<Kind>>,
    sinks: Vec<Vec<Kind>>,
    /// Per interface: whether `Src<j>` declares `out T`, and `Sink<j>` `in T`.
    sources_out: Vec<bool>,
    sinks_in: Vec<bool>,
    /// The number of files the generic form is split into (1 to 3).
    files: usize,
    /// Per join: the source interface `Src<j>` and the kind at which `Join<j><n><T>` joins
    /// `Base<j><n>.produce()` (the raw form) and `Src<j><K>.produce()` (the word), with a
    /// subclass overriding it and one that does not, both declared in `main`'s file (review
    /// R1 and R4).
    joins: Vec<(usize, Kind)>,
    /// Whether the open classes get subclasses with a parameter bounded by `Named` and by
    /// `Pet` given to `G<k>`'s (review R2 and R3).
    bounded: bool,
}

fn generate(rng: &mut Rng) -> Program {
    let count = 1 + rng.below(3);
    let classes = (0..count)
        .map(|_| GenericClass {
            open: rng.chance(60),
            text: rng.chance(60),
        })
        .collect::<Vec<_>>();
    let open: Vec<usize> = (0..count).filter(|&k| classes[k].open).collect();
    let mut subclasses = Vec::new();
    if !open.is_empty() {
        for _ in 0..rng.below(4) {
            let base = rng.pick(&open);
            if rng.chance(60) {
                subclasses.push(Subclass::Concrete {
                    base,
                    kind: rng.pick(&KINDS),
                });
            } else {
                subclasses.push(Subclass::Forwarding { base });
            }
        }
    }
    let kinds = |rng: &mut Rng| -> Vec<Kind> {
        let mut chosen: Vec<Kind> = Vec::new();
        for _ in 0..1 + rng.below(3) {
            let kind = rng.pick(&KINDS);
            if !chosen.contains(&kind) {
                chosen.push(kind);
            }
        }
        chosen
    };
    let sources: Vec<Vec<Kind>> = (0..rng.below(3)).map(|_| kinds(rng)).collect();
    let sinks: Vec<Vec<Kind>> = (0..rng.below(3)).map(|_| kinds(rng)).collect();
    let sources_out = sources.iter().map(|_| rng.chance(60)).collect();
    let sinks_in = sinks.iter().map(|_| rng.chance(60)).collect();
    let mut joins: Vec<(usize, Kind)> = Vec::new();
    for j in 0..sources.len() {
        if rng.chance(70) {
            let kind = rng.pick(&KINDS);
            joins.push((j, kind));
        }
    }
    Program {
        joins,
        bounded: rng.chance(50),
        classes,
        holder: rng.chance(60),
        pair: rng.chance(60),
        subclasses,
        sources,
        sinks,
        sources_out,
        sinks_in,
        files: if MULTI_FILE { 1 + rng.below(3) } else { 1 },
    }
}

/// The declarations every program shares: `Pet`, `Named`, and helpers that make values of
/// each kind.
fn prelude(public: &str) -> String {
    format!(
        "{p}interface Named {{\n    fun name(): String\n}}\n\n\
         {p}class Pet(val id: Int) : Named {{\n    override fun name(): String = \"pet$id\"\n    override fun toString(): String = \"Pet($id)\"\n}}\n\n\
         {p}fun named(n: Int): Named = Pet(n)\n\
         {p}fun some(n: Int): Int? = n\n\
         {p}fun nothing(): Int? = null\n\
         {p}fun plus(a: Int?, b: Int?): Int? = (a ?: 0) + (b ?: 0)\n",
        p = public
    )
}

/// The generic class `G<k>` in both forms.
fn class_declaration(program: &Program, k: usize, public: &str, out: &mut Two) {
    let class = &program.classes[k];
    let open = if class.open { "open " } else { "" };
    out.line(
        format!("{public}{open}class G{k}<T>(var a: T, val b: T?) {{"),
        format!("{open}class G{k}(var a: Any?, val b: Any?) {{"),
    );
    out.line("    fun get(): T = a", "    fun get(): Any? = a");
    out.line(
        "    fun put(x: T): T {\n        val old = a\n        a = x\n        return old\n    }",
        "    fun put(x: Any?): Any? {\n        val old = a\n        a = x\n        return old\n    }",
    );
    out.line(
        "    fun orElse(x: T): T = b ?: x",
        "    fun orElse(x: Any?): Any? = b ?: x",
    );
    let pick = if class.open { "open fun" } else { "fun" };
    out.line(
        format!("    {pick} pick(x: T, flag: Boolean): T = if (flag) x else a"),
        format!("    {pick} pick(x: Any?, flag: Boolean): Any? = if (flag) x else a"),
    );
    out.line(
        "    fun same(x: T): Boolean = a == x",
        "    fun same(x: Any?): Boolean = a == x",
    );
    out.line(
        "    fun text(): String = \"[${a}|${b}]\"",
        format!(
            "    fun text(): String = \"[${{{}}}|${{{}}}]\"",
            word_text("a"),
            word_text("b")
        ),
    );
    out.line(
        format!("    fun again(): T = unwrap{k}(this)"),
        format!("    fun again(): Any? = unwrap{k}(this)"),
    );
    if class.text {
        out.line(
            format!("    override fun toString(): String = \"G{k}(${{a}})\""),
            format!(
                "    override fun toString(): String = \"G{k}(${{{}}})\"",
                word_text("a")
            ),
        );
    }
    out.both("}");
    out.both("");
    out.line(
        format!("{public}fun <T> wrap{k}(x: T): G{k}<T> = G{k}(x, null)"),
        format!("fun wrap{k}(x: Any?): G{k} = G{k}(x, null)"),
    );
    out.line(
        format!("{public}fun <T> unwrap{k}(g: G{k}<T>): T = g.get()"),
        format!("fun unwrap{k}(g: G{k}): Any? = g.get()"),
    );
    out.line(
        format!("{public}fun <T> swap{k}(g: G{k}<T>, x: T): T = g.put(x)"),
        format!("fun swap{k}(g: G{k}, x: Any?): Any? = g.put(x)"),
    );
    out.both("");
}

fn holder_declarations(program: &Program, public: &str, out: &mut Two) {
    if program.holder {
        out.line(
            format!("{public}class H<T>(var inner: G0<T>) {{\n    fun deep(): T = inner.get()\n    fun swapIn(x: T): T = inner.put(x)\n    fun replace(next: G0<T>): G0<T> {{\n        val old = inner\n        inner = next\n        return old\n    }}\n}}\n"),
            "class H(var inner: G0) {\n    fun deep(): Any? = inner.get()\n    fun swapIn(x: Any?): Any? = inner.put(x)\n    fun replace(next: G0): G0 {\n        val old = inner\n        inner = next\n        return old\n    }\n}\n",
        );
    }
    if program.pair {
        out.line(
            format!("{public}class P<A, B>(var first: A, var second: B) {{\n    fun flip(): P<B, A> = P(second, first)\n    fun takeFirst(x: A): A {{\n        val old = first\n        first = x\n        return old\n    }}\n}}\n"),
            "class P(var first: Any?, var second: Any?) {\n    fun flip(): P = P(second, first)\n    fun takeFirst(x: Any?): Any? {\n        val old = first\n        first = x\n        return old\n    }\n}\n",
        );
    }
}

fn subclass_declaration(program: &Program, m: usize, public: &str, out: &mut Two) {
    match program.subclasses[m] {
        Subclass::Concrete { base, kind } => {
            let k = kind.name();
            let combined = kind.combine("x", "a");
            out.line(
                format!("{public}class C{m}(start: {k}) : G{base}<{k}>(start, null) {{\n    override fun pick(x: {k}, flag: Boolean): {k} = if (flag) {combined} else a\n    fun bump(x: {k}): {k} {{\n        a = {combined}\n        return a\n    }}\n}}\n"),
                format!(
                    "class C{m}(start: {k}) : G{base}(start, null) {{\n    override fun pick(x: Any?, flag: Boolean): Any? {{\n        val x = x as {k}\n        val a = a as {k}\n        return if (flag) {combined} else a\n    }}\n    fun bump(x: {k}): {k} {{\n        a = {erased_combined}\n        return a as {k}\n    }}\n}}\n",
                    erased_combined = kind.combine("x", &cast("a", kind)),
                ),
            );
        }
        Subclass::Forwarding { base } => {
            out.line(
                format!("{public}open class F{m}<U>(start: U) : G{base}<U>(start, start) {{\n    override fun pick(x: U, flag: Boolean): U = if (flag) a else x\n    fun first(): U = b ?: a\n}}\n"),
                format!("open class F{m}(start: Any?) : G{base}(start, start) {{\n    override fun pick(x: Any?, flag: Boolean): Any? = if (flag) a else x\n    fun first(): Any? = b ?: a\n}}\n"),
            );
        }
    }
}

fn interface_declarations(program: &Program, public: &str, out: &mut Two) {
    for (j, kinds) in program.sources.iter().enumerate() {
        let variance = if program.sources_out[j] { "out " } else { "" };
        out.line(
            format!("{public}interface Src{j}<{variance}T> {{\n    fun produce(): T\n    fun describe(): String = \"<${{produce()}}>\"\n}}\n"),
            format!(
                "interface Src{j} {{\n    fun produce(): Any?\n    fun describe(): String = \"<${{{}}}>\"\n}}\n",
                word_text("produce()")
            ),
        );
        out.line(
            format!("{public}class SrcG{j}<T>(var v: T) : Src{j}<T> {{\n    override fun produce(): T = v\n    fun again(): Src{j}<T> = object : Src{j}<T> {{\n        override fun produce(): T = v\n    }}\n}}\n"),
            format!("class SrcG{j}(var v: Any?) : Src{j} {{\n    override fun produce(): Any? = v\n    fun again(): Src{j} = object : Src{j} {{\n        override fun produce(): Any? = v\n    }}\n}}\n"),
        );
        out.line(
            format!("{public}fun <T> constant{j}(x: T): Src{j}<T> = object : Src{j}<T> {{\n    override fun produce(): T = x\n}}\n"),
            format!("fun constant{j}(x: Any?): Src{j} = object : Src{j} {{\n    override fun produce(): Any? = x\n}}\n"),
        );
        for kind in kinds {
            let k = kind.name();
            let n = class_suffix(*kind);
            out.line(
                format!("{public}class Src{j}{n}(val v: {k}) : Src{j}<{k}> {{\n    override fun produce(): {k} = v\n}}\n"),
                format!("class Src{j}{n}(val v: {k}) : Src{j} {{\n    override fun produce(): Any? = v\n}}\n"),
            );
        }
    }
    for (j, kinds) in program.sinks.iter().enumerate() {
        let variance = if program.sinks_in[j] { "in " } else { "" };
        out.line(
            format!("{public}interface Sink{j}<{variance}T> {{\n    fun accept(x: T): Int\n    fun twice(x: T): Int = accept(x) + accept(x)\n}}\n"),
            format!("interface Sink{j} {{\n    fun accept(x: Any?): Int\n    fun twice(x: Any?): Int = accept(x) + accept(x)\n}}\n"),
        );
        out.line(
            format!("{public}class SinkG{j}<T>(var last: T) : Sink{j}<T> {{\n    override fun accept(x: T): Int {{\n        last = x\n        return 1\n    }}\n}}\n"),
            format!("class SinkG{j}(var last: Any?) : Sink{j} {{\n    override fun accept(x: Any?): Int {{\n        last = x\n        return 1\n    }}\n}}\n"),
        );
        for kind in kinds {
            let k = kind.name();
            let n = class_suffix(*kind);
            let measured = kind.measure("x");
            out.line(
                format!("{public}class Sink{j}{n} : Sink{j}<{k}> {{\n    override fun accept(x: {k}): Int = {measured}\n}}\n"),
                format!("class Sink{j}{n} : Sink{j} {{\n    override fun accept(x: Any?): Int {{\n        val x = x as {k}\n        return {measured}\n    }}\n}}\n"),
            );
        }
    }
}

/// The bases of the joins, in the first file: a plain open class whose `produce()` gives a
/// `K` in the raw form. Erased, the member is named `produceTyped`, since an erased class could
/// not inherit it beside `Src<j>`'s `produce(): Any?`.
fn join_bases(program: &Program, public: &str, out: &mut Two) {
    for &(j, kind) in &program.joins {
        let (k, n) = (kind.name(), class_suffix(kind));
        out.line(
            format!("{public}open class Base{j}{n}(val seed: {k}) {{\n    open fun produce(): {k} = seed\n}}\n"),
            format!("open class Base{j}{n}(val seed: {k}) {{\n    open fun produceTyped(): {k} = seed\n}}\n"),
        );
    }
}

/// The joining classes, in the second file: `Join<j><n><T>` inherits `Base<j><n>.produce()`
/// and implements `Src<j><K>` with it, so its own unit defines the thunk; a generic class, so
/// that the thunk takes a receiver of any arguments (review R1). The bounded subclasses of
/// the open generic classes call their bound's members on what `G<k>`'s members give (R2)
/// and give it where their bound's class is expected (R3).
fn join_declarations(program: &Program, public: &str, out: &mut Two) {
    for &(j, kind) in &program.joins {
        let (k, n) = (kind.name(), class_suffix(kind));
        out.line(
            format!("{public}open class Join{j}{n}<T>(seed: {k}, val tag: T) : Base{j}{n}(seed), Src{j}<{k}>\n"),
            format!("open class Join{j}{n}(seed: {k}, val tag: Any?) : Base{j}{n}(seed), Src{j} {{\n    override fun produce(): Any? = produceTyped()\n}}\n"),
        );
    }
    if program.bounded {
        for (k, class) in program.classes.iter().enumerate() {
            if !class.open {
                continue;
            }
            out.line(
                format!("{public}class NB{k}<T : Named>(x: T) : G{k}<T>(x, null) {{\n    fun names(): String = get().name() + \"/\" + a.name()\n    fun named(): Named = a\n}}\n"),
                format!("class NB{k}(x: Any?) : G{k}(x, null) {{\n    fun names(): String = (get() as Named).name() + \"/\" + (a as Named).name()\n    fun named(): Named = a as Named\n}}\n"),
            );
            out.line(
                format!("{public}class PB{k}<T : Pet>(x: T) : G{k}<T>(x, null) {{\n    fun ids(): Int = get().id + a.id\n    fun pet(): Pet = a\n}}\n"),
                format!("class PB{k}(x: Any?) : G{k}(x, null) {{\n    fun ids(): Int = (get() as Pet).id + (a as Pet).id\n    fun pet(): Pet = a as Pet\n}}\n"),
            );
        }
    }
}

/// The subclasses of the joining classes, in `main`'s file: `Low<j><n>` overrides `produce()`,
/// `Same<j><n>` does not; another file's thunk fills their `Src<j>` tables (review R4).
fn join_subclasses(rng: &mut Rng, program: &Program, out: &mut Two) {
    for &(j, kind) in &program.joins {
        let (k, n) = (kind.name(), class_suffix(kind));
        let (a, b) = (kind.literal(rng), kind.literal(rng));
        let combined = kind.combine("seed", "seed");
        out.line(
            format!("class Low{j}{n} : Join{j}{n}<Int>({a}, 1) {{\n    override fun produce(): {k} = {combined}\n}}\n"),
            format!("class Low{j}{n} : Join{j}{n}({a}, 1) {{\n    override fun produceTyped(): {k} = {combined}\n}}\n"),
        );
        out.line(
            format!("class Same{j}{n} : Join{j}{n}<String>({b}, \"s\")\n"),
            format!("class Same{j}{n} : Join{j}{n}({b}, \"s\")\n"),
        );
    }
}

/// `main`'s uses of the joins and the bounded subclasses: each through its class, its base and
/// its interface, and the interface's default body.
fn use_joins(rng: &mut Rng, program: &Program, main: &mut Main) {
    for &(j, kind) in &program.joins {
        let (k, n) = (kind.name(), class_suffix(kind));
        for class in ["Low", "Same"] {
            let value = main.fresh("join");
            main.statement(
                format!("val {value} = {class}{j}{n}()"),
                format!("val {value} = {class}{j}{n}()"),
            );
            main.print(
                kind.show(&format!("{value}.produce()")),
                kind.show(&format!("{value}.produceTyped()")),
            );
            let base = main.fresh("base");
            main.statement(
                format!("val {base}: Base{j}{n} = {value}"),
                format!("val {base}: Base{j}{n} = {value}"),
            );
            main.print(
                kind.show(&format!("{base}.produce()")),
                kind.show(&format!("{base}.produceTyped()")),
            );
            let source = main.fresh("source");
            main.statement(
                format!("val {source}: Src{j}<{k}> = {value}"),
                format!("val {source}: Src{j} = {value}"),
            );
            main.print(
                kind.show(&format!("{source}.produce()")),
                kind.show(&cast(&format!("{source}.produce()"), kind)),
            );
            main.print(
                format!("{source}.describe()"),
                format!("{source}.describe()"),
            );
        }
    }
    if program.bounded {
        for (k, class) in program.classes.iter().enumerate() {
            if !class.open {
                continue;
            }
            let id = rng.below(20);
            main.print(
                format!("NB{k}(named({id})).names()"),
                format!("NB{k}(named({id})).names()"),
            );
            main.print(
                format!("NB{k}(Pet({id})).named().name()"),
                format!("NB{k}(Pet({id})).named().name()"),
            );
            main.print(
                format!("PB{k}(Pet({id})).ids() + PB{k}(Pet({id})).pet().id"),
                format!("PB{k}(Pet({id})).ids() + PB{k}(Pet({id})).pet().id"),
            );
        }
    }
}

/// The declarations of group 9: a generic `fun interface` and a function making it from a
/// lambda, and a `Comparable` class with a function bounded by it; the library's `Comparator`
/// is used in `main`. Erased: `fun interface`s over `Any?` and `Rank` compared by hand.
fn ordering_declarations(public: &str, out: &mut Two) {
    out.line(
        format!("{public}fun interface Pick<T> {{\n    fun pick(a: T, b: T): T\n}}\n"),
        "fun interface Pick {\n    fun pick(a: Any?, b: Any?): Any?\n}\n",
    );
    out.line(
        format!("{public}fun <T> chooser(first: Boolean): Pick<T> = Pick {{ a, b -> if (first) a else b }}\n"),
        "fun chooser(first: Boolean): Pick = Pick { a, b -> if (first) a else b }\n",
    );
    out.line(
        "",
        "fun interface Order {\n    fun compare(a: Any?, b: Any?): Int\n}\n",
    );
    out.line(
        format!("{public}class Rank(val n: Int) : Comparable<Rank> {{\n    override fun compareTo(other: Rank): Int = n - other.n\n}}\n"),
        "class Rank(val n: Int)\n",
    );
    out.line(
        format!("{public}fun <T : Comparable<T>> higher(a: T, b: T): T = if (a >= b) a else b\n"),
        "fun higher(a: Rank, b: Rank): Rank = if (a.n - b.n >= 0) a else b\n",
    );
}

/// `main`'s uses of group 9's declarations and of objects of the generic interfaces.
fn make_ordering(rng: &mut Rng, program: &Program, main: &mut Main) {
    let kind = rng.pick(&KINDS);
    let k = kind.name();
    let (a, b) = (kind.literal(rng), kind.literal(rng));
    match rng.below(4) {
        0 => {
            let flag = rng.chance(50);
            let p = main.fresh("pick");
            main.statement(
                format!("val {p} = chooser<{k}>({flag})"),
                format!("val {p} = chooser({flag})"),
            );
            main.print(
                kind.show(&format!("{p}.pick({a}, {b})")),
                kind.show(&cast(&format!("{p}.pick({a}, {b})"), kind)),
            );
            let q = main.fresh("pick");
            if rng.chance(50) {
                main.statement(
                    format!("val {q} = Pick<{k}> {{ x, y -> y }}"),
                    format!("val {q} = Pick {{ x, y -> y }}"),
                );
            } else {
                main.statement(
                    format!("val {q} = Pick {{ x: {k}, y: {k} -> y }}"),
                    format!("val {q} = Pick {{ x: Any?, y: Any? -> y }}"),
                );
            }
            main.print(
                kind.show(&format!("{q}.pick({a}, {b})")),
                kind.show(&cast(&format!("{q}.pick({a}, {b})"), kind)),
            );
            let r = main.fresh("pick");
            main.statement(
                format!("val {r}: Pick<{k}> = Pick {{ x, y -> x }}"),
                format!("val {r}: Pick = Pick {{ x, y -> x }}"),
            );
            main.print(
                kind.show(&format!("{r}.pick({a}, {b})")),
                kind.show(&cast(&format!("{r}.pick({a}, {b})"), kind)),
            );
        }
        1 => {
            let o = main.fresh("order");
            let (x, y) = (kind.measure("x"), kind.measure("y"));
            let (ex, ey) = (
                kind.measure(&cast("x", kind)),
                kind.measure(&cast("y", kind)),
            );
            main.statement(
                format!("val {o}: Comparator<{k}> = Comparator {{ x, y -> {x} - {y} }}"),
                format!("val {o} = Order {{ x, y -> {ex} - {ey} }}"),
            );
            main.print(
                format!("{o}.compare({a}, {b})"),
                format!("{o}.compare({a}, {b})"),
            );
            let (m, n) = (rng.below(9), rng.below(9));
            main.print(
                format!("higher(Rank({m}), Rank({n})).n"),
                format!("higher(Rank({m}), Rank({n})).n"),
            );
            main.print(
                format!("Rank({m}) < Rank({n})"),
                format!("Rank({m}).n - Rank({n}).n < 0"),
            );
        }
        2 if !program.sources.is_empty() => {
            let j = rng.below(program.sources.len());
            let v = main.fresh("v");
            main.statement(format!("val {v}: {k} = {a}"), format!("val {v}: {k} = {a}"));
            let s = main.fresh("src");
            main.statement(
                format!("val {s}: Src{j}<{k}> = object : Src{j}<{k}> {{\n        override fun produce(): {k} = {v}\n    }}"),
                format!("val {s}: Src{j} = object : Src{j} {{\n        override fun produce(): Any? = {v}\n    }}"),
            );
            main.print(
                kind.show(&format!("{s}.produce()")),
                kind.show(&cast(&format!("{s}.produce()"), kind)),
            );
            main.print(format!("{s}.describe()"), format!("{s}.describe()"));
            let c = main.fresh("src");
            main.statement(
                format!("val {c} = constant{j}<{k}>({b})"),
                format!("val {c} = constant{j}({b})"),
            );
            main.print(
                kind.show(&format!("{c}.produce()")),
                kind.show(&cast(&format!("{c}.produce()"), kind)),
            );
            let g = main.fresh("src");
            main.statement(
                format!("val {g} = SrcG{j}<{k}>({a})"),
                format!("val {g} = SrcG{j}({a})"),
            );
            let again = main.fresh("src");
            main.statement(
                format!("val {again} = {g}.again()"),
                format!("val {again} = {g}.again()"),
            );
            main.statement(format!("{g}.v = {b}"), format!("{g}.v = {b}"));
            main.print(
                kind.show(&format!("{again}.produce()")),
                kind.show(&cast(&format!("{again}.produce()"), kind)),
            );
        }
        3 if !program.sinks.is_empty() => {
            let j = rng.below(program.sinks.len());
            let s = main.fresh("sink");
            let measured = kind.measure("x");
            let erased = kind.measure(&cast("x", kind));
            main.statement(
                format!("val {s}: Sink{j}<{k}> = object : Sink{j}<{k}> {{\n        override fun accept(x: {k}): Int = {measured}\n    }}"),
                format!("val {s}: Sink{j} = object : Sink{j} {{\n        override fun accept(x: Any?): Int = {erased}\n    }}"),
            );
            main.print(
                format!("{s}.accept({a}) + {s}.twice({b})"),
                format!("{s}.accept({a}) + {s}.twice({b})"),
            );
        }
        _ => make_generic(rng, program, main),
    }
}

fn class_suffix(kind: Kind) -> &'static str {
    match kind {
        Kind::Int => "OfInt",
        Kind::Long => "OfLong",
        Kind::Double => "OfDouble",
        Kind::NullableInt => "OfNullable",
        Kind::Text => "OfText",
        Kind::Pet => "OfPet",
        Kind::Named => "OfNamed",
    }
}

/// A value `main` holds and uses again: a `G<k><K>`, or a subclass seen as one.
#[derive(Clone)]
enum Value {
    Generic { class: usize, kind: Kind },
}

struct Main {
    out: Two,
    values: Vec<(String, Value)>,
    next: usize,
}

impl Main {
    fn fresh(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("{}{}", prefix, self.next)
    }

    fn print(&mut self, generic: String, erased: String) {
        self.out.line(
            format!("    println({})", generic),
            format!("    println({})", erased),
        );
    }

    fn statement(&mut self, generic: String, erased: String) {
        self.out
            .line(format!("    {}", generic), format!("    {}", erased));
    }
}

/// Makes a value of `G<k><kind>`: by its constructor, a generic function or a subclass.
fn make_generic(rng: &mut Rng, program: &Program, main: &mut Main) {
    let class = rng.below(program.classes.len());
    let kind = rng.pick(&KINDS);
    let name = main.fresh("g");
    let (a, b) = (kind.literal(rng), kind.literal(rng));
    let k = kind.name();
    match rng.below(5) {
        0 => {
            main.statement(
                format!("val {name} = wrap{class}<{k}>({a})"),
                format!("val {name} = wrap{class}({a})"),
            );
        }
        1 => {
            main.statement(
                format!("val {name}: G{class}<{k}> = G{class}({a}, {b})"),
                format!("val {name}: G{class} = G{class}({a}, {b})"),
            );
        }
        2 => {
            let subclasses: Vec<usize> = (0..program.subclasses.len())
                .filter(|&m| match program.subclasses[m] {
                    Subclass::Concrete { base, kind: own } => base == class && own == kind,
                    Subclass::Forwarding { base } => base == class,
                })
                .collect();
            if subclasses.is_empty() {
                main.statement(
                    format!("val {name} = G{class}<{k}>({a}, null)"),
                    format!("val {name} = G{class}({a}, null)"),
                );
            } else {
                let m = rng.pick(&subclasses);
                let made = match program.subclasses[m] {
                    Subclass::Concrete { .. } => (format!("C{m}({a})"), format!("C{m}({a})")),
                    Subclass::Forwarding { .. } => {
                        (format!("F{m}<{k}>({a})"), format!("F{m}({a})"))
                    }
                };
                main.statement(
                    format!("val {name}: G{class}<{k}> = {}", made.0),
                    format!("val {name}: G{class} = {}", made.1),
                );
            }
        }
        _ => {
            main.statement(
                format!("val {name} = G{class}<{k}>({a}, {b})"),
                format!("val {name} = G{class}({a}, {b})"),
            );
        }
    }
    main.values.push((name, Value::Generic { class, kind }));
}

/// One statement of `main` over the values made so far.
fn use_value(rng: &mut Rng, program: &Program, main: &mut Main) {
    let generics = main.values.clone();
    if generics.is_empty() || rng.chance(15) {
        make_other(rng, program, main);
        return;
    }
    let (name, value) = rng.pick(&generics);
    let Value::Generic { class, kind } = value;
    let k = kind;
    let lit = k.literal(rng);
    match rng.below(22) {
        0 => main.print(
            k.show(&format!("{name}.get()")),
            k.show(&cast(&format!("{name}.get()"), k)),
        ),
        1 => main.print(
            k.show(&format!("{name}.a")),
            k.show(&cast(&format!("{name}.a"), k)),
        ),
        2 => main.statement(format!("{name}.a = {lit}"), format!("{name}.a = {lit}")),
        3 => main.print(
            k.show(&format!("{name}.put({lit})")),
            k.show(&cast(&format!("{name}.put({lit})"), k)),
        ),
        4 => {
            // A template whose middle part replaces what the first part read.
            let generic = format!(
                "\"${{{}}} ${{{}}} ${{{}}}\"",
                k.show(&format!("{name}.a")),
                k.show(&format!("{name}.put({lit})")),
                k.show(&format!("{name}.get()"))
            );
            let erased = format!(
                "\"${{{}}} ${{{}}} ${{{}}}\"",
                k.show(&cast(&format!("{name}.a"), k)),
                k.show(&cast(&format!("{name}.put({lit})"), k)),
                k.show(&cast(&format!("{name}.get()"), k))
            );
            main.print(generic, erased);
        }
        5 => match k.compound() {
            Some((operator, operand)) => {
                main.statement(
                    format!("{name}.a {operator}= {operand}"),
                    format!(
                        "{name}.a = {} {operator} {operand}",
                        cast(&format!("{name}.a"), k)
                    ),
                );
                main.print(
                    k.show(&format!("{name}.a")),
                    k.show(&cast(&format!("{name}.a"), k)),
                );
            }
            None => main.print(
                k.show(&format!("{name}.orElse({lit})")),
                k.show(&cast(&format!("{name}.orElse({lit})"), k)),
            ),
        },
        6 => {
            let flag = rng.chance(50);
            main.print(
                k.show(&format!("{name}.pick({lit}, {flag})")),
                k.show(&cast(&format!("{name}.pick({lit}, {flag})"), k)),
            );
        }
        7 => {
            // `==` of a read and the value it is replaced by.
            if k.is_object() {
                main.print(
                    format!("{name}.get() === {name}.a"),
                    format!("{name}.get() === {name}.a"),
                );
            } else {
                main.print(
                    format!("{name}.a == {name}.put({lit})"),
                    format!(
                        "{} == {}",
                        cast(&format!("{name}.a"), k),
                        cast(&format!("{name}.put({lit})"), k)
                    ),
                );
            }
        }
        8 => main.print(format!("{name}.same({lit})"), format!("{name}.same({lit})")),
        9 => main.print(format!("{name}.text()"), format!("{name}.text()")),
        10 => {
            if program.classes[class].text {
                main.print(name.clone(), name.clone());
            } else {
                main.print(
                    k.show(&format!("{name}.again()")),
                    k.show(&cast(&format!("{name}.again()"), k)),
                );
            }
        }
        11 => main.print(
            k.show(&format!("unwrap{class}({name})")),
            k.show(&cast(&format!("unwrap{class}({name})"), k)),
        ),
        12 => main.print(
            k.show(&format!("swap{class}({name}, {lit})")),
            k.show(&cast(&format!("swap{class}({name}, {lit})"), k)),
        ),
        13 => {
            // A closure that reads the value, called after a write.
            let f = main.fresh("f");
            main.statement(
                format!("val {f} = {{ {name}.get() }}"),
                format!("val {f} = {{ {name}.get() }}"),
            );
            main.statement(format!("{name}.a = {lit}"), format!("{name}.a = {lit}"));
            main.print(
                k.show(&format!("{f}()")),
                k.show(&cast(&format!("{f}()"), k)),
            );
        }
        14 => {
            // Into `Any?`, tested.
            let o = main.fresh("o");
            main.statement(
                format!("val {o}: Any? = {name}.get()"),
                format!("val {o}: Any? = {name}.get()"),
            );
            main.print(
                format!("\"${{{o} is Pet}} ${{{o} is Int}} ${{{o} == null}}\""),
                format!("\"${{{o} is Pet}} ${{{o} is Int}} ${{{o} == null}}\""),
            );
        }
        15 => {
            // A loop that reads and writes.
            let flag = rng.chance(50);
            main.statement(
                format!("for (i in 0..2) {{\n        {name}.a = {name}.pick({lit}, {flag})\n        println({})\n    }}", k.show(&format!("{name}.a"))),
                format!("for (i in 0..2) {{\n        {name}.a = {name}.pick({lit}, {flag})\n        println({})\n    }}", k.show(&cast(&format!("{name}.a"), k))),
            );
        }
        16 => {
            // A local read, the property replaced, the local read again.
            let v = main.fresh("v");
            main.statement(
                format!("val {v} = {name}.a"),
                format!("val {v} = {}", cast(&format!("{name}.a"), k)),
            );
            main.statement(format!("{name}.a = {lit}"), format!("{name}.a = {lit}"));
            main.print(k.show(&v), k.show(&v));
        }
        19 => {
            // Read through a star projection.
            let star = main.fresh("star");
            main.statement(
                format!("val {star}: G{class}<*> = {name}"),
                format!("val {star}: G{class} = {name}"),
            );
            main.print(
                format!(
                    "\"${{{star}.get() ?: \"null\"}} ${{{star}.text()}} ${{{star}.b == null}}\""
                ),
                format!(
                    "\"${{{star}.get() ?: \"null\"}} ${{{star}.text()}} ${{{star}.b == null}}\""
                ),
            );
        }
        20 => {
            // Tested through `Any`, with stars.
            let any = main.fresh("any");
            let other = (class + 1) % program.classes.len();
            main.statement(
                format!("val {any}: Any = {name}"),
                format!("val {any}: Any = {name}"),
            );
            main.print(
                format!(
                    "\"${{{any} is G{class}<*>}} ${{{any} is G{other}<*>}} ${{{any} is Pet}}\""
                ),
                format!("\"${{{any} is G{class}}} ${{{any} is G{other}}} ${{{any} is Pet}}\""),
            );
            main.statement(
                format!("if ({any} is G{class}<*>) println({any}.text())"),
                format!("if ({any} is G{class}) println({any}.text())"),
            );
        }
        21 => {
            // A test whose arguments the operand implies, narrowing to them.
            let forwarding: Vec<usize> = (0..program.subclasses.len())
                .filter(|&m| matches!(program.subclasses[m], Subclass::Forwarding { base } if base == class))
                .collect();
            if forwarding.is_empty() {
                main.print(
                    format!("{name} is G{class}<{}>", k.name()),
                    format!("{name} is G{class}"),
                );
            } else {
                let m = rng.pick(&forwarding);
                main.statement(
                    format!(
                        "if ({name} is F{m}<{}>) println({}) else println(\"not F{m}\")",
                        k.name(),
                        k.show(&format!("{name}.first()"))
                    ),
                    format!(
                        "if ({name} is F{m}) println({}) else println(\"not F{m}\")",
                        k.show(&cast(&format!("{name}.first()"), k))
                    ),
                );
            }
        }
        17 => {
            let e = main.fresh("e");
            main.statement(
                format!("val {e} = E<{}>({lit})", k.name()),
                format!("val {e} = E({lit})"),
            );
            main.print(
                format!(
                    "\"${{{e}.wasNull}} ${{{}}}\"",
                    k.show(&format!("{e}.value"))
                ),
                format!(
                    "\"${{{e}.wasNull}} ${{{}}}\"",
                    k.show(&cast(&format!("{e}.value"), k))
                ),
            );
        }
        _ => {
            let w = main.fresh("w");
            main.statement(
                format!("val {w} = wrap{class}({name}.get())"),
                format!("val {w} = wrap{class}({name}.get())"),
            );
            main.values.push((w, Value::Generic { class, kind }));
        }
    }
}

/// Makes or uses a value of the other declarations: holders, pairs, subclasses, sources and
/// sinks.
fn make_other(rng: &mut Rng, program: &Program, main: &mut Main) {
    match rng.below(6) {
        5 => make_ordering(rng, program, main),
        0 if program.holder && !program.classes.is_empty() => {
            let kind = rng.pick(&KINDS);
            let k = kind.name();
            let h = main.fresh("h");
            let (a, b) = (kind.literal(rng), kind.literal(rng));
            main.statement(
                format!("val {h} = H<{k}>(G0({a}, null))"),
                format!("val {h} = H(G0({a}, null))"),
            );
            main.print(
                kind.show(&format!("{h}.deep()")),
                kind.show(&cast(&format!("{h}.deep()"), kind)),
            );
            main.print(
                kind.show(&format!("{h}.swapIn({b})")),
                kind.show(&cast(&format!("{h}.swapIn({b})"), kind)),
            );
            let old = main.fresh("old");
            main.statement(
                format!("val {old} = {h}.replace(G0({b}, {a}))"),
                format!("val {old} = {h}.replace(G0({b}, {a}))"),
            );
            main.print(
                format!(
                    "\"${{{}}} ${{{}}}\"",
                    kind.show(&format!("{old}.get()")),
                    kind.show(&format!("{h}.inner.orElse({a})"))
                ),
                format!(
                    "\"${{{}}} ${{{}}}\"",
                    kind.show(&cast(&format!("{old}.get()"), kind)),
                    kind.show(&cast(&format!("{h}.inner.orElse({a})"), kind))
                ),
            );
        }
        1 if program.pair => {
            let (first, second) = (rng.pick(&KINDS), rng.pick(&KINDS));
            let p = main.fresh("p");
            let (a, b) = (first.literal(rng), second.literal(rng));
            main.statement(
                format!("val {p} = P<{}, {}>({a}, {b})", first.name(), second.name()),
                format!("val {p} = P({a}, {b})"),
            );
            let q = main.fresh("q");
            main.statement(
                format!("val {q} = {p}.flip()"),
                format!("val {q} = {p}.flip()"),
            );
            let c = first.literal(rng);
            main.print(
                format!(
                    "\"${{{}}} ${{{}}} ${{{}}}\"",
                    second.show(&format!("{q}.first")),
                    first.show(&format!("{p}.takeFirst({c})")),
                    first.show(&format!("{p}.first"))
                ),
                format!(
                    "\"${{{}}} ${{{}}} ${{{}}}\"",
                    second.show(&cast(&format!("{q}.first"), second)),
                    first.show(&cast(&format!("{p}.takeFirst({c})"), first)),
                    first.show(&cast(&format!("{p}.first"), first))
                ),
            );
        }
        2 if !program.subclasses.is_empty() => {
            let m = rng.below(program.subclasses.len());
            match program.subclasses[m] {
                Subclass::Concrete { kind, .. } => {
                    let c = main.fresh("c");
                    let (a, b) = (kind.literal(rng), kind.literal(rng));
                    main.statement(
                        format!("val {c} = C{m}({a})"),
                        format!("val {c} = C{m}({a})"),
                    );
                    main.print(
                        kind.show(&format!("{c}.bump({b})")),
                        kind.show(&format!("{c}.bump({b})")),
                    );
                    main.print(
                        kind.show(&format!("{c}.pick({b}, true)")),
                        kind.show(&cast(&format!("{c}.pick({b}, true)"), kind)),
                    );
                    main.print(
                        kind.show(&format!("{c}.a")),
                        kind.show(&cast(&format!("{c}.a"), kind)),
                    );
                }
                Subclass::Forwarding { base } => {
                    let kind = rng.pick(&KINDS);
                    let f = main.fresh("s");
                    let a = kind.literal(rng);
                    main.statement(
                        format!("val {f} = F{m}<{}>({a})", kind.name()),
                        format!("val {f} = F{m}({a})"),
                    );
                    main.print(
                        kind.show(&format!("{f}.first()")),
                        kind.show(&cast(&format!("{f}.first()"), kind)),
                    );
                    // Kept as a value of its superclass, the static type `use_value` assumes.
                    let g = main.fresh("g");
                    main.statement(
                        format!("val {g}: G{base}<{}> = {f}", kind.name()),
                        format!("val {g}: G{base} = {f}"),
                    );
                    main.values.push((g, Value::Generic { class: base, kind }));
                }
            }
        }
        3 if !program.sources.is_empty() => {
            let j = rng.below(program.sources.len());
            let kinds = &program.sources[j];
            let generic = rng.chance(40);
            let kind = if generic {
                rng.pick(&KINDS)
            } else {
                rng.pick(kinds)
            };
            let k = kind.name();
            let s = main.fresh("src");
            let a = kind.literal(rng);
            let made = if generic {
                (format!("SrcG{j}<{k}>({a})"), format!("SrcG{j}({a})"))
            } else {
                let n = class_suffix(kind);
                (format!("Src{j}{n}({a})"), format!("Src{j}{n}({a})"))
            };
            main.statement(
                format!("val {s}: Src{j}<{k}> = {}", made.0),
                format!("val {s}: Src{j} = {}", made.1),
            );
            main.print(
                kind.show(&format!("{s}.produce()")),
                kind.show(&cast(&format!("{s}.produce()"), kind)),
            );
            main.print(format!("{s}.describe()"), format!("{s}.describe()"));
            if program.sources_out[j] && rng.chance(50) {
                // A source of `K` as a source of words, through `out T`.
                let w = main.fresh("words");
                main.statement(
                    format!("val {w}: Src{j}<Any?> = {s}"),
                    format!("val {w}: Src{j} = {s}"),
                );
                main.print(
                    format!("\"${{{w}.produce() ?: \"null\"}} ${{{w}.describe()}}\""),
                    format!("\"${{{w}.produce() ?: \"null\"}} ${{{w}.describe()}}\""),
                );
            }
            if !generic && rng.chance(50) {
                // The implementing class called directly, at its own type.
                main.print(
                    kind.show(&format!("{}.produce()", made.0)),
                    kind.show(&cast(&format!("{}.produce()", made.1), kind)),
                );
            }
        }
        4 if !program.sinks.is_empty() => {
            let j = rng.below(program.sinks.len());
            let kinds = &program.sinks[j];
            let generic = rng.chance(40);
            let kind = if generic {
                rng.pick(&KINDS)
            } else {
                rng.pick(kinds)
            };
            let k = kind.name();
            let s = main.fresh("sink");
            let (a, b) = (kind.literal(rng), kind.literal(rng));
            let made = if generic {
                (format!("SinkG{j}<{k}>({a})"), format!("SinkG{j}({a})"))
            } else {
                let n = class_suffix(kind);
                (format!("Sink{j}{n}()"), format!("Sink{j}{n}()"))
            };
            main.statement(
                format!("val {s}: Sink{j}<{k}> = {}", made.0),
                format!("val {s}: Sink{j} = {}", made.1),
            );
            main.print(
                format!("{s}.accept({b}) + {s}.twice({a})"),
                format!("{s}.accept({b}) + {s}.twice({a})"),
            );
            if program.sinks_in[j] && rng.chance(50) {
                // A sink of words as a sink of `K`, through `in T`.
                let w = main.fresh("sink");
                main.statement(
                    format!("val {w}: Sink{j}<{k}> = SinkG{j}<Any?>(null)"),
                    format!("val {w}: Sink{j} = SinkG{j}(null)"),
                );
                main.print(
                    format!("{w}.accept({b}) + {w}.twice({a})"),
                    format!("{w}.accept({b}) + {w}.twice({a})"),
                );
            }
        }
        _ => make_generic(rng, program, main),
    }
}

/// Both forms of the program of `seed`: the generic form's files, and the erased form.
fn program(seed: u64) -> (Vec<(String, String)>, String) {
    let mut rng = Rng::new(seed);
    let program = generate(&mut rng);
    let split = program.files > 1;
    let public = if split { "public " } else { "" };
    let header =
        "import /prism/core\nimport /prism/core/comparable\nimport /prism/core/comparator\n";
    let erased_header = "import /prism/core\n";
    // The declarations, in the order the files import each other: the prelude and the generic
    // classes, then the holders, subclasses and interfaces.
    let mut first = Two::default();
    first.both(prelude(public));
    join_bases(&program, public, &mut first);
    // A property of a type parameter read early: the null word, in both forms.
    first.line(
        format!("{public}class E<T>(v: T) {{\n    val wasNull: Boolean = peek() == null\n    val value: T = v\n    fun peek(): T = value\n}}\n"),
        "class E(v: Any?) {\n    val wasNull: Boolean = peek() == null\n    val value: Any? = v\n    fun peek(): Any? = value\n}\n",
    );
    for k in 0..program.classes.len() {
        class_declaration(&program, k, public, &mut first);
    }
    let mut second = Two::default();
    holder_declarations(&program, public, &mut second);
    for m in 0..program.subclasses.len() {
        subclass_declaration(&program, m, public, &mut second);
    }
    interface_declarations(&program, public, &mut second);
    join_declarations(&program, public, &mut second);
    ordering_declarations(public, &mut second);
    let mut own = Two::default();
    join_subclasses(&mut rng, &program, &mut own);
    let mut main = Main {
        out: Two::default(),
        values: Vec::new(),
        next: 0,
    };
    for _ in 0..1 + rng.below(3) {
        make_generic(&mut rng, &program, &mut main);
    }
    for _ in 0..12 + rng.below(30) {
        use_value(&mut rng, &program, &mut main);
    }
    use_joins(&mut rng, &program, &mut main);
    // The generic form, split over its files.
    let mut sources = Vec::new();
    let mut main_text = header.to_string();
    match program.files {
        1 => {
            main_text.push('\n');
            main_text.push_str(&first.generic);
            main_text.push_str(&second.generic);
        }
        2 => {
            sources.push((
                "m0.prism".to_string(),
                format!("{header}\n{}{}", first.generic, second.generic),
            ));
            main_text.push_str("import m0\n\n");
        }
        _ => {
            sources.push((
                "m0.prism".to_string(),
                format!("{header}\n{}", first.generic),
            ));
            sources.push((
                "m1.prism".to_string(),
                format!("{header}import m0\n\n{}", second.generic),
            ));
            main_text.push_str("import m0\nimport m1\n\n");
        }
    }
    main_text.push_str(&own.generic);
    main_text.push_str("fun main() {\n");
    main_text.push_str(&main.out.generic);
    main_text.push_str("}\n");
    sources.push(("main.prism".to_string(), main_text));
    let erased = format!(
        "{erased_header}\n{}{}{}fun main() {{\n{}}}\n",
        first.erased, second.erased, own.erased, main.out.erased
    );
    (sources, erased)
}

fn unique_temp_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "prism_generic_programs_{}_{}_{}",
        name,
        nanos,
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

/// What a run of a program gave: its exit status and its two streams.
#[derive(Debug, PartialEq)]
struct Outcome {
    status: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run(directory: &Path, cache: &Path, files: &[(String, String)]) -> Outcome {
    fs::create_dir_all(directory).unwrap();
    for (name, text) in files {
        fs::write(directory.join(name), text).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .current_dir(directory)
        .env("PRISM_CACHE", cache)
        .args(["run", "--check-allocations", "main.prism"])
        .output()
        .expect("failed to execute prism CLI");
    Outcome {
        status: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
    }
}

fn indent(text: &str) -> String {
    text.lines()
        .take(16)
        .map(|line| format!("    {}", line))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Runs both forms of the program of `seed`: `Ok` with the number of files of the generic form
/// when they behave alike, else what differs.
fn check_seed(seed: u64, root: &Path, cache: &Path) -> Result<usize, String> {
    let (generic, erased) = program(seed);
    let directory = root.join(format!("seed-{}", seed));
    let with_generics = run(&directory.join("generic"), cache, &generic);
    let without = run(
        &directory.join("erased"),
        cache,
        &[("main.prism".to_string(), erased)],
    );
    let describe = |what: &str| {
        format!(
            "seed {}: {}\n  generic: status {:?}\n{}\n  erased: status {:?}\n{}\n  both programs are under {}",
            seed,
            what,
            with_generics.status,
            indent(&with_generics.stderr),
            without.status,
            indent(&without.stderr),
            directory.display()
        )
    };
    if without.status != Some(0) {
        return Err(describe("the erasure does not run"));
    }
    if with_generics.status != Some(0) {
        return Err(describe("the generic program does not run as its erasure"));
    }
    if with_generics.stdout != without.stdout {
        let first = with_generics
            .stdout
            .lines()
            .zip(without.stdout.lines())
            .position(|(a, b)| a != b)
            .unwrap_or_else(|| {
                with_generics
                    .stdout
                    .lines()
                    .count()
                    .min(without.stdout.lines().count())
            });
        return Err(describe(&format!(
            "the two forms print different lines, from line {}",
            first + 1
        )));
    }
    let _ = fs::remove_dir_all(&directory);
    Ok(generic.len())
}

#[derive(Default)]
struct Tally {
    checked: usize,
    /// How many programs had one, two and three files.
    by_files: [usize; 3],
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
                        Ok(files) => tally.by_files[files.clamp(1, 3) - 1] += 1,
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

/// The seeds the test runs and when it stops: the fixed set of the suite, or new seeds for
/// `PRISM_FUZZ_SECONDS`.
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
            println!("generic programs: seeds from {} for {} s", first, seconds);
            (
                (first..first + 10_000_000).collect(),
                Some(Instant::now() + Duration::from_secs(seconds)),
            )
        }
        None => {
            let count = std::env::var("PRISM_FUZZ_PROGRAMS")
                .ok()
                .and_then(|count| count.parse::<u64>().ok())
                .unwrap_or(120);
            ((1..=count).collect(), None)
        }
    }
}

/// generic-classes: every program with generic classes behaves as its erasure (tasks 7.1 and
/// 7.2).
#[test]
fn generic_programs_behave_as_their_erasures() {
    let (seeds, deadline) = seeds_and_deadline();
    let tally = check_seeds(seeds, deadline);
    println!(
        "generic programs: {} programs checked: {} in one file, {} in two, {} in three",
        tally.checked, tally.by_files[0], tally.by_files[1], tally.by_files[2]
    );
    assert!(
        tally.failures.is_empty(),
        "{} of {} programs differ from their erasure:\n{}",
        tally.failures.len(),
        tally.checked,
        tally.failures.join("\n")
    );
}

/// One seed, for reproducing a failure: `PRISM_FUZZ_ONE_GENERIC=<seed>` prints both forms.
#[test]
fn one_generic_program() {
    let Some(seed) = std::env::var("PRISM_FUZZ_ONE_GENERIC")
        .ok()
        .and_then(|seed| seed.parse::<u64>().ok())
    else {
        return;
    };
    let (generic, erased) = program(seed);
    for (name, text) in &generic {
        println!("--- {}\n{}", name, text);
    }
    println!("--- erased\n{}", erased);
    let root = unique_temp_dir("one");
    println!("{:?}", check_seed(seed, &root, &root.join("cache")));
}
