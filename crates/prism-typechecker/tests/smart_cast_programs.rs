//! Generated programs: the type checker never accepts a read of `null` (D30 of `smart-casts`).
//!
//! The flow pass has a reference implementation and a differential test beside it
//! (`src/flow/tests.rs`), which drive it by hand, as the checker is meant to. This test goes
//! through the checker itself: a seeded generator writes real source, the parser and the type
//! checker check it, and an interpreter of the same program runs it on random values, knowing
//! which reads the checker accepted. A read the checker accepted at a non-null type that meets
//! `null` when the program runs is a smart cast that reads a payload that is not there.
//!
//! The programs use what the review of `smart-casts` found holes in, beside the constructs of
//! the pass's own generator: a `when` with a subject, guards, several patterns or conditions
//! per branch, assignments and compound assignments whose value assigns their target's
//! binding, lambdas stored and called later, `?:` with an exit, and facts handed on by an
//! assignment. Every scalar is an `Int?`, so that nothing here leans on the borrow checker,
//! which this test does not run: a copy holds no loan.

use prism_typechecker::{TypeChecker, TypeError};

/// The declarations every generated program starts with. `opt`, `maybe` and `flag` stand for
/// values the checker knows nothing of: the interpreter draws them.
const PRELUDE: &str = "\
class S(val x: Int?, var y: Int?)
fun use(n: Int) {}
fun touch(s: &S) {}
fun opt(): Int? = null
fun maybe(): S? = null
fun flag(): Boolean = false
fun clear(n: &mut Int?): Boolean { *n = null; return false }
fun wipeB(o: &mut S?): Boolean { *o = null; return false }
fun reset(s: &mut S): Boolean { *s = S(null, null); return false }
fun bump(n: &mut Int?): Int { *n = null; return 1 }
fun wipe(o: &mut S?): Int? { *o = null; return 1 }
inline fun run(f: () -> Unit) { f() }
inline fun twice(f: () -> Unit) { f(); f() }
";

/// A small generator of well-distributed numbers, seeded.
struct Random(u64);

impl Random {
    fn new(seed: u64) -> Self {
        Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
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

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

/// What a program reads and tests: the `var`s `v0` and `v1`, the parameter `k`, the `var` of
/// struct type `o` and its `val` field, and the fields of the `var` struct `s`, the first a
/// `val` and the second a `var`, which no test narrows.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Path {
    V0,
    V1,
    K,
    O,
    OX,
    SX,
    SY,
}

const SCALARS: [Path; 5] = [Path::V0, Path::V1, Path::K, Path::SX, Path::SY];
const PATHS: [Path; 7] = [
    Path::V0,
    Path::V1,
    Path::K,
    Path::O,
    Path::OX,
    Path::SX,
    Path::SY,
];

impl Path {
    /// The text of a test or of `?:` on the path: `o.x` is reached through `?.`.
    fn tested(self) -> &'static str {
        match self {
            Path::V0 => "v0",
            Path::V1 => "v1",
            Path::K => "k",
            Path::O => "o",
            Path::OX => "o?.x",
            Path::SX => "s.x",
            Path::SY => "s.y",
        }
    }

    /// The statement that compiles only where the path is narrowed.
    fn read(self) -> &'static str {
        match self {
            Path::V0 => "use(v0)",
            Path::V1 => "use(v1)",
            Path::K => "use(k)",
            Path::O => "touch(o)",
            Path::OX => "use(o.x)",
            Path::SX => "use(s.x)",
            Path::SY => "use(s.y)",
        }
    }
}

#[derive(Debug, Clone)]
enum Condition {
    /// `path == null` (`equal`) or `path != null`.
    Test(Path, bool),
    Not(Box<Condition>),
    And(Box<Condition>, Box<Condition>),
    Or(Box<Condition>, Box<Condition>),
    /// `flag()`: either.
    Flag,
    /// `clear(&mut v)`, `wipeB(&mut o)` or `reset(&mut s)`: assigns, and is either.
    Clear(Path),
    /// `return` as an operand.
    Exit,
}

#[derive(Debug, Clone, Copy)]
enum Value {
    Null,
    One,
    Opt,
    From(Path),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Jump {
    Return,
    Break,
    Continue,
}

#[derive(Debug, Clone, Copy)]
enum Pattern {
    Null,
    Literal(i64),
}

#[derive(Debug, Clone)]
struct SubjectBranch {
    patterns: Vec<Pattern>,
    guard: Option<Condition>,
    body: Vec<Statement>,
}

#[derive(Debug, Clone)]
enum Statement {
    /// A read of the path at its non-null type; `usize` is its id.
    Read(Path, usize),
    /// `v = value`, for `v0` or `v1`.
    Assign(Path, Value),
    /// `o = null`, `o = S(opt(), opt())` or `o = maybe()`.
    AssignO(usize),
    /// `s = S(opt(), opt())`.
    AssignS,
    /// `v += 1`, or `v += bump(&mut v)`, whose value assigns its target: a read of `v`.
    Bump(Path, bool, usize),
    /// `o.y = 1`, or `o.y = wipe(&mut o)`, whose value assigns its target's binding: a read
    /// of `o`.
    SetField(bool, usize),
    If(Condition, Vec<Statement>, Vec<Statement>),
    While(Condition, Vec<Statement>),
    DoWhile(Vec<Statement>, Condition),
    For(Vec<Statement>),
    /// `run { … }`, or `twice { … }`.
    Run(Vec<Statement>, bool),
    /// `val gN = { … }`, called by [`Statement::Call`].
    Lambda(usize, Vec<Statement>),
    Call(usize),
    /// `when { c, c -> …; else -> … }`.
    WhenConditions(
        Vec<(Vec<Condition>, Vec<Statement>)>,
        Option<Vec<Statement>>,
    ),
    /// `when (v) { null -> …; 1, 2 if c -> …; else -> … }`.
    WhenSubject(Path, Vec<SubjectBranch>, Option<Vec<Statement>>),
    /// `val eN = path ?: return`.
    Elvis(Path, Jump),
    /// `val bN = condition`.
    Evaluate(Condition),
    Jump(Jump),
}

struct Generator {
    random: Random,
    reads: usize,
    lambdas: usize,
    /// The paths most of the body is about, so that tests, reads and assignments meet.
    hot: [Path; 2],
}

impl Generator {
    fn new(seed: u64) -> Self {
        let mut random = Random::new(seed);
        let hot = [PATHS[random.below(PATHS.len())], PATHS[random.below(5)]];
        Generator {
            random,
            reads: 0,
            lambdas: 0,
            hot,
        }
    }

    fn path(&mut self) -> Path {
        if self.random.chance(70) {
            return self.hot[self.random.below(2)];
        }
        PATHS[self.random.below(PATHS.len())]
    }

    fn variable(&mut self) -> Path {
        match self.hot[self.random.below(2)] {
            hot @ (Path::V0 | Path::V1) if self.random.chance(70) => hot,
            _ if self.random.chance(50) => Path::V0,
            _ => Path::V1,
        }
    }

    fn id(&mut self) -> usize {
        self.reads += 1;
        self.reads - 1
    }

    fn cleared(&mut self) -> Condition {
        let target = match self.hot[self.random.below(2)] {
            Path::O | Path::OX => Path::O,
            Path::SX | Path::SY => Path::SX,
            Path::K => self.variable(),
            variable => variable,
        };
        Condition::Clear(target)
    }

    fn condition(&mut self, depth: usize, exit: bool) -> Condition {
        match self.random.below(if depth == 0 { 6 } else { 11 }) {
            0..=3 => Condition::Test(self.path(), self.random.chance(50)),
            4 => Condition::Flag,
            5 if self.random.chance(60) => self.cleared(),
            5 => Condition::Flag,
            6 => Condition::Not(Box::new(self.condition(depth - 1, false))),
            _ => {
                let left = Box::new(self.condition(depth - 1, false));
                let right = if exit && self.random.chance(25) {
                    Condition::Exit
                } else if self.random.chance(20) {
                    self.cleared()
                } else {
                    self.condition(depth - 1, exit)
                };
                if self.random.chance(50) {
                    Condition::And(left, Box::new(right))
                } else {
                    Condition::Or(left, Box::new(right))
                }
            }
        }
    }

    fn block(&mut self, depth: usize, loops: usize, top: bool) -> Vec<Statement> {
        let count = 1 + self.random.below(if top { 7 } else { 4 });
        (0..count)
            .map(|_| self.statement(depth, loops, top))
            .collect()
    }

    fn jump(&mut self, loops: usize) -> Jump {
        match self.random.below(3) {
            0 if loops > 0 => Jump::Break,
            1 if loops > 0 => Jump::Continue,
            _ => Jump::Return,
        }
    }

    fn statement(&mut self, depth: usize, loops: usize, top: bool) -> Statement {
        let simple = depth == 0;
        match self.random.below(if simple { 14 } else { 26 }) {
            0..=4 => Statement::Read(self.path(), self.id()),
            5 => {
                let value = match self.random.below(5) {
                    0 => Value::Null,
                    1 => Value::One,
                    2 => Value::Opt,
                    _ => Value::From(SCALARS[self.random.below(SCALARS.len())]),
                };
                Statement::Assign(self.variable(), value)
            }
            6 => match self.hot[self.random.below(2)] {
                Path::SX | Path::SY => Statement::AssignS,
                _ => Statement::AssignO(self.random.below(3)),
            },
            7 => Statement::Bump(self.variable(), self.random.chance(15), self.id()),
            8 => Statement::SetField(self.random.chance(20), self.id()),
            9 if self.random.chance(40) => Statement::Jump(self.jump(loops)),
            9 => Statement::Read(self.path(), self.id()),
            10 => Statement::Elvis(self.path(), self.jump(loops)),
            11 => Statement::Evaluate(self.condition(2, true)),
            12 if self.lambdas > 0 => Statement::Call(self.random.below(self.lambdas)),
            12 | 13 => Statement::Read(self.path(), self.id()),
            14..=17 => {
                let condition = self.condition(2, false);
                let then = self.block(depth - 1, loops, false);
                let otherwise = if self.random.chance(50) {
                    self.block(depth - 1, loops, false)
                } else {
                    Vec::new()
                };
                Statement::If(condition, then, otherwise)
            }
            18 => Statement::While(
                self.condition(2, false),
                self.block(depth - 1, loops + 1, false),
            ),
            19 => Statement::DoWhile(
                self.block(depth - 1, loops + 1, false),
                self.condition(2, false),
            ),
            20 => Statement::For(self.block(depth - 1, loops + 1, false)),
            21 if top => {
                // A stored lambda is declared in the body's own block, so that every call
                // written after it sees it.
                let body = self.block(depth - 1, 0, false);
                self.lambdas += 1;
                Statement::Lambda(self.lambdas - 1, body)
            }
            21 => Statement::Run(self.block(depth - 1, 0, false), self.random.chance(40)),
            22 | 23 => {
                let count = 1 + self.random.below(3);
                let branches = (0..count)
                    .map(|_| {
                        let conditions = (0..1 + self.random.below(2))
                            .map(|_| self.condition(1, true))
                            .collect();
                        (conditions, self.block(depth - 1, loops, false))
                    })
                    .collect();
                let otherwise = self
                    .random
                    .chance(50)
                    .then(|| self.block(depth - 1, loops, false));
                Statement::WhenConditions(branches, otherwise)
            }
            _ => {
                let subject = self.variable();
                let count = 1 + self.random.below(3);
                let branches = (0..count)
                    .map(|_| {
                        let patterns = (0..1 + self.random.below(2))
                            .map(|_| match self.random.below(4) {
                                0 => Pattern::Null,
                                literal => Pattern::Literal(literal as i64),
                            })
                            .collect();
                        let guard = self.random.chance(40).then(|| {
                            if self.random.chance(20) {
                                Condition::Clear(subject)
                            } else {
                                self.condition(1, true)
                            }
                        });
                        SubjectBranch {
                            patterns,
                            guard,
                            body: self.block(depth - 1, loops, false),
                        }
                    })
                    .collect();
                let otherwise = self
                    .random
                    .chance(60)
                    .then(|| self.block(depth - 1, loops, false));
                Statement::WhenSubject(subject, branches, otherwise)
            }
        }
    }
}

// --- The source

/// The source of a generated body, with the line of each read.
struct Printer {
    lines: Vec<String>,
    /// The line each read is on, from 1.
    read_lines: Vec<usize>,
    /// The lines of the reads that also write: an assignment to a field of the place read, a
    /// compound assignment of it.
    write_lines: Vec<usize>,
    names: usize,
}

impl Printer {
    /// Writes the label of the lambda passed to `label` on every `return` of the lines from
    /// `start` that has none: those of the lambda's own body, since a lambda nested in it has
    /// labelled its own. A `return` leaves the innermost lambda only, and says so by its label
    /// (`type-system`, "A Return Inside a Lambda Names the Lambda").
    fn label_returns(&mut self, start: usize, label: &str) {
        for line in &mut self.lines[start..] {
            let mut labelled = String::with_capacity(line.len());
            let mut rest = line.as_str();
            while let Some(at) = rest.find("return") {
                let end = at + "return".len();
                labelled.push_str(&rest[..end]);
                let before = rest[..at].chars().next_back();
                let after = rest[end..].chars().next();
                let is_word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
                if !is_word(before) && !is_word(after) && after != Some('@') {
                    labelled.push('@');
                    labelled.push_str(label);
                }
                rest = &rest[end..];
            }
            labelled.push_str(rest);
            *line = labelled;
        }
    }

    fn line(&mut self, depth: usize, text: String) {
        self.lines.push(format!("{}{}", "    ".repeat(depth), text));
    }

    fn read(&mut self, depth: usize, id: usize, text: String) {
        self.line(depth, text);
        if self.read_lines.len() <= id {
            self.read_lines.resize(id + 1, 0);
        }
        self.read_lines[id] = self.lines.len();
    }

    fn name(&mut self) -> usize {
        self.names += 1;
        self.names
    }

    /// A statement after a `when`, so that the `when` is never the value of its block: a
    /// `when` whose value is used must cover every value.
    fn after_when(&mut self, depth: usize) {
        self.line(depth, "use(0)".to_string());
    }

    fn condition(condition: &Condition) -> String {
        match condition {
            Condition::Test(path, true) => format!("{} == null", path.tested()),
            Condition::Test(path, false) => format!("{} != null", path.tested()),
            Condition::Not(inner) => format!("!({})", Self::condition(inner)),
            Condition::And(left, right) => {
                format!(
                    "({}) && ({})",
                    Self::condition(left),
                    Self::condition(right)
                )
            }
            Condition::Or(left, right) => {
                format!(
                    "({}) || ({})",
                    Self::condition(left),
                    Self::condition(right)
                )
            }
            Condition::Flag => "flag()".to_string(),
            Condition::Clear(Path::O | Path::OX) => "wipeB(&mut o)".to_string(),
            Condition::Clear(Path::SX | Path::SY) => "reset(&mut s)".to_string(),
            Condition::Clear(path) => format!("clear(&mut {})", path.tested()),
            Condition::Exit => "return".to_string(),
        }
    }

    fn block(&mut self, depth: usize, statements: &[Statement]) {
        for statement in statements {
            self.statement(depth, statement);
        }
    }

    fn statement(&mut self, depth: usize, statement: &Statement) {
        match statement {
            Statement::Read(path, id) => self.read(depth, *id, path.read().to_string()),
            Statement::Assign(variable, value) => {
                let value = match value {
                    Value::Null => "null",
                    Value::One => "1",
                    Value::Opt => "opt()",
                    Value::From(path) => path.tested(),
                };
                self.line(depth, format!("{} = {}", variable.tested(), value));
            }
            Statement::AssignO(kind) => {
                let value = ["null", "S(opt(), opt())", "maybe()"][*kind];
                self.line(depth, format!("o = {}", value));
            }
            Statement::AssignS => self.line(depth, "s = S(opt(), opt())".to_string()),
            Statement::Bump(variable, clears, id) => {
                let variable = variable.tested();
                let value = if *clears {
                    format!("bump(&mut {})", variable)
                } else {
                    "1".to_string()
                };
                self.read(depth, *id, format!("{} += {}", variable, value));
                self.write_lines.push(self.lines.len());
            }
            Statement::SetField(wipes, id) => {
                let value = if *wipes { "wipe(&mut o)" } else { "1" };
                self.read(depth, *id, format!("o.y = {}", value));
                self.write_lines.push(self.lines.len());
            }
            Statement::If(condition, then, otherwise) => {
                self.line(depth, format!("if ({}) {{", Self::condition(condition)));
                self.block(depth + 1, then);
                if !otherwise.is_empty() {
                    self.line(depth, "} else {".to_string());
                    self.block(depth + 1, otherwise);
                }
                self.line(depth, "}".to_string());
            }
            Statement::While(condition, body) => {
                self.line(depth, format!("while ({}) {{", Self::condition(condition)));
                self.block(depth + 1, body);
                self.line(depth, "}".to_string());
            }
            Statement::DoWhile(body, condition) => {
                self.line(depth, "do {".to_string());
                self.block(depth + 1, body);
                self.line(depth, format!("}} while ({})", Self::condition(condition)));
            }
            Statement::For(body) => {
                let name = self.name();
                self.line(depth, format!("for (i{} in 0..<2) {{", name));
                self.block(depth + 1, body);
                self.line(depth, "}".to_string());
            }
            Statement::Run(body, twice) => {
                let label = if *twice { "twice" } else { "run" };
                self.line(depth, format!("{} {{", label));
                let start = self.lines.len();
                self.block(depth + 1, body);
                self.label_returns(start, label);
                self.line(depth, "}".to_string());
            }
            // A stored lambda has no label, so its body is a `run` of its own, which a
            // `return@run` leaves: the same as leaving the stored lambda.
            Statement::Lambda(index, body) => {
                self.line(depth, format!("val g{} = {{ run {{", index));
                let start = self.lines.len();
                self.block(depth + 1, body);
                self.label_returns(start, "run");
                self.line(depth, "} }".to_string());
            }
            Statement::Call(index) => self.line(depth, format!("g{}()", index)),
            Statement::WhenConditions(branches, otherwise) => {
                self.line(depth, "when {".to_string());
                for (conditions, body) in branches {
                    let conditions: Vec<String> = conditions
                        .iter()
                        .map(|condition| format!("({})", Self::condition(condition)))
                        .collect();
                    self.line(depth + 1, format!("{} -> {{", conditions.join(", ")));
                    self.block(depth + 2, body);
                    self.line(depth + 1, "}".to_string());
                }
                if let Some(otherwise) = otherwise {
                    self.line(depth + 1, "else -> {".to_string());
                    self.block(depth + 2, otherwise);
                    self.line(depth + 1, "}".to_string());
                }
                self.line(depth, "}".to_string());
                self.after_when(depth);
            }
            Statement::WhenSubject(subject, branches, otherwise) => {
                self.line(depth, format!("when ({}) {{", subject.tested()));
                for branch in branches {
                    let patterns: Vec<String> = branch
                        .patterns
                        .iter()
                        .map(|pattern| match pattern {
                            Pattern::Null => "null".to_string(),
                            Pattern::Literal(literal) => literal.to_string(),
                        })
                        .collect();
                    let guard = match &branch.guard {
                        Some(guard) => format!(" if ({})", Self::condition(guard)),
                        None => String::new(),
                    };
                    self.line(depth + 1, format!("{}{} -> {{", patterns.join(", "), guard));
                    self.block(depth + 2, &branch.body);
                    self.line(depth + 1, "}".to_string());
                }
                if let Some(otherwise) = otherwise {
                    self.line(depth + 1, "else -> {".to_string());
                    self.block(depth + 2, otherwise);
                    self.line(depth + 1, "}".to_string());
                }
                self.line(depth, "}".to_string());
                self.after_when(depth);
            }
            Statement::Elvis(path, jump) => {
                let name = self.name();
                let jump = match jump {
                    Jump::Return => "return",
                    Jump::Break => "break",
                    Jump::Continue => "continue",
                };
                // A struct is not moved out of its variable: `o` is tested through its `var`
                // field, which proves `o` and nothing of the field.
                let tested = match path {
                    Path::O => "o?.y",
                    path => path.tested(),
                };
                self.line(depth, format!("val e{} = {} ?: {}", name, tested, jump));
            }
            Statement::Evaluate(condition) => {
                let name = self.name();
                self.line(
                    depth,
                    format!("val b{} = {}", name, Self::condition(condition)),
                );
            }
            Statement::Jump(Jump::Return) => self.line(depth, "return".to_string()),
            Statement::Jump(Jump::Break) => self.line(depth, "break".to_string()),
            Statement::Jump(Jump::Continue) => self.line(depth, "continue".to_string()),
        }
    }
}

/// The source of the program whose body is `body`, the line of each read, and the lines of
/// the reads that also write.
fn source(body: &[Statement]) -> (String, Vec<usize>, Vec<usize>) {
    let mut printer = Printer {
        lines: PRELUDE.lines().map(str::to_string).collect(),
        read_lines: Vec::new(),
        write_lines: Vec::new(),
        names: 0,
    };
    printer.line(
        0,
        "fun body(a0: Int?, a1: Int?, k: Int?, p: S?) {".to_string(),
    );
    for declaration in [
        "var v0 = a0",
        "var v1 = a1",
        "var o = p",
        "var s = S(a0, a1)",
    ] {
        printer.line(1, declaration.to_string());
    }
    printer.block(1, body);
    printer.line(0, "}".to_string());
    (
        printer.lines.join("\n") + "\n",
        printer.read_lines,
        printer.write_lines,
    )
}

// --- The interpreter

#[derive(Debug, Clone, Copy, PartialEq)]
enum Ended {
    Next,
    Jump(Jump),
    /// The run used its steps: what ran so far is the start of a real run.
    OutOfSteps,
}

struct Run<'a> {
    random: Random,
    v: [Option<i64>; 2],
    k: Option<i64>,
    o: Option<[Option<i64>; 2]>,
    s: [Option<i64>; 2],
    accepted: &'a [bool],
    lambdas: Vec<Option<&'a [Statement]>>,
    steps: usize,
    /// The first accepted read that met `null`.
    failed: Option<usize>,
}

impl<'a> Run<'a> {
    fn draw(&mut self) -> Option<i64> {
        match self.random.below(4) {
            0 => None,
            value => Some(value as i64),
        }
    }

    fn value(&self, path: Path) -> Option<i64> {
        match path {
            Path::V0 => self.v[0],
            Path::V1 => self.v[1],
            Path::K => self.k,
            // A struct that is there reads as a value.
            Path::O => self.o.map(|_| 0),
            Path::OX => self.o.and_then(|o| o[0]),
            Path::SX => self.s[0],
            Path::SY => self.s[1],
        }
    }

    fn variable(&mut self, path: Path) -> &mut Option<i64> {
        match path {
            Path::V0 => &mut self.v[0],
            Path::V1 => &mut self.v[1],
            other => panic!("{:?} is not a variable", other),
        }
    }

    fn fail(&mut self, id: usize) {
        self.failed.get_or_insert(id);
    }

    fn condition(&mut self, condition: &'a Condition) -> Result<bool, Ended> {
        Ok(match condition {
            Condition::Test(path, equal) => self.value(*path).is_none() == *equal,
            Condition::Not(inner) => !self.condition(inner)?,
            Condition::And(left, right) => self.condition(left)? && self.condition(right)?,
            Condition::Or(left, right) => self.condition(left)? || self.condition(right)?,
            Condition::Flag => self.random.chance(50),
            Condition::Clear(path) => {
                match path {
                    Path::O | Path::OX => self.o = None,
                    Path::SX | Path::SY => self.s = [None, None],
                    variable => *self.variable(*variable) = None,
                }
                self.random.chance(50)
            }
            Condition::Exit => return Err(Ended::Jump(Jump::Return)),
        })
    }

    fn block(&mut self, statements: &'a [Statement]) -> Ended {
        for statement in statements {
            if self.steps == 0 {
                return Ended::OutOfSteps;
            }
            self.steps -= 1;
            match self.statement(statement) {
                Ok(Ended::Next) => {}
                Ok(ended) | Err(ended) => return ended,
            }
            if self.failed.is_some() {
                return Ended::OutOfSteps;
            }
        }
        Ended::Next
    }

    /// Runs the body of a lambda: a `return` in it leaves the lambda only.
    fn lambda(&mut self, body: &'a [Statement]) -> Ended {
        match self.block(body) {
            Ended::OutOfSteps => Ended::OutOfSteps,
            _ => Ended::Next,
        }
    }

    /// Runs the body of a loop once: whether the loop goes on.
    fn iteration(&mut self, body: &'a [Statement]) -> Result<bool, Ended> {
        match self.block(body) {
            Ended::Next | Ended::Jump(Jump::Continue) => Ok(true),
            Ended::Jump(Jump::Break) => Ok(false),
            ended => Err(ended),
        }
    }

    fn statement(&mut self, statement: &'a Statement) -> Result<Ended, Ended> {
        match statement {
            Statement::Read(path, id) => {
                if self.accepted[*id] && self.value(*path).is_none() {
                    self.fail(*id);
                }
            }
            Statement::Assign(variable, value) => {
                let value = match value {
                    Value::Null => None,
                    Value::One => Some(1),
                    Value::Opt => self.draw(),
                    Value::From(path) => self.value(*path),
                };
                *self.variable(*variable) = value;
            }
            Statement::AssignO(kind) => {
                self.o = match kind {
                    0 => None,
                    1 => Some([self.draw(), self.draw()]),
                    _ if self.random.chance(50) => Some([self.draw(), self.draw()]),
                    _ => None,
                };
            }
            Statement::AssignS => self.s = [self.draw(), self.draw()],
            // A statement the checker rejected is not in the program: it was checked as one
            // that assigns, which only ends facts.
            Statement::Bump(_, _, id) | Statement::SetField(_, id) if !self.accepted[*id] => {}
            Statement::Bump(variable, clears, id) => {
                // The target is read, then the value runs, then the payload is written in
                // place: a value that made the target `null` leaves it `null`.
                match self.value(*variable) {
                    None => self.fail(*id),
                    Some(_) if *clears => {
                        *self.variable(*variable) = None;
                        self.fail(*id);
                    }
                    Some(value) => *self.variable(*variable) = Some((value + 1).min(3)),
                }
            }
            Statement::SetField(wipes, id) => {
                // The value runs, then the field is written through the payload of `o`.
                if *wipes {
                    self.o = None;
                }
                match &mut self.o {
                    Some(o) => o[1] = Some(1),
                    None => self.fail(*id),
                }
            }
            Statement::If(condition, then, otherwise) => {
                let branch = if self.condition(condition)? {
                    then
                } else {
                    otherwise
                };
                return Ok(self.block(branch));
            }
            Statement::While(condition, body) => {
                while self.condition(condition)? && self.iteration(body)? {
                    if self.steps == 0 {
                        return Err(Ended::OutOfSteps);
                    }
                    self.steps -= 1;
                }
            }
            Statement::DoWhile(body, condition) => {
                while self.iteration(body)? && self.condition(condition)? {
                    if self.steps == 0 {
                        return Err(Ended::OutOfSteps);
                    }
                    self.steps -= 1;
                }
            }
            Statement::For(body) => {
                for _ in 0..2 {
                    if !self.iteration(body)? {
                        break;
                    }
                }
            }
            Statement::Run(body, twice) => {
                for _ in 0..1 + usize::from(*twice) {
                    if self.lambda(body) == Ended::OutOfSteps {
                        return Err(Ended::OutOfSteps);
                    }
                }
            }
            Statement::Lambda(index, body) => {
                if self.lambdas.len() <= *index {
                    self.lambdas.resize(*index + 1, None);
                }
                self.lambdas[*index] = Some(body);
            }
            Statement::Call(index) => {
                // A lambda is called only after its declaration ran: the declaration is in
                // the body's own block, before every call.
                if let Some(Some(body)) = self.lambdas.get(*index).copied() {
                    if self.lambda(body) == Ended::OutOfSteps {
                        return Err(Ended::OutOfSteps);
                    }
                }
            }
            Statement::WhenConditions(branches, otherwise) => {
                for (conditions, body) in branches {
                    let mut matched = false;
                    for condition in conditions {
                        if self.condition(condition)? {
                            matched = true;
                            break;
                        }
                    }
                    if matched {
                        return Ok(self.block(body));
                    }
                }
                if let Some(otherwise) = otherwise {
                    return Ok(self.block(otherwise));
                }
            }
            Statement::WhenSubject(subject, branches, otherwise) => {
                // The subject is read once: the branches test that value.
                let value = self.value(*subject);
                for branch in branches {
                    let matched = branch.patterns.iter().any(|pattern| match pattern {
                        Pattern::Null => value.is_none(),
                        Pattern::Literal(literal) => value == Some(*literal),
                    });
                    let guarded = match &branch.guard {
                        Some(guard) if matched => self.condition(guard)?,
                        _ => matched,
                    };
                    if guarded {
                        return Ok(self.block(&branch.body));
                    }
                }
                if let Some(otherwise) = otherwise {
                    return Ok(self.block(otherwise));
                }
            }
            Statement::Elvis(path, jump) => {
                let value = match path {
                    Path::O => self.o.and_then(|o| o[1]),
                    path => self.value(*path),
                };
                if value.is_none() {
                    return Err(Ended::Jump(*jump));
                }
            }
            Statement::Evaluate(condition) => {
                self.condition(condition)?;
            }
            Statement::Jump(jump) => return Err(Ended::Jump(*jump)),
        }
        Ok(Ended::Next)
    }
}

// --- The test

#[derive(Debug, Default)]
struct Outcome {
    programs: usize,
    /// Programs with an `E4040` on a statement that is not only a read: the statement cannot
    /// be taken out of the program, so the program is not run.
    set_aside: usize,
    reads: usize,
    accepted: usize,
    runs: usize,
}

/// Parses and checks `src`, returning its diagnostics.
fn check(src: &str) -> Vec<TypeError> {
    let file = match prism_parser::parse_source(src) {
        Ok(file) => file,
        Err(errors) => panic!("a generated program does not parse: {:?}\n{}", errors, src),
    };
    let mut checker = TypeChecker::new(None, "app").with_library_imports();
    checker.check_module(&file);
    checker.errors
}

fn check_generated_programs(seeds: std::ops::Range<u64>) -> Outcome {
    let mut outcome = Outcome::default();
    for seed in seeds {
        let mut generator = Generator::new(seed);
        let body = generator.block(3, 0, true);
        let (src, read_lines, write_lines) = source(&body);
        let mut accepted = vec![true; generator.reads];
        let mut set_aside = false;
        for error in check(&src) {
            let line = error.span().line as usize;
            match read_lines.iter().position(|read| *read == line) {
                // A statement that writes and whose smart cast is impossible was checked as
                // one that keeps its target narrowed: it cannot be taken out of the program.
                Some(_) if error.code() == "E4040" && write_lines.contains(&line) => {
                    set_aside = true
                }
                Some(read) => accepted[read] = false,
                None if error.code() == "E4040" => set_aside = true,
                None => panic!(
                    "seed {}: an error that is not on a read, {} at line {}: {}\n{}",
                    seed,
                    error.code(),
                    line,
                    error,
                    src
                ),
            }
        }
        outcome.programs += 1;
        if set_aside {
            outcome.set_aside += 1;
            continue;
        }
        outcome.reads += accepted.len();
        outcome.accepted += accepted.iter().filter(|accepted| **accepted).count();
        for run in 0..40 {
            let mut random = Random::new(seed ^ (run + 1u64).wrapping_mul(0x5851_F42D_4C95_7F2D));
            let draw = |random: &mut Random| match random.below(3) {
                0 => None,
                value => Some(value as i64),
            };
            let (a0, a1, k) = (draw(&mut random), draw(&mut random), draw(&mut random));
            let o = random
                .chance(60)
                .then(|| [draw(&mut random), draw(&mut random)]);
            let mut run = Run {
                random,
                v: [a0, a1],
                k,
                o,
                s: [a0, a1],
                accepted: &accepted,
                lambdas: Vec::new(),
                steps: 400,
                failed: None,
            };
            run.block(&body);
            outcome.runs += 1;
            if let Some(read) = run.failed {
                panic!(
                    "seed {}: the read on line {} was accepted and met null\n{}",
                    seed, read_lines[read], src
                );
            }
        }
    }
    outcome
}

#[test]
fn generated_programs_never_read_null() {
    let outcome = check_generated_programs(0..1_500);
    // The generator must reach what it is for: reads the checker accepts, in programs that
    // are run.
    assert!(outcome.accepted * 20 > outcome.reads, "{:?}", outcome);
    assert!(outcome.set_aside * 2 < outcome.programs, "{:?}", outcome);
}

/// The same over many more programs: run it after a change to the pass or to what the checker
/// tells it (`cargo test -p prism-typechecker --test smart_cast_programs -- --ignored`).
#[test]
#[ignore]
fn generated_programs_never_read_null_on_many_programs() {
    let outcome = check_generated_programs(1_500..60_000);
    println!("{:?}", outcome);
}
