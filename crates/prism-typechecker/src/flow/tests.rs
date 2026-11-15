//! Tests of the flow pass: each operation on its own, then generated bodies.
//!
//! Every [`FlowFacts`] built here runs the scoped pass and the reference over copied maps side
//! by side (`cfg(debug_assertions)`), and panics where they disagree. The generated bodies are
//! also run: an interpreter picks branches, iteration counts and the moments lambdas are called
//! at random, and checks that every read the pass narrowed finds a value that is not `null`.
//! That is the soundness the rules owe, whichever implementation applies them.

use super::*;
use prism_ast::Span;
use prism_typed_tree::{ExpressionId, LocalId};

fn not_null(flow: &mut FlowFacts, path: PathId) -> FactList {
    flow.list_of(path, Fact::not_null())
}

/// Whether a read of `path` is narrowed here.
fn narrowed(flow: &mut FlowFacts, path: PathId) -> bool {
    match flow.read(path) {
        Some(fact) => {
            let node = ExpressionId(flow.reads.len() as u32);
            flow.narrowed(path, node);
            fact.not_null
        }
        None => false,
    }
}

fn var(flow: &mut FlowFacts, local: u32) -> PathId {
    flow.intern_local(LocalId(local), false)
}

fn val(flow: &mut FlowFacts, local: u32) -> PathId {
    flow.intern_local(LocalId(local), true)
}

#[test]
fn paths_are_interned_once() {
    let mut flow = FlowFacts::new();
    assert!(flow.is_idle());
    assert_eq!(flow.local_path(LocalId(3)), None);
    let u = val(&mut flow, 3);
    assert!(!flow.is_idle());
    assert_eq!(val(&mut flow, 3), u);
    assert_eq!(flow.local_path(LocalId(3)), Some(u));
    assert_eq!(flow.local_path(LocalId(2)), None);
    assert_eq!(flow.field_path(u, 1), None);
    let nick = flow.intern_field(u, 1);
    assert_eq!(flow.intern_field(u, 1), nick);
    assert_eq!(flow.field_path(u, 1), Some(nick));
    assert_ne!(flow.intern_field(u, 0), nick);
    let value = DeclarationPath::new("main", "MOTTO");
    assert_eq!(flow.value_path(&value), None);
    let motto = flow.intern_value(&value);
    assert_eq!(flow.value_path(&value), Some(motto));
}

#[test]
fn facts_meet_and_combine() {
    let known = Fact::not_null();
    let nothing = Fact::default();
    assert!(known.meet(&nothing).is_empty());
    assert_eq!(known.meet(&known), known);
    assert_eq!(known.and(&nothing), known);
    assert!(known.implies(&nothing));
    assert!(!nothing.implies(&known));
    let typed = Fact {
        not_null: true,
        types: vec![Type::Int],
    };
    assert_eq!(typed.meet(&known), known);
    assert_eq!(typed.and(&known), typed);
    assert!(typed.implies(&known));
    assert!(!known.implies(&typed));
}

#[test]
fn a_fact_is_read_in_its_scope_and_below() {
    let mut flow = FlowFacts::new();
    let s = val(&mut flow, 0);
    assert!(!narrowed(&mut flow, s));
    let fact = not_null(&mut flow, s);
    flow.assume(&fact);
    assert!(narrowed(&mut flow, s));
    flow.open();
    assert!(narrowed(&mut flow, s));
    let branch = flow.close();
    flow.absorb(branch);
    assert!(narrowed(&mut flow, s));
    assert!(flow.is_balanced());
}

#[test]
fn a_branch_hides_its_facts_from_its_sibling_and_a_join_meets_them() {
    let mut flow = FlowFacts::new();
    let (a, b) = (val(&mut flow, 0), val(&mut flow, 1));
    // `if (c) { a and b learned } else { a learned }`
    flow.open();
    let fact = not_null(&mut flow, a);
    flow.assume(&fact);
    let fact = not_null(&mut flow, b);
    flow.assume(&fact);
    let then = flow.close();
    flow.open();
    assert!(!narrowed(&mut flow, a));
    let fact = not_null(&mut flow, a);
    flow.assume(&fact);
    assert!(narrowed(&mut flow, a));
    let otherwise = flow.close();
    assert!(!narrowed(&mut flow, a));
    flow.join(then, otherwise);
    assert!(narrowed(&mut flow, a));
    assert!(!narrowed(&mut flow, b));
}

#[test]
fn the_branch_that_reaches_the_join_keeps_its_facts() {
    let mut flow = FlowFacts::new();
    let s = val(&mut flow, 0);
    // `if (s == null) return`
    flow.open();
    flow.mark_exit();
    let then = flow.close();
    assert!(then.exits());
    flow.open();
    let fact = not_null(&mut flow, s);
    flow.assume(&fact);
    let otherwise = flow.close();
    flow.join(then, otherwise);
    assert!(narrowed(&mut flow, s));

    // Both branches exit: so does the scope around them.
    flow.open();
    flow.open();
    flow.mark_exit();
    let then = flow.close();
    flow.open();
    flow.mark_exit();
    let otherwise = flow.close();
    flow.join(then, otherwise);
    let around = flow.close();
    assert!(around.exits());
    flow.absorb(around);
}

#[test]
fn nested_exits_keep_every_fact_without_a_join() {
    let mut flow = FlowFacts::new();
    let paths: Vec<PathId> = (0..40).map(|local| val(&mut flow, local)).collect();
    // `if (p0 != null) { if (p1 != null) { … } else return } else return`, 40 deep.
    for &path in &paths {
        flow.open();
        let fact = not_null(&mut flow, path);
        flow.assume(&fact);
    }
    for &path in &paths {
        assert!(narrowed(&mut flow, path));
    }
    for _ in &paths {
        let then = flow.close();
        flow.open();
        flow.mark_exit();
        let otherwise = flow.close();
        flow.join(then, otherwise);
    }
    for &path in &paths {
        assert!(narrowed(&mut flow, path));
    }
    assert!(flow.is_balanced());
}

#[test]
fn an_assignment_ends_the_facts_where_it_can_be_seen() {
    let mut flow = FlowFacts::new();
    let s = var(&mut flow, 0);
    let fact = not_null(&mut flow, s);
    flow.assume(&fact);
    // `if (c) { s = null } else { s.length }`
    flow.open();
    flow.assigned(LocalId(0), Span::dummy(), false);
    assert!(!narrowed(&mut flow, s));
    let then = flow.close();
    flow.open();
    assert!(narrowed(&mut flow, s));
    let otherwise = flow.close();
    flow.join(then, otherwise);
    assert!(!narrowed(&mut flow, s));

    // `if (c) { s = null; return }`: the assignment is never seen.
    let fact = not_null(&mut flow, s);
    flow.assume(&fact);
    flow.open();
    flow.assigned(LocalId(0), Span::dummy(), false);
    flow.mark_exit();
    let then = flow.close();
    flow.open();
    let otherwise = flow.close();
    flow.join(then, otherwise);
    assert!(narrowed(&mut flow, s));
}

#[test]
fn a_fact_reestablished_in_one_branch_meets_the_one_from_before() {
    let mut flow = FlowFacts::new();
    let s = var(&mut flow, 0);
    let fact = not_null(&mut flow, s);
    flow.assume(&fact);
    // `if (c) { s = cut(s) }`
    flow.open();
    flow.assigned(LocalId(0), Span::dummy(), false);
    let fact = not_null(&mut flow, s);
    flow.assume(&fact);
    let then = flow.close();
    flow.open();
    let otherwise = flow.close();
    flow.join(then, otherwise);
    assert!(narrowed(&mut flow, s));

    // The same, the fact learned by a guard nested in the branch.
    flow.open();
    flow.assigned(LocalId(0), Span::dummy(), false);
    flow.open();
    flow.mark_exit();
    let guard = flow.close();
    flow.open();
    let fact = not_null(&mut flow, s);
    flow.assume(&fact);
    let rest = flow.close();
    flow.join(guard, rest);
    let then = flow.close();
    flow.open();
    let otherwise = flow.close();
    flow.join(then, otherwise);
    assert!(narrowed(&mut flow, s));
}

#[test]
fn a_stale_fact_of_a_condition_is_not_learned() {
    let mut flow = FlowFacts::new();
    let s = var(&mut flow, 0);
    // `s != null && clear(&mut s)`: the test's fact is about the value before the call.
    let tested = not_null(&mut flow, s);
    flow.open();
    flow.assume(&tested);
    flow.assigned(LocalId(0), Span::dummy(), false);
    let operand = flow.close();
    flow.absorb(operand);
    flow.assume(&tested);
    assert!(!narrowed(&mut flow, s));

    // `(s == null || clear(&mut s)) && s == null`, when false: on the path where the left
    // operand was false, `s` was cleared after its test.
    let earlier = not_null(&mut flow, s);
    flow.assigned(LocalId(0), Span::dummy(), false);
    let later = not_null(&mut flow, s);
    let both = flow.intersect(earlier, later);
    assert!(both.is_empty());

    // Without the assignment, both outcomes prove the fact.
    let earlier = not_null(&mut flow, s);
    let later = not_null(&mut flow, s);
    let both = flow.intersect(earlier, later);
    flow.assume(&both);
    assert!(narrowed(&mut flow, s));
}

#[test]
fn lists_concatenate_and_intersect() {
    let mut flow = FlowFacts::new();
    let (a, b, c) = (val(&mut flow, 0), val(&mut flow, 1), val(&mut flow, 2));
    let (in_a, in_b) = (not_null(&mut flow, a), not_null(&mut flow, b));
    let left = flow.concat(in_a, in_b);
    let (in_b, in_c) = (not_null(&mut flow, b), not_null(&mut flow, c));
    let right = flow.concat(in_b, in_c);
    let common = flow.intersect(left, right);
    flow.assume(&common);
    assert!(!narrowed(&mut flow, a));
    assert!(narrowed(&mut flow, b));
    assert!(!narrowed(&mut flow, c));
    let empty = flow.concat(FactList::default(), FactList::default());
    assert!(empty.is_empty());
}

#[test]
fn a_loop_that_assigns_makes_the_reads_of_an_earlier_fact_impossible() {
    let mut flow = FlowFacts::new();
    let s = var(&mut flow, 0);
    let fact = not_null(&mut flow, s);
    flow.assume(&fact);
    flow.enter_loop();
    flow.open();
    assert!(narrowed(&mut flow, s));
    flow.assigned(LocalId(0), Span::new(7, 8, 3, 1), false);
    let body = flow.close();
    flow.absorb(body);
    flow.exit_loop();
    assert!(!narrowed(&mut flow, s));
    let impossible = flow.finish();
    assert_eq!(impossible.len(), 1);
    assert_eq!(impossible[0].reason, Impossible::Loop);
    assert_eq!(impossible[0].assignment, Span::new(7, 8, 3, 1));

    // A loop that only reads keeps the fact; so does a test inside the loop.
    let mut flow = FlowFacts::new();
    let s = var(&mut flow, 0);
    let fact = not_null(&mut flow, s);
    flow.assume(&fact);
    flow.enter_loop();
    flow.open();
    assert!(narrowed(&mut flow, s));
    let body = flow.close();
    flow.absorb(body);
    flow.exit_loop();
    flow.enter_loop();
    flow.open();
    let fact = not_null(&mut flow, s);
    flow.assume(&fact);
    assert!(narrowed(&mut flow, s));
    flow.assigned(LocalId(0), Span::dummy(), false);
    let body = flow.close();
    flow.absorb(body);
    flow.exit_loop();
    assert!(flow.finish().is_empty());
}

#[test]
fn the_writes_of_a_branch_that_leaves_a_loop_are_seen_after_it() {
    let mut flow = FlowFacts::new();
    let (s, t) = (var(&mut flow, 0), var(&mut flow, 1));
    for path in [s, t] {
        let fact = not_null(&mut flow, path);
        flow.assume(&fact);
    }
    flow.enter_loop();
    flow.open();
    // `if (c) { t = null; break }`
    flow.open();
    flow.assigned(LocalId(1), Span::dummy(), false);
    flow.mark_exit();
    let then = flow.close();
    flow.open();
    let otherwise = flow.close();
    flow.join(then, otherwise);
    let body = flow.close();
    flow.absorb(body);
    flow.exit_loop();
    assert!(narrowed(&mut flow, s));
    assert!(!narrowed(&mut flow, t));
}

#[test]
fn a_lambda_uses_only_the_facts_nothing_can_undo() {
    let mut flow = FlowFacts::new();
    let (fixed, variable) = (val(&mut flow, 0), var(&mut flow, 1));
    for path in [fixed, variable] {
        let fact = not_null(&mut flow, path);
        flow.assume(&fact);
    }
    flow.enter_lambda();
    assert!(narrowed(&mut flow, fixed));
    assert!(!narrowed(&mut flow, variable));
    // A test inside the lambda holds there.
    let fact = not_null(&mut flow, variable);
    flow.assume(&fact);
    assert!(narrowed(&mut flow, variable));
    flow.exit_lambda();
    assert!(narrowed(&mut flow, variable));
    assert!(flow.finish().is_empty());

    // A lambda that assigns the local makes every narrowed read of it impossible.
    flow.enter_lambda();
    flow.assigned(LocalId(1), Span::new(1, 2, 9, 9), true);
    flow.exit_lambda();
    assert!(!narrowed(&mut flow, variable));
    let impossible = flow.finish();
    assert_eq!(impossible.len(), 2);
    assert!(impossible
        .iter()
        .all(|read| read.reason == Impossible::Lambda && read.local == LocalId(1)));
}

#[test]
fn the_exit_of_a_loop_learns_what_its_condition_gave_when_false() {
    let mut flow = FlowFacts::new();
    let s = var(&mut flow, 0);
    // `while (s == null) { s = next() }`
    flow.enter_loop();
    flow.open();
    let when_false = not_null(&mut flow, s);
    let when_false = flow.retain_current(when_false);
    flow.assigned(LocalId(0), Span::dummy(), false);
    let body = flow.close();
    flow.absorb(body);
    flow.exit_loop();
    assert!(!narrowed(&mut flow, s));
    flow.assume_now(&when_false);
    assert!(narrowed(&mut flow, s));
}

// --- Generated bodies

/// A small generator of well-distributed numbers, seeded.
struct Random(u64);

impl Random {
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

/// The bindings of a generated body: `VARS` nullable `var`s, `VALS` nullable `val`s, and
/// `STRUCTS` structs with `FIELDS` nullable `val` fields each, the first a `val` and the others
/// `var`s. A path is a nullable binding or a field of a struct.
const VARS: usize = 3;
const VALS: usize = 1;
const STRUCTS: usize = 2;
const FIELDS: usize = 2;
const SCALARS: usize = VARS + VALS;
const LOCALS: usize = SCALARS + STRUCTS;
const PATHS: usize = SCALARS + STRUCTS * FIELDS;

fn is_fixed(local: usize) -> bool {
    (VARS..SCALARS).contains(&local) || local == SCALARS
}

/// The binding at the root of path `path`.
fn root_of(path: usize) -> usize {
    if path < SCALARS {
        path
    } else {
        SCALARS + (path - SCALARS) / FIELDS
    }
}

#[derive(Debug, Clone)]
enum Condition {
    /// `path == null` (`equal`) or `path != null`.
    Test {
        path: usize,
        equal: bool,
    },
    Not(Box<Condition>),
    And(Box<Condition>, Box<Condition>),
    Or(Box<Condition>, Box<Condition>),
    /// A condition that says nothing, and is either.
    Opaque,
    /// A call that may replace the local through a mutable borrow, and returns either.
    Mutating(usize),
    /// `return` as an operand: `c || return`.
    Exit,
    /// `else`.
    Always,
}

#[derive(Debug, Clone)]
enum Statement {
    If(Condition, Vec<Statement>, Vec<Statement>),
    While(Condition, Vec<Statement>),
    DoWhile(Vec<Statement>, Condition),
    For(Vec<Statement>),
    Lambda(Vec<Statement>),
    /// `local = value`, the value being of a non-null type or not.
    Assign {
        local: usize,
        non_null: bool,
    },
    /// A mutable borrow of the scalar `local`: of its payload when it is narrowed (it stays
    /// what it was), of the nullable itself otherwise.
    Mutate {
        local: usize,
        read: usize,
    },
    Read {
        path: usize,
        read: usize,
    },
    Return,
    Break,
    Continue,
    /// `path ?: { … }`.
    Elvis(usize, Vec<Statement>),
    /// `when { condition -> …; … }`, its last condition `else` when it is exhaustive.
    When(Vec<(Condition, Vec<Statement>)>),
    /// `require(condition)`.
    Assert(Condition),
    /// A condition evaluated for its effects: `c || return`.
    Evaluate(Condition),
}

struct Generator {
    random: Random,
    reads: usize,
    /// The paths most tests, reads and assignments of the body are about, so that they meet.
    hot: [usize; 2],
}

impl Generator {
    fn new(seed: u64) -> Self {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let hot = [random.below(PATHS), random.below(PATHS)];
        Generator {
            random,
            reads: 0,
            hot,
        }
    }

    fn path(&mut self) -> usize {
        if self.random.chance(70) {
            return self.hot[self.random.below(2)];
        }
        self.random.below(PATHS)
    }

    fn assignable(&mut self) -> usize {
        let hot = root_of(self.hot[self.random.below(2)]);
        if !is_fixed(hot) && self.random.chance(70) {
            return hot;
        }
        loop {
            let local = self.random.below(LOCALS);
            if !is_fixed(local) {
                return local;
            }
        }
    }

    fn read(&mut self) -> usize {
        self.reads += 1;
        self.reads - 1
    }

    fn condition(&mut self, depth: usize, exit: bool) -> Condition {
        match self.random.below(if depth == 0 { 5 } else { 10 }) {
            0..=2 => Condition::Test {
                path: self.path(),
                equal: self.random.chance(50),
            },
            3 => Condition::Opaque,
            4 if self.random.chance(60) => Condition::Mutating(self.assignable()),
            4 => Condition::Opaque,
            5 => Condition::Not(Box::new(self.condition(depth - 1, false))),
            _ => {
                let left = Box::new(self.condition(depth - 1, false));
                let right = if exit && self.random.chance(20) {
                    Condition::Exit
                } else if self.random.chance(20) {
                    Condition::Mutating(self.assignable())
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

    fn block(&mut self, depth: usize, loops: usize) -> Vec<Statement> {
        let count = 1 + self.random.below(4);
        (0..count).map(|_| self.statement(depth, loops)).collect()
    }

    fn statement(&mut self, depth: usize, loops: usize) -> Statement {
        let simple = depth == 0;
        match self.random.below(if simple { 9 } else { 20 }) {
            0..=3 => Statement::Read {
                path: self.path(),
                read: self.read(),
            },
            4 => Statement::Assign {
                local: self.assignable(),
                non_null: self.random.chance(40),
            },
            5 => Statement::Mutate {
                local: match self.hot[self.random.below(2)] {
                    hot if hot < VARS => hot,
                    _ => self.random.below(VARS),
                },
                read: self.read(),
            },
            6 if self.random.chance(40) => Statement::Return,
            6 if loops > 0 && self.random.chance(50) => Statement::Break,
            6 if loops > 0 => Statement::Continue,
            6 => Statement::Read {
                path: self.path(),
                read: self.read(),
            },
            7 => Statement::Assert(self.condition(1, false)),
            8 => Statement::Evaluate(self.condition(2, true)),
            9..=12 => {
                let condition = self.condition(2, false);
                let then = self.block(depth - 1, loops);
                let otherwise = if self.random.chance(50) {
                    self.block(depth - 1, loops)
                } else {
                    Vec::new()
                };
                Statement::If(condition, then, otherwise)
            }
            13 => Statement::While(self.condition(2, false), self.block(depth - 1, loops + 1)),
            14 => Statement::DoWhile(self.block(depth - 1, loops + 1), self.condition(2, false)),
            15 => Statement::For(self.block(depth - 1, loops + 1)),
            16 => Statement::Lambda(self.block(depth - 1, 0)),
            17 => Statement::Elvis(self.path(), self.block(depth - 1, loops)),
            _ => {
                let exhaustive = self.random.chance(50);
                let count = 1 + self.random.below(3);
                let mut branches: Vec<(Condition, Vec<Statement>)> = (0..count)
                    .map(|_| (self.condition(1, false), self.block(depth - 1, loops)))
                    .collect();
                if exhaustive {
                    branches.push((Condition::Always, self.block(depth - 1, loops)));
                }
                Statement::When(branches)
            }
        }
    }
}

/// Checks a generated body as the checker checks a real one: the same calls, in the same order
/// (`checker/expressions.rs`, `checker/statements.rs`, `checker/smart_casts.rs`).
struct Driver {
    flow: FlowFacts,
    /// Whether each read was narrowed.
    narrowed: Vec<bool>,
    /// The jumps that target each open loop.
    jumps: Vec<(bool, bool)>,
    lambdas: usize,
}

impl Driver {
    fn known(&self, path: usize) -> Option<PathId> {
        if path < SCALARS {
            return self.flow.local_path(LocalId(path as u32));
        }
        let parent = self.flow.local_path(LocalId(root_of(path) as u32))?;
        self.flow.field_path(parent, (path - SCALARS) % FIELDS)
    }

    fn intern(&mut self, path: usize) -> PathId {
        let root = root_of(path);
        let parent = self.flow.intern_local(LocalId(root as u32), is_fixed(root));
        if path < SCALARS {
            parent
        } else {
            self.flow.intern_field(parent, (path - SCALARS) % FIELDS)
        }
    }

    fn read(&mut self, path: usize, read: usize) -> bool {
        let Some(path) = self.known(path) else {
            return false;
        };
        match self.flow.read(path) {
            Some(fact) if fact.not_null => {
                self.flow.narrowed(path, ExpressionId(read as u32));
                self.narrowed[read] = true;
                true
            }
            _ => false,
        }
    }

    fn assigned(&mut self, local: usize) {
        let span = Span::new(local, local + 1, 1, 1);
        self.flow
            .assigned(LocalId(local as u32), span, self.lambdas > 0);
    }

    fn condition(&mut self, condition: &Condition) -> Implications {
        match condition {
            Condition::Test { path, equal } => {
                let path = self.intern(*path);
                let facts = self.flow.list_of(path, Fact::not_null());
                if *equal {
                    Implications {
                        when_true: FactList::default(),
                        when_false: facts,
                    }
                } else {
                    Implications {
                        when_true: facts,
                        when_false: FactList::default(),
                    }
                }
            }
            Condition::Not(operand) => self.condition(operand).negated(),
            Condition::And(left, right) | Condition::Or(left, right) => {
                let conjunction = matches!(condition, Condition::And(..));
                let left = self.condition(left);
                let (under, other) = if conjunction {
                    (left.when_true, left.when_false)
                } else {
                    (left.when_false, left.when_true)
                };
                self.flow.open();
                self.flow.assume(&under);
                let right = self.condition(right);
                let operand = self.flow.close();
                let exits = operand.exits();
                self.flow.absorb(operand);
                let (also, either) = if conjunction {
                    (right.when_true, right.when_false)
                } else {
                    (right.when_false, right.when_true)
                };
                if exits {
                    self.flow.assume(&other);
                    return Implications::default();
                }
                let both = self.flow.concat(under, also);
                let one = self.flow.intersect(other, either);
                if conjunction {
                    Implications {
                        when_true: both,
                        when_false: one,
                    }
                } else {
                    Implications {
                        when_true: one,
                        when_false: both,
                    }
                }
            }
            Condition::Opaque | Condition::Always => Implications::default(),
            Condition::Mutating(local) => {
                self.assigned(*local);
                Implications::default()
            }
            Condition::Exit => {
                self.flow.mark_exit();
                Implications::default()
            }
        }
    }

    fn block(&mut self, statements: &[Statement]) {
        for statement in statements {
            self.statement(statement);
        }
    }

    fn statement(&mut self, statement: &Statement) {
        match statement {
            Statement::If(condition, then, otherwise) => {
                let implications = self.condition(condition);
                self.flow.open();
                self.flow.assume(&implications.when_true);
                self.block(then);
                let then = self.flow.close();
                self.flow.open();
                self.flow.assume(&implications.when_false);
                self.block(otherwise);
                let otherwise = self.flow.close();
                self.flow.join(then, otherwise);
            }
            Statement::While(condition, body) => {
                self.flow.enter_loop();
                self.flow.open();
                let implications = self.condition(condition);
                self.flow.assume(&implications.when_true);
                let when_false = self.flow.retain_current(implications.when_false);
                self.jumps.push((false, false));
                self.block(body);
                let (breaks, _) = self.jumps.pop().unwrap();
                let pass = self.flow.close();
                self.flow.absorb(pass);
                self.flow.exit_loop();
                if !breaks {
                    self.flow.assume_now(&when_false);
                }
            }
            Statement::DoWhile(body, condition) => {
                self.flow.enter_loop();
                self.flow.open();
                self.jumps.push((false, false));
                self.block(body);
                let (breaks, continues) = self.jumps.pop().unwrap();
                if continues {
                    let pass = self.flow.close();
                    self.flow.absorb(pass);
                    self.flow.flush_kept();
                    self.flow.open();
                }
                let implications = self.condition(condition);
                let when_false = self.flow.retain_current(implications.when_false);
                let pass = self.flow.close();
                self.flow.absorb(pass);
                self.flow.exit_loop();
                if !breaks {
                    self.flow.assume_now(&when_false);
                }
            }
            Statement::For(body) => {
                self.flow.enter_loop();
                self.flow.open();
                self.jumps.push((false, false));
                self.block(body);
                self.jumps.pop();
                let pass = self.flow.close();
                self.flow.absorb(pass);
                self.flow.exit_loop();
            }
            Statement::Lambda(body) => {
                self.flow.enter_lambda();
                self.lambdas += 1;
                let jumps = std::mem::take(&mut self.jumps);
                self.block(body);
                self.jumps = jumps;
                self.lambdas -= 1;
                self.flow.exit_lambda();
            }
            Statement::Assign { local, non_null } => {
                self.assigned(*local);
                if *non_null && *local < SCALARS {
                    let path = self.intern(*local);
                    let fact = self.flow.list_of(path, Fact::not_null());
                    self.flow.assume(&fact);
                }
            }
            Statement::Mutate { local, read } => {
                // `place_written`: the smart cast on the way stays true.
                let kept = self.read(*local, *read);
                self.assigned(*local);
                if kept {
                    let path = self.intern(*local);
                    let fact = self.flow.list_of(path, Fact::not_null());
                    self.flow.assume(&fact);
                }
            }
            Statement::Read { path, read } => {
                self.read(*path, *read);
            }
            Statement::Return => self.flow.mark_exit(),
            Statement::Break => {
                if let Some(jumps) = self.jumps.last_mut() {
                    jumps.0 = true;
                }
                self.flow.mark_exit();
            }
            Statement::Continue => {
                if let Some(jumps) = self.jumps.last_mut() {
                    jumps.1 = true;
                }
                self.flow.mark_exit();
            }
            Statement::Elvis(path, fallback) => {
                let path = self.intern(*path);
                let proved = self.flow.list_of(path, Fact::not_null());
                self.flow.open();
                self.block(fallback);
                let operand = self.flow.close();
                let exits = operand.exits();
                self.flow.absorb(operand);
                if exits {
                    self.flow.assume(&proved);
                }
            }
            Statement::When(branches) => {
                let mut ended = Vec::new();
                let mut exhaustive = false;
                for (condition, body) in branches {
                    let implications = self.condition(condition);
                    exhaustive = matches!(condition, Condition::Always);
                    self.flow.open();
                    self.flow.assume(&implications.when_true);
                    self.block(body);
                    ended.push(self.flow.close());
                    self.flow.open();
                    self.flow.assume(&implications.when_false);
                }
                if exhaustive {
                    self.flow.mark_exit();
                }
                while let Some(branch) = ended.pop() {
                    let rest = self.flow.close();
                    self.flow.join(branch, rest);
                }
            }
            Statement::Assert(condition) => {
                let implications = self.condition(condition);
                self.flow.assume(&implications.when_true);
            }
            Statement::Evaluate(condition) => {
                self.condition(condition);
            }
        }
    }
}

/// How a block ended.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Ended {
    Normally,
    Returned,
    Broke,
    Continued,
    /// The run is abandoned: a failed assertion, or too many steps.
    Stopped,
}

/// Runs a generated body on values, picking at random what the body leaves open.
struct Run<'a> {
    random: Random,
    /// Whether each nullable binding holds a value.
    scalars: [bool; SCALARS],
    /// Whether each field of each struct holds a value.
    structs: [[bool; FIELDS]; STRUCTS],
    narrowed: &'a [bool],
    lambdas: Vec<&'a [Statement]>,
    steps: usize,
    /// The reads that found `null` where the pass promised a value.
    unsound: Vec<usize>,
}

impl<'a> Run<'a> {
    fn holds_value(&self, path: usize) -> bool {
        if path < SCALARS {
            self.scalars[path]
        } else {
            let field = path - SCALARS;
            self.structs[field / FIELDS][field % FIELDS]
        }
    }

    fn replace(&mut self, local: usize, non_null: bool) {
        if local < SCALARS {
            self.scalars[local] = non_null || self.random.chance(50);
        } else {
            for field in 0..FIELDS {
                self.structs[local - SCALARS][field] = self.random.chance(50);
            }
        }
    }

    fn evaluate(&mut self, condition: &'a Condition) -> Result<bool, Ended> {
        Ok(match condition {
            Condition::Test { path, equal } => self.holds_value(*path) != *equal,
            Condition::Not(operand) => !self.evaluate(operand)?,
            Condition::And(left, right) => self.evaluate(left)? && self.evaluate(right)?,
            Condition::Or(left, right) => self.evaluate(left)? || self.evaluate(right)?,
            Condition::Opaque => self.random.chance(50),
            Condition::Always => true,
            Condition::Mutating(local) => {
                self.replace(*local, false);
                self.random.chance(50)
            }
            Condition::Exit => return Err(Ended::Returned),
        })
    }

    /// Calls, perhaps, some of the lambdas created so far: any of them may run at any time.
    fn call_lambdas(&mut self) -> Result<(), Ended> {
        while !self.lambdas.is_empty() && self.random.chance(15) {
            let lambda = self.lambdas[self.random.below(self.lambdas.len())];
            if self.block(lambda) == Ended::Stopped {
                return Err(Ended::Stopped);
            }
        }
        Ok(())
    }

    fn block(&mut self, statements: &'a [Statement]) -> Ended {
        for statement in statements {
            self.steps += 1;
            if self.steps > 400 {
                return Ended::Stopped;
            }
            if let Err(ended) = self.call_lambdas() {
                return ended;
            }
            match self.statement(statement) {
                Ok(Ended::Normally) => {}
                Ok(ended) | Err(ended) => return ended,
            }
        }
        Ended::Normally
    }

    fn statement(&mut self, statement: &'a Statement) -> Result<Ended, Ended> {
        match statement {
            Statement::If(condition, then, otherwise) => {
                let branch = if self.evaluate(condition)? {
                    then
                } else {
                    otherwise
                };
                return Ok(self.block(branch));
            }
            Statement::While(condition, body) => loop {
                self.steps += 1;
                if self.steps > 400 {
                    return Ok(Ended::Stopped);
                }
                if !self.evaluate(condition)? {
                    break;
                }
                match self.block(body) {
                    Ended::Broke => break,
                    Ended::Normally | Ended::Continued => {}
                    ended => return Ok(ended),
                }
            },
            Statement::DoWhile(body, condition) => loop {
                self.steps += 1;
                if self.steps > 400 {
                    return Ok(Ended::Stopped);
                }
                match self.block(body) {
                    Ended::Broke => break,
                    Ended::Normally | Ended::Continued => {}
                    ended => return Ok(ended),
                }
                if !self.evaluate(condition)? {
                    break;
                }
            },
            Statement::For(body) => {
                for _ in 0..self.random.below(4) {
                    match self.block(body) {
                        Ended::Broke => break,
                        Ended::Normally | Ended::Continued => {}
                        ended => return Ok(ended),
                    }
                }
            }
            Statement::Lambda(body) => self.lambdas.push(body),
            Statement::Assign { local, non_null } => self.replace(*local, *non_null),
            Statement::Mutate { local, read } => {
                if self.narrowed[*read] {
                    // A borrow of the payload: it must be there, and it stays.
                    if !self.scalars[*local] {
                        self.unsound.push(*read);
                    }
                } else {
                    self.replace(*local, false);
                }
            }
            Statement::Read { path, read } => {
                if self.narrowed[*read] && !self.holds_value(*path) {
                    self.unsound.push(*read);
                }
            }
            Statement::Return => return Ok(Ended::Returned),
            Statement::Break => return Ok(Ended::Broke),
            Statement::Continue => return Ok(Ended::Continued),
            Statement::Elvis(path, fallback) => {
                if !self.holds_value(*path) {
                    return Ok(self.block(fallback));
                }
            }
            Statement::When(branches) => {
                for (condition, body) in branches {
                    if self.evaluate(condition)? {
                        return Ok(self.block(body));
                    }
                }
            }
            Statement::Assert(condition) => {
                if !self.evaluate(condition)? {
                    return Ok(Ended::Stopped);
                }
            }
            Statement::Evaluate(condition) => {
                self.evaluate(condition)?;
            }
        }
        Ok(Ended::Normally)
    }
}

/// What checking the bodies of the seeds `seeds` found.
#[derive(Debug, Default)]
struct Outcome {
    bodies: usize,
    /// The bodies no read of which is impossible, which were run.
    run: usize,
    reads: usize,
    narrowed: usize,
    impossible: usize,
}

/// Generates a body per seed, checks it with both implementations (which panic where they
/// disagree), and runs each body without impossible reads several times.
fn check_generated_bodies(seeds: std::ops::Range<u64>) -> Outcome {
    let mut outcome = Outcome::default();
    for seed in seeds {
        let mut generator = Generator::new(seed);
        let body = generator.block(4, 0);
        let mut driver = Driver {
            flow: FlowFacts::with_reference(true),
            narrowed: vec![false; generator.reads],
            jumps: Vec::new(),
            lambdas: 0,
        };
        driver.block(&body);
        assert!(
            driver.flow.is_balanced(),
            "seed {}: a scope is left open",
            seed
        );
        let impossible = driver.flow.finish();
        outcome.bodies += 1;
        outcome.reads += generator.reads;
        outcome.narrowed += driver.narrowed.iter().filter(|narrowed| **narrowed).count();
        outcome.impossible += impossible.len();
        // A body with an impossible read does not compile.
        if !impossible.is_empty() {
            continue;
        }
        outcome.run += 1;
        for attempt in 0..40u64 {
            let mut random = Random((seed + 1).wrapping_mul(attempt * 2 + 1) | 1);
            let mut scalars = [false; SCALARS];
            for scalar in &mut scalars {
                *scalar = random.chance(50);
            }
            let mut structs = [[false; FIELDS]; STRUCTS];
            for fields in &mut structs {
                for field in fields {
                    *field = random.chance(50);
                }
            }
            let mut run = Run {
                random,
                scalars,
                structs,
                narrowed: &driver.narrowed,
                lambdas: Vec::new(),
                steps: 0,
                unsound: Vec::new(),
            };
            run.block(&body);
            // The lambdas may still be called after the body returned.
            for _ in 0..3 {
                run.steps = 0;
                let _ = run.call_lambdas();
            }
            assert!(
                run.unsound.is_empty(),
                "seed {}, attempt {}: the narrowed reads {:?} found null in\n{:#?}",
                seed,
                attempt,
                run.unsound,
                body
            );
        }
    }
    outcome
}

/// "The pass agrees with copied maps", and what both narrow holds a value.
#[test]
fn the_pass_agrees_with_copied_maps() {
    let outcome = check_generated_bodies(0..2_000);
    // The generator must exercise what it claims to.
    assert!(outcome.narrowed > 2_000, "{:?}", outcome);
    assert!(outcome.impossible > 100, "{:?}", outcome);
    assert!(outcome.run > 800, "{:?}", outcome);
}

/// The full run of task 7.2: `cargo test -p prism-typechecker --lib flow -- --ignored`.
#[test]
#[ignore]
fn the_pass_agrees_with_copied_maps_on_ten_thousand_bodies() {
    let outcome = check_generated_bodies(0..10_000);
    println!("{:?}", outcome);
}
