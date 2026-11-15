//! The differential generator of `classes` (D8 of its design, "How it is checked"): each
//! generated program is written twice, with classes and as its translation into the language
//! without them, and the two must behave alike.
//!
//! The translation is the one the soundness argument rests on. A class `C` is a struct `C_`
//! whose fields are the class's stored properties, and the type `C` is `Rc<C_>`. A member
//! function is a function whose first parameter is an `Rc<C_>`, and a constructor a function
//! that makes `Rc(C_(...))`. A consuming use of a place is `place.clone()`. An assignment to a
//! property is made through a second reference (`val w = c.clone()`, then `w.n = v`), which
//! is what "Loans stop at an object" amounts to, and so is a path that continues after a
//! `var` property of class type.
//!
//! The programs mix classes with structs, references, lists, nullable properties, `val` and
//! `var` properties of class type, closures that borrow and closures that own their captures,
//! members that replace the property they were called through, and cycles of objects. Both
//! forms must pass `prism check`, and `prism run --check-allocations`, which fills and
//! quarantines freed memory, must give them the same exit status and the same output: no use
//! after a release, no double release, and a leak in one exactly when the other leaks.
//!
//! A fixed set of seeds runs in the suite. `PRISM_FUZZ_SECONDS=<n>` runs new seeds for `n`
//! seconds instead, from `PRISM_FUZZ_SEED` (default: the time), and prints the seeds it ran;
//! `PRISM_FUZZ_PROGRAMS=<n>` changes the size of the fixed set. A failure names its seed and
//! leaves both programs under the test's temporary directory.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The number of classes of a program: `C0` to `C2`, each holding a `val` and a `var`
/// property of the class before it.
const CLASSES: usize = 3;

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

    fn small(&mut self) -> i64 {
        (self.next() % 7) as i64
    }
}

/// An expression of a class type.
#[derive(Clone)]
struct Object {
    class: usize,
    kind: ObjectKind,
}

#[derive(Clone)]
enum ObjectKind {
    /// A local, a place.
    Local(String),
    /// `row.item`, a place.
    RowItem(String),
    /// `object.friend`, a `val` property of the class before: a place.
    Friend(Box<Object>),
    /// `object.cur`, a `var` property of the class before: a place.
    Cur(Box<Object>),
    /// `object.me()`, a value.
    Me(Box<Object>),
    /// `same_i(object)`, a value.
    Same(Box<Object>),
    /// `mk_i(id)`, a value.
    Make(i64),
}

impl Object {
    fn is_place(&self) -> bool {
        matches!(
            self.kind,
            ObjectKind::Local(_)
                | ObjectKind::RowItem(_)
                | ObjectKind::Friend(_)
                | ObjectKind::Cur(_)
        )
    }

    /// Whether the expression reads a `var` property of class type, which a call may replace.
    fn reads_cur(&self) -> bool {
        match &self.kind {
            ObjectKind::Cur(_) => true,
            ObjectKind::Friend(inner) | ObjectKind::Me(inner) | ObjectKind::Same(inner) => {
                inner.reads_cur()
            }
            ObjectKind::Local(_) | ObjectKind::RowItem(_) | ObjectKind::Make(_) => false,
        }
    }

    /// The expression with classes.
    fn class_form(&self) -> String {
        match &self.kind {
            ObjectKind::Local(name) => name.clone(),
            ObjectKind::RowItem(row) => format!("{}.item", row),
            ObjectKind::Friend(inner) => format!("{}.friend", inner.class_form()),
            ObjectKind::Cur(inner) => format!("{}.cur", inner.class_form()),
            ObjectKind::Me(inner) => format!("{}.me()", inner.class_form()),
            ObjectKind::Same(inner) => format!("same_{}({})", self.class, inner.class_form()),
            ObjectKind::Make(id) => format!("mk_{}({})", self.class, id),
        }
    }

    /// The translation where the value is read in place.
    fn read(&self) -> String {
        match &self.kind {
            ObjectKind::Local(name) => name.clone(),
            ObjectKind::RowItem(row) => format!("{}.item", row),
            ObjectKind::Friend(inner) => format!("{}.friend", inner.read()),
            ObjectKind::Cur(inner) => format!("{}.cur", inner.read()),
            ObjectKind::Me(inner) => format!("C{}_me({})", self.class, inner.take()),
            ObjectKind::Same(inner) => format!("same_{}({})", self.class, inner.take()),
            ObjectKind::Make(id) => format!("mk_{}({})", self.class, id),
        }
    }

    /// The translation where the value is consumed: a place is cloned.
    fn take(&self) -> String {
        if self.is_place() {
            format!("{}.clone()", self.read())
        } else {
            self.read()
        }
    }
}

/// An expression of type `Int`.
#[derive(Clone)]
enum Int {
    Literal(i64),
    Accumulator,
    N(Object),
    Id(Object),
    NameLength(Object),
    ItemsSize(Object),
    Total(Object),
    Bump(Object, i64),
    Hop(Object),
    Take(Object),
    Peek(Object),
    Swap(Object, Object),
    Deep(Object),
    ReplaceCur(Object),
    /// A call of a local closure.
    Call(String),
    /// A call of the closure a `Button` holds.
    Click(String),
    Add(Box<Int>, Box<Int>),
}

impl Int {
    fn class_form(&self) -> String {
        match self {
            Int::Literal(value) => value.to_string(),
            Int::Accumulator => "acc".to_string(),
            Int::N(object) => format!("{}.n", object.class_form()),
            Int::Id(object) => format!("{}.id", object.class_form()),
            Int::NameLength(object) => format!("{}.name.length", object.class_form()),
            Int::ItemsSize(object) => format!("{}.items.size", object.class_form()),
            Int::Total(object) => format!("{}.total()", object.class_form()),
            Int::Bump(object, by) => format!("{}.bump({})", object.class_form(), by),
            Int::Hop(object) => format!("{}.hop()", object.class_form()),
            Int::Take(object) => format!("take_{}({})", object.class, object.class_form()),
            Int::Peek(object) => format!("peek_{}({})", object.class, object.class_form()),
            Int::Swap(object, other) => {
                format!("{}.swap({})", object.class_form(), other.class_form())
            }
            Int::Deep(object) => format!("{}.deep()", object.class_form()),
            Int::ReplaceCur(object) => format!("{}.replaceCur()", object.class_form()),
            Int::Call(name) => format!("{}()", name),
            Int::Click(name) => format!("{}.onClick()", name),
            Int::Add(left, right) => format!("({} + {})", left.class_form(), right.class_form()),
        }
    }

    fn translated(&self) -> String {
        match self {
            Int::Literal(value) => value.to_string(),
            Int::Accumulator => "acc".to_string(),
            Int::N(object) => format!("{}.n", object.read()),
            Int::Id(object) => format!("{}.id", object.read()),
            Int::NameLength(object) => format!("{}.name.length", object.read()),
            Int::ItemsSize(object) => format!("{}.items.size", object.read()),
            Int::Total(object) => format!("C{}_total({})", object.class, object.take()),
            Int::Bump(object, by) => format!("C{}_bump({}, {})", object.class, object.take(), by),
            Int::Hop(object) => format!("C{}_hop({})", object.class, object.take()),
            Int::Take(object) => format!("take_{}({})", object.class, object.take()),
            Int::Peek(object) => format!("peek_{}({})", object.class, object.read()),
            Int::Swap(object, other) => {
                format!(
                    "C{}_swap({}, {})",
                    object.class,
                    object.take(),
                    other.take()
                )
            }
            Int::Deep(object) => format!("C{}_deep({})", object.class, object.take()),
            Int::ReplaceCur(object) => format!("C{}_replaceCur({})", object.class, object.take()),
            Int::Call(name) => format!("{}()", name),
            Int::Click(name) => format!("{}.onClick()", name),
            Int::Add(left, right) => format!("({} + {})", left.translated(), right.translated()),
        }
    }
}

enum Statement {
    Val(String, Object),
    Var(String, Object),
    Assign(String, Object),
    Print(Int),
    Accumulate(Int),
    SetN(Object, Int),
    AddN(Object, Int),
    SetName(Object, i64),
    Rename(Object, i64),
    Push(Object, Int),
    ItemsAdd(Object, i64),
    SumItems(Object),
    Link(Object, Object),
    SetNext(Object, Option<Object>),
    Unlink(Object),
    SetCur(Object, Object),
    Poke(Object),
    ListNew(String, usize),
    ListAdd(String, Object),
    ListFirst(String, usize, String),
    ListSum(String),
    ListDrop(String),
    Row(String, Object, i64),
    Closure(String, Int),
    Later(String, Object),
    Button(String, Int),
    If(Int, Vec<Statement>, Vec<Statement>),
    Loop(usize, Vec<Statement>),
}

/// What is in scope where a statement is generated.
#[derive(Clone, Default)]
struct Scope {
    vals: Vec<(String, usize)>,
    vars: Vec<(String, usize)>,
    lists: Vec<(String, usize)>,
    rows: Vec<(String, usize)>,
    closures: Vec<String>,
    buttons: Vec<String>,
}

struct Generator {
    rng: Rng,
    names: usize,
}

impl Generator {
    fn name(&mut self, prefix: &str) -> String {
        self.names += 1;
        format!("{}{}", prefix, self.names)
    }

    /// An expression of class `class`. In a closure, only `val` locals are named: a captured
    /// `var` is another rule's business.
    fn object(&mut self, scope: &Scope, class: usize, depth: usize, closure: bool) -> Object {
        let mut locals: Vec<ObjectKind> = scope
            .vals
            .iter()
            .filter(|(_, of)| *of == class)
            .map(|(name, _)| ObjectKind::Local(name.clone()))
            .collect();
        if !closure {
            locals.extend(
                scope
                    .vars
                    .iter()
                    .filter(|(_, of)| *of == class)
                    .map(|(name, _)| ObjectKind::Local(name.clone())),
            );
            locals.extend(
                scope
                    .rows
                    .iter()
                    .filter(|(_, of)| *of == class)
                    .map(|(name, _)| ObjectKind::RowItem(name.clone())),
            );
        }
        let roll = self.rng.below(100);
        let kind = if !locals.is_empty() && (roll < 55 || depth == 0) {
            locals[self.rng.below(locals.len())].clone()
        } else if depth > 0 && class + 1 < CLASSES && roll < 75 {
            let inner = Box::new(self.object(scope, class + 1, depth - 1, closure));
            if self.rng.chance(50) {
                ObjectKind::Friend(inner)
            } else {
                ObjectKind::Cur(inner)
            }
        } else if depth > 0 && roll < 88 {
            let inner = Box::new(self.object(scope, class, depth - 1, closure));
            if self.rng.chance(50) {
                ObjectKind::Me(inner)
            } else {
                ObjectKind::Same(inner)
            }
        } else {
            ObjectKind::Make(self.rng.small())
        };
        Object { class, kind }
    }

    fn any_object(&mut self, scope: &Scope, depth: usize, closure: bool) -> Object {
        let class = self.rng.below(CLASSES);
        self.object(scope, class, depth, closure)
    }

    /// An `Int` that reads and changes nothing a later operand could depend on.
    fn pure_int(&mut self, scope: &Scope, closure: bool) -> Int {
        match self.rng.below(6) {
            0 => Int::Literal(self.rng.small()),
            1 if !closure => Int::Accumulator,
            2 => Int::N(self.any_object(scope, 1, closure)),
            3 => Int::Id(self.any_object(scope, 1, closure)),
            4 => Int::NameLength(self.any_object(scope, 1, closure)),
            _ => Int::ItemsSize(self.any_object(scope, 1, closure)),
        }
    }

    fn int(&mut self, scope: &Scope, depth: usize, closure: bool) -> Int {
        match self.rng.below(16) {
            0..=3 => self.pure_int(scope, closure),
            4 => Int::Total(self.any_object(scope, 2, closure)),
            5 | 6 => Int::Bump(self.any_object(scope, 2, closure), self.rng.small()),
            7 => Int::Hop(self.any_object(scope, 2, closure)),
            8 => Int::Take(self.any_object(scope, 2, closure)),
            9 => Int::Peek(self.any_object(scope, 2, closure)),
            10 => {
                let class = 1 + self.rng.below(CLASSES - 1);
                let object = self.object(scope, class, 1, closure);
                let other = self.object(scope, class - 1, 1, closure);
                Int::Swap(object, other)
            }
            11 => {
                let class = 1 + self.rng.below(CLASSES - 1);
                Int::Deep(self.object(scope, class, 2, closure))
            }
            12 => {
                let class = 1 + self.rng.below(CLASSES - 1);
                Int::ReplaceCur(self.object(scope, class, 2, closure))
            }
            13 if !closure && !scope.closures.is_empty() => {
                Int::Call(scope.closures[self.rng.below(scope.closures.len())].clone())
            }
            14 if !closure && !scope.buttons.is_empty() => {
                Int::Click(scope.buttons[self.rng.below(scope.buttons.len())].clone())
            }
            _ if depth > 0 => Int::Add(
                Box::new(self.int(scope, depth - 1, closure)),
                Box::new(self.int(scope, depth - 1, closure)),
            ),
            _ => self.pure_int(scope, closure),
        }
    }

    /// The target of a write: its value is evaluated after it in one form and before it in
    /// the other only when both read a `var` property a call replaces, which a pure value
    /// never does.
    fn target(&mut self, scope: &Scope) -> Object {
        self.any_object(scope, 2, false)
    }

    fn statement(&mut self, scope: &mut Scope, depth: usize) -> Statement {
        loop {
            let statement = match self.rng.below(34) {
                0..=2 => {
                    let object = self.any_object(scope, 2, false);
                    let name = self.name("v");
                    scope.vals.push((name.clone(), object.class));
                    Statement::Val(name, object)
                }
                3 => {
                    let object = self.any_object(scope, 2, false);
                    let name = self.name("m");
                    scope.vars.push((name.clone(), object.class));
                    Statement::Var(name, object)
                }
                4 if !scope.vars.is_empty() => {
                    let (name, class) = scope.vars[self.rng.below(scope.vars.len())].clone();
                    Statement::Assign(name, self.object(scope, class, 2, false))
                }
                5..=7 => Statement::Print(self.int(scope, 2, false)),
                8 => Statement::Accumulate(self.int(scope, 2, false)),
                9 => Statement::SetN(self.target(scope), self.pure_int(scope, false)),
                10 => Statement::AddN(self.target(scope), self.pure_int(scope, false)),
                11 => Statement::SetName(self.target(scope), self.rng.small()),
                12 => Statement::Rename(self.target(scope), self.rng.small()),
                13 => Statement::Push(self.target(scope), self.pure_int(scope, false)),
                14 => Statement::ItemsAdd(self.target(scope), self.rng.small()),
                15 => {
                    let object = self.any_object(scope, 1, false);
                    if !object.is_place() {
                        continue;
                    }
                    Statement::SumItems(object)
                }
                16 => {
                    let object = self.target(scope);
                    let other = self.object(scope, (object.class + 1) % CLASSES, 1, false);
                    Statement::Link(object, other)
                }
                17 => {
                    let object = self.target(scope);
                    let other = self
                        .rng
                        .chance(70)
                        .then(|| self.object(scope, (object.class + 1) % CLASSES, 1, false));
                    Statement::SetNext(object, other)
                }
                18 => Statement::Unlink(self.target(scope)),
                19 => {
                    let class = 1 + self.rng.below(CLASSES - 1);
                    let object = self.object(scope, class, 2, false);
                    let other = self.object(scope, class - 1, 1, false);
                    // The new value is read before the write in both forms when it does not
                    // read the property being written.
                    if other.reads_cur() {
                        continue;
                    }
                    Statement::SetCur(object, other)
                }
                20 => Statement::Poke(self.any_object(scope, 2, false)),
                21 => {
                    let name = self.name("xs");
                    let class = self.rng.below(CLASSES);
                    scope.lists.push((name.clone(), class));
                    Statement::ListNew(name, class)
                }
                22 | 23 if !scope.lists.is_empty() => {
                    let (name, class) = scope.lists[self.rng.below(scope.lists.len())].clone();
                    Statement::ListAdd(name, self.object(scope, class, 2, false))
                }
                24 if !scope.lists.is_empty() => {
                    let (name, class) = scope.lists[self.rng.below(scope.lists.len())].clone();
                    Statement::ListFirst(name, class, self.name("e"))
                }
                25 if !scope.lists.is_empty() => {
                    Statement::ListSum(scope.lists[self.rng.below(scope.lists.len())].0.clone())
                }
                26 if !scope.lists.is_empty() => {
                    Statement::ListDrop(scope.lists[self.rng.below(scope.lists.len())].0.clone())
                }
                27 => {
                    let object = self.any_object(scope, 2, false);
                    let name = self.name("r");
                    scope.rows.push((name.clone(), object.class));
                    Statement::Row(name, object, self.rng.small())
                }
                28 => {
                    let body = self.int(scope, 2, true);
                    let name = self.name("f");
                    scope.closures.push(name.clone());
                    Statement::Closure(name, body)
                }
                29 => {
                    let object = self.any_object(scope, 2, false);
                    let name = self.name("g");
                    scope.closures.push(name.clone());
                    Statement::Later(name, object)
                }
                30 => {
                    let body = self.int(scope, 2, true);
                    let name = self.name("b");
                    scope.buttons.push(name.clone());
                    Statement::Button(name, body)
                }
                31 if depth > 0 => {
                    let condition = self.pure_int(scope, false);
                    let then = self.block(&mut scope.clone(), depth - 1, 4);
                    let otherwise = self.block(&mut scope.clone(), depth - 1, 3);
                    Statement::If(condition, then, otherwise)
                }
                32 if depth > 0 => {
                    let count = 1 + self.rng.below(3);
                    Statement::Loop(count, self.block(&mut scope.clone(), depth - 1, 4))
                }
                _ => continue,
            };
            return statement;
        }
    }

    fn block(&mut self, scope: &mut Scope, depth: usize, most: usize) -> Vec<Statement> {
        let count = 1 + self.rng.below(most);
        (0..count).map(|_| self.statement(scope, depth)).collect()
    }
}

/// Which form of a program is written.
#[derive(Clone, Copy, PartialEq)]
enum Form {
    Classes,
    Translated,
}

struct Writer {
    form: Form,
    text: String,
    indent: usize,
    temporaries: usize,
}

impl Writer {
    fn line(&mut self, line: &str) {
        for _ in 0..self.indent {
            self.text.push_str("    ");
        }
        self.text.push_str(line);
        self.text.push('\n');
    }

    fn classes(&self) -> bool {
        self.form == Form::Classes
    }

    /// A second reference to `object`, through which the translation writes: its name.
    fn second(&mut self, object: &Object) -> String {
        self.temporaries += 1;
        let name = format!("w{}", self.temporaries);
        self.line(&format!("val {} = {}", name, object.take()));
        name
    }

    fn int(&self, value: &Int) -> String {
        if self.classes() {
            value.class_form()
        } else {
            value.translated()
        }
    }

    fn consumed(&self, object: &Object) -> String {
        if self.classes() {
            object.class_form()
        } else {
            object.take()
        }
    }

    fn read(&self, object: &Object) -> String {
        if self.classes() {
            object.class_form()
        } else {
            object.read()
        }
    }

    fn class_type(&self, class: usize) -> String {
        if self.classes() {
            format!("C{}", class)
        } else {
            format!("Rc<C{}_>", class)
        }
    }

    fn block(&mut self, statements: &[Statement]) {
        self.indent += 1;
        for statement in statements {
            self.statement(statement);
        }
        self.indent -= 1;
    }

    /// A write of `member` of `object`: through the object with classes, through a second
    /// reference in the translation.
    fn write(&mut self, object: &Object, rest: &str) {
        if self.classes() {
            self.line(&format!("{}.{}", object.class_form(), rest));
        } else {
            let second = self.second(object);
            self.line(&format!("{}.{}", second, rest));
        }
    }

    fn member(&mut self, object: &Object, name: &str, arguments: &str) {
        if self.classes() {
            self.line(&format!("{}.{}({})", object.class_form(), name, arguments));
        } else {
            let separator = if arguments.is_empty() { "" } else { ", " };
            self.line(&format!(
                "C{}_{}({}{}{})",
                object.class,
                name,
                object.take(),
                separator,
                arguments
            ));
        }
    }

    fn statement(&mut self, statement: &Statement) {
        match statement {
            Statement::Val(name, object) => {
                self.line(&format!("val {} = {}", name, self.consumed(object)))
            }
            Statement::Var(name, object) => {
                self.line(&format!("var {} = {}", name, self.consumed(object)))
            }
            Statement::Assign(name, object) => {
                self.line(&format!("{} = {}", name, self.consumed(object)))
            }
            Statement::Print(value) => self.line(&format!("println({})", self.int(value))),
            Statement::Accumulate(value) => self.line(&format!("acc += {}", self.int(value))),
            Statement::SetN(object, value) => {
                let value = self.int(value);
                self.write(object, &format!("n = {}", value))
            }
            Statement::AddN(object, value) => {
                let value = self.int(value);
                self.write(object, &format!("n += {}", value))
            }
            Statement::SetName(object, label) => {
                self.write(object, &format!("name = label({})", label))
            }
            Statement::Rename(object, label) => self.member(object, "rename", &label.to_string()),
            Statement::Push(object, value) => {
                let value = self.int(value);
                self.member(object, "push", &value)
            }
            Statement::ItemsAdd(object, value) => {
                self.write(object, &format!("items.add({})", value))
            }
            Statement::SumItems(object) => {
                self.line(&format!("for (x in {}.items) {{", self.read(object)));
                self.indent += 1;
                self.line("acc += x");
                self.indent -= 1;
                self.line("}");
            }
            Statement::Link(object, other) => {
                let other = self.consumed(other);
                self.member(object, "link", &other)
            }
            Statement::SetNext(object, other) => {
                let value = match other {
                    Some(other) => self.consumed(other),
                    None => "null".to_string(),
                };
                self.write(object, &format!("next = {}", value))
            }
            Statement::Unlink(object) => self.member(object, "unlink", ""),
            Statement::SetCur(object, other) => {
                let other = self.consumed(other);
                self.write(object, &format!("cur = {}", other))
            }
            Statement::Poke(object) => {
                self.line(&format!("poke_{}({})", object.class, self.read(object)))
            }
            Statement::ListNew(name, class) => self.line(&format!(
                "var {}: List<{}> = listOf()",
                name,
                self.class_type(*class)
            )),
            Statement::ListAdd(name, object) => {
                self.line(&format!("{}.add({})", name, self.consumed(object)))
            }
            Statement::ListFirst(name, class, element) => {
                self.line(&format!("if ({}.size > 0) {{", name));
                self.indent += 1;
                if self.classes() {
                    self.line(&format!("println({}[0].total())", name));
                    self.line(&format!("{}[0].n += 1", name));
                    self.line(&format!("val {} = {}[0]", element, name));
                    self.line(&format!("println({}.bump(2))", element));
                } else {
                    self.line(&format!("println(C{}_total({}[0].clone()))", class, name));
                    self.temporaries += 1;
                    let second = format!("w{}", self.temporaries);
                    self.line(&format!("val {} = {}[0].clone()", second, name));
                    self.line(&format!("{}.n += 1", second));
                    self.line(&format!("val {} = {}[0].clone()", element, name));
                    self.line(&format!("println(C{}_bump({}.clone(), 2))", class, element));
                }
                self.indent -= 1;
                self.line("}");
            }
            Statement::ListSum(name) => {
                self.line(&format!("for (x in {}) {{", name));
                self.indent += 1;
                self.line("acc += x.n + x.id");
                self.indent -= 1;
                self.line("}");
            }
            Statement::ListDrop(name) => {
                self.line(&format!("if ({}.size > 1) {{", name));
                self.indent += 1;
                self.line(&format!("{}.removeAt(0)", name));
                self.indent -= 1;
                self.line("}");
            }
            Statement::Row(name, object, k) => self.line(&format!(
                "val {} = Row_{}({}, {})",
                name,
                object.class,
                self.consumed(object),
                k
            )),
            Statement::Closure(name, body) => {
                self.line(&format!("val {} = {{ {} }}", name, self.int(body)))
            }
            Statement::Later(name, object) => {
                if self.classes() {
                    self.line(&format!("val {} = {}.later()", name, object.class_form()));
                } else {
                    self.line(&format!(
                        "val {} = C{}_later({})",
                        name,
                        object.class,
                        object.take()
                    ));
                }
            }
            Statement::Button(name, body) => {
                self.line(&format!("val {} = Button({{ {} }})", name, self.int(body)))
            }
            Statement::If(condition, then, otherwise) => {
                self.line(&format!("if (({}) % 2 == 0) {{", self.int(condition)));
                self.block(then);
                self.line("} else {");
                self.block(otherwise);
                self.line("}");
            }
            Statement::Loop(count, body) => {
                self.line(&format!("for (round in 1..{}) {{", count));
                self.block(body);
                self.line("}");
            }
        }
    }
}

/// The declarations every program starts with, in the form `form`.
fn declarations(form: Form) -> String {
    let mut text = String::from("import /prism/collections/list_of\nimport /prism/core\n\n");
    text.push_str(
        "fun label(k: Int): String = when (k % 3) {\n    0 -> \"a\"\n    1 -> \"bb\"\n    else -> \"ccc\"\n}\n\nstruct Button {\n    val onClick: () -> Int\n}\n\n",
    );
    for class in 0..CLASSES {
        let next = (class + 1) % CLASSES;
        let before = class.checked_sub(1);
        match form {
            Form::Classes => {
                let friend = before.map_or(String::new(), |b| format!(", val friend: C{}", b));
                writeln!(
                    text,
                    "class C{}(val id: Int, var name: String{}) {{",
                    class, friend
                )
                .unwrap();
                text.push_str("    var n: Int = 0\n    var items: List<Int> = listOf()\n");
                writeln!(text, "    var next: C{}? = null", next).unwrap();
                if let Some(b) = before {
                    writeln!(text, "    var cur: C{} = friend", b).unwrap();
                }
                text.push_str(
                    "\n    fun bump(by: Int): Int {\n        n += by\n        return n\n    }\n\n",
                );
                let with_friend = if before.is_some() { " + friend.n" } else { "" };
                writeln!(
                    text,
                    "    fun total(): Int = id + n + name.length + items.size{}\n",
                    with_friend
                )
                .unwrap();
                writeln!(
                    text,
                    "    fun link(other: C{}) {{\n        next = other\n    }}\n",
                    next
                )
                .unwrap();
                text.push_str("    fun unlink() {\n        next = null\n    }\n\n");
                text.push_str("    fun hop(): Int = next?.n ?: -1\n\n");
                text.push_str("    fun rename(k: Int) {\n        name = label(k)\n    }\n\n");
                text.push_str("    fun push(x: Int) {\n        items.add(x)\n    }\n\n");
                writeln!(text, "    fun me(): C{} = this\n", class).unwrap();
                text.push_str("    fun later(): () -> Int = {\n        n += 1\n        n\n    }\n");
                if let Some(b) = before {
                    writeln!(
                        text,
                        "\n    fun swap(c: C{}): Int {{\n        cur = c\n        return cur.n\n    }}\n",
                        b
                    )
                    .unwrap();
                    text.push_str("    fun deep(): Int = cur.n + friend.id\n\n");
                    writeln!(
                        text,
                        "    fun replaceCur(): Int {{\n        val old = cur.id\n        cur = mk_{}(old + 100)\n        return old\n    }}",
                        b
                    )
                    .unwrap();
                }
                text.push_str("}\n\n");
                match before {
                    Some(b) => writeln!(
                        text,
                        "fun mk_{0}(id: Int): C{0} = C{0}(id, label(id), mk_{1}(id + 1))\n",
                        class, b
                    )
                    .unwrap(),
                    None => writeln!(
                        text,
                        "fun mk_{0}(id: Int): C{0} = C{0}(id, label(id))\n",
                        class
                    )
                    .unwrap(),
                }
                writeln!(text, "fun take_{0}(c: C{0}): Int = c.total()\n", class).unwrap();
                writeln!(text, "fun peek_{0}(c: &C{0}): Int = c.n + c.id\n", class).unwrap();
                writeln!(text, "fun poke_{0}(c: &C{0}) {{\n    c.n += 1\n}}\n", class).unwrap();
                writeln!(text, "fun same_{0}(c: C{0}): C{0} = c\n", class).unwrap();
                writeln!(
                    text,
                    "struct Row_{0} {{\n    val item: C{0}\n    val k: Int\n}}\n",
                    class
                )
                .unwrap();
            }
            Form::Translated => {
                writeln!(text, "struct C{}_ {{", class).unwrap();
                text.push_str("    val id: Int\n    var n: Int\n    var name: String\n    var items: List<Int>\n");
                writeln!(text, "    var next: Rc<C{}_>?", next).unwrap();
                if let Some(b) = before {
                    writeln!(text, "    val friend: Rc<C{0}_>\n    var cur: Rc<C{0}_>", b).unwrap();
                }
                text.push_str("}\n\n");
                let this = format!("self: Rc<C{}_>", class);
                writeln!(
                    text,
                    "fun C{}_bump({}, by: Int): Int {{\n    val w = self.clone()\n    w.n += by\n    return self.n\n}}\n",
                    class, this
                )
                .unwrap();
                let with_friend = if before.is_some() {
                    " + self.friend.n"
                } else {
                    ""
                };
                writeln!(
                    text,
                    "fun C{}_total({}): Int = self.id + self.n + self.name.length + self.items.size{}\n",
                    class, this, with_friend
                )
                .unwrap();
                writeln!(
                    text,
                    "fun C{}_link({}, other: Rc<C{}_>) {{\n    val w = self.clone()\n    w.next = other\n}}\n",
                    class, this, next
                )
                .unwrap();
                writeln!(
                    text,
                    "fun C{}_unlink({}) {{\n    val w = self.clone()\n    w.next = null\n}}\n",
                    class, this
                )
                .unwrap();
                writeln!(
                    text,
                    "fun C{}_hop({}): Int = self.next?.n ?: -1\n",
                    class, this
                )
                .unwrap();
                writeln!(
                    text,
                    "fun C{}_rename({}, k: Int) {{\n    val w = self.clone()\n    w.name = label(k)\n}}\n",
                    class, this
                )
                .unwrap();
                writeln!(
                    text,
                    "fun C{}_push({}, x: Int) {{\n    val w = self.clone()\n    w.items.add(x)\n}}\n",
                    class, this
                )
                .unwrap();
                writeln!(text, "fun C{0}_me({1}): Rc<C{0}_> = self\n", class, this).unwrap();
                writeln!(
                    text,
                    "fun C{}_later({}): () -> Int = {{\n    val w = self.clone()\n    w.n += 1\n    self.n\n}}\n",
                    class, this
                )
                .unwrap();
                match before {
                    Some(b) => {
                        writeln!(
                            text,
                            "fun C{}_swap({}, c: Rc<C{}_>): Int {{\n    val w = self.clone()\n    w.cur = c\n    return self.cur.n\n}}\n",
                            class, this, b
                        )
                        .unwrap();
                        writeln!(
                            text,
                            "fun C{}_deep({}): Int = self.cur.n + self.friend.id\n",
                            class, this
                        )
                        .unwrap();
                        writeln!(
                            text,
                            "fun C{}_replaceCur({}): Int {{\n    val old = self.cur.id\n    val w = self.clone()\n    w.cur = mk_{}(old + 100)\n    return old\n}}\n",
                            class, this, b
                        )
                        .unwrap();
                        writeln!(
                            text,
                            "fun C{0}_new(id: Int, name: String, friend: Rc<C{1}_>): Rc<C{0}_> = Rc(C{0}_(id, 0, name, listOf(), null, friend.clone(), friend))\n",
                            class, b
                        )
                        .unwrap();
                        writeln!(
                            text,
                            "fun mk_{0}(id: Int): Rc<C{0}_> = C{0}_new(id, label(id), mk_{1}(id + 1))\n",
                            class, b
                        )
                        .unwrap();
                    }
                    None => {
                        writeln!(
                            text,
                            "fun C{0}_new(id: Int, name: String): Rc<C{0}_> = Rc(C{0}_(id, 0, name, listOf(), null))\n",
                            class
                        )
                        .unwrap();
                        writeln!(
                            text,
                            "fun mk_{0}(id: Int): Rc<C{0}_> = C{0}_new(id, label(id))\n",
                            class
                        )
                        .unwrap();
                    }
                }
                writeln!(
                    text,
                    "fun take_{0}(c: Rc<C{0}_>): Int = C{0}_total(c.clone())\n",
                    class
                )
                .unwrap();
                writeln!(
                    text,
                    "fun peek_{0}(c: &Rc<C{0}_>): Int = c.n + c.id\n",
                    class
                )
                .unwrap();
                writeln!(
                    text,
                    "fun poke_{0}(c: &Rc<C{0}_>) {{\n    val w = c.clone()\n    w.n += 1\n}}\n",
                    class
                )
                .unwrap();
                writeln!(text, "fun same_{0}(c: Rc<C{0}_>): Rc<C{0}_> = c\n", class).unwrap();
                writeln!(
                    text,
                    "struct Row_{0} {{\n    val item: Rc<C{0}_>\n    val k: Int\n}}\n",
                    class
                )
                .unwrap();
            }
        }
    }
    text
}

/// The two forms of the program of `seed`.
fn program(seed: u64) -> (String, String) {
    let mut generator = Generator {
        rng: Rng::new(seed),
        names: 0,
    };
    let mut scope = Scope::default();
    // Every program starts with an object of each class.
    let mut statements = Vec::new();
    for class in 0..CLASSES {
        let name = generator.name("v");
        scope.vals.push((name.clone(), class));
        statements.push(Statement::Val(
            name,
            Object {
                class,
                kind: ObjectKind::Make(class as i64 + 1),
            },
        ));
    }
    let count = 8 + generator.rng.below(18);
    for _ in 0..count {
        statements.push(generator.statement(&mut scope, 2));
    }
    let write = |form: Form| {
        let mut writer = Writer {
            form,
            text: declarations(form),
            indent: 0,
            temporaries: 0,
        };
        writer.line("fun main() {");
        writer.indent += 1;
        writer.line("var acc = 0");
        writer.indent -= 1;
        writer.block(&statements);
        writer.indent += 1;
        writer.line("println(acc)");
        writer.indent -= 1;
        writer.line("}");
        writer.text
    };
    (write(Form::Classes), write(Form::Translated))
}

fn unique_temp_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "prism_class_programs_{}_{}_{}",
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

fn run(directory: &Path, cache: &Path, source: &str) -> Outcome {
    fs::create_dir_all(directory).unwrap();
    fs::write(directory.join("main.prism"), source).unwrap();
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

/// Runs both forms of the program of `seed` and says how they differ, if they do.
fn check_seed(seed: u64, root: &Path, cache: &Path) -> Result<(), String> {
    let (classes, translated) = program(seed);
    let directory = root.join(format!("seed-{}", seed));
    let with_classes = run(&directory.join("classes"), cache, &classes);
    let with_shares = run(&directory.join("translated"), cache, &translated);
    let describe = |what: &str| {
        format!(
            "seed {}: {}\n  with classes: status {:?}\n{}\n  translated: status {:?}\n{}\n  both programs are under {}",
            seed,
            what,
            with_classes.status,
            indent(&with_classes.stderr),
            with_shares.status,
            indent(&with_shares.stderr),
            directory.display()
        )
    };
    // Both forms are accepted, run to the end and release what they allocate, or leak the
    // same cycles: 0, or 102 from the allocation check.
    let ended = |outcome: &Outcome| matches!(outcome.status, Some(0) | Some(102));
    if !ended(&with_classes) || !ended(&with_shares) {
        return Err(describe("a form did not run to its end"));
    }
    if with_classes.status != with_shares.status {
        return Err(describe("the two forms end with different statuses"));
    }
    if with_classes.stdout != with_shares.stdout {
        return Err(describe("the two forms print different lines"));
    }
    // A leak is a cycle the program made, never an invalid or a double release.
    for outcome in [&with_classes, &with_shares] {
        if outcome.stderr.contains("invalid") || outcome.stderr.contains("panic") {
            return Err(describe("a form reports an error"));
        }
    }
    let _ = fs::remove_dir_all(&directory);
    Ok(())
}

fn indent(text: &str) -> String {
    text.lines()
        .take(12)
        .map(|line| format!("    {}", line))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Checks `seeds` on every core, stopping at `deadline` when there is one, and gives the
/// number of seeds checked and the failures.
fn check_seeds(seeds: Vec<u64>, deadline: Option<Instant>) -> (usize, Vec<String>) {
    let root = unique_temp_dir("run");
    let queue = Arc::new(Mutex::new(seeds.into_iter()));
    let failures = Arc::new(Mutex::new(Vec::new()));
    let checked = Arc::new(AtomicU64::new(0));
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let handles: Vec<_> = (0..workers)
        .map(|worker| {
            let (queue, failures, checked) = (
                Arc::clone(&queue),
                Arc::clone(&failures),
                Arc::clone(&checked),
            );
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
                    if let Err(failure) = check_seed(seed, &root, &cache) {
                        failures.lock().unwrap().push(failure);
                    }
                    checked.fetch_add(1, Ordering::Relaxed);
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    let failures = std::mem::take(&mut *failures.lock().unwrap());
    if failures.is_empty() {
        let _ = fs::remove_dir_all(&root);
    }
    (checked.load(Ordering::Relaxed) as usize, failures)
}

/// classes: the soundness of mixing classes with structs, references and `Rc` (D8). Each
/// program behaves as its translation into the language without classes does.
#[test]
fn class_programs_behave_as_their_translations() {
    let (seeds, deadline): (Vec<u64>, Option<Instant>) = match std::env::var("PRISM_FUZZ_SECONDS")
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
            println!("class programs: seeds from {} for {} s", first, seconds);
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
    };
    let (checked, failures) = check_seeds(seeds, deadline);
    println!("class programs: {} programs checked", checked);
    assert!(
        failures.is_empty(),
        "{} of {} programs differ from their translation:\n{}",
        failures.len(),
        checked,
        failures.join("\n")
    );
}

/// One seed, for reproducing a failure: `PRISM_FUZZ_ONE=<seed>` prints both forms.
#[test]
fn one_class_program() {
    let Some(seed) = std::env::var("PRISM_FUZZ_ONE")
        .ok()
        .and_then(|seed| seed.parse::<u64>().ok())
    else {
        return;
    };
    let (classes, translated) = program(seed);
    println!(
        "--- with classes\n{}\n--- translated\n{}",
        classes, translated
    );
    let root = unique_temp_dir("one");
    check_seed(seed, &root, &root.join("cache")).unwrap();
}
