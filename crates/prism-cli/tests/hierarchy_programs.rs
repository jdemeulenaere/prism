//! The differential generator of `interfaces-and-inheritance` (task 7.4, "What a reviewer
//! should attack" in its design): each generated program is written twice, with classes,
//! interfaces, overrides, `super` calls, default methods, tests and casts, and as its
//! translation into the language without dispatch, and the two must behave alike.
//!
//! **The programs.** Up to four interfaces, each extending earlier ones, declaring members with
//! and without default bodies and overriding inherited defaults; up to five classes in
//! hierarchies of up to four levels, `open`, `abstract` or final, each implementing some
//! interfaces, introducing open, final and abstract members, overriding inherited ones (`final
//! override` among them) with bodies that call other members and `super.m()`, `super<C>.m()`
//! or `super<I>.m()`, overriding `toString`, `equals` and `hashCode`, holding an `Int` and
//! sometimes a `String`, and running an `init` block that makes a dispatched call while the
//! object is being constructed (reading the subclass's properties early, which gives zero).
//! The declarations are split over one to three files, each type in a file that imports its
//! supertypes' files, so that a subclass's superclass is often another unit's. `main`
//! constructs each concrete class and calls members through the class, through each ancestor
//! class and interface, through `Any` after `is` tests that narrow, `as` and `as?` casts, and
//! over lists of a common supertype; it prints the objects whose text is overridden and
//! compares objects with `==` through `Any` and through a common superclass.
//!
//! `main` also makes object expressions (D18): in `main`, returned by a function, in a member of
//! a class whose receiver they capture, and in a loop, implementing a program interface,
//! capturing a number, an object of a program class and an earlier object expression's object,
//! and calling their own members; and lambdas converted to a `fun interface` `F`, written
//! `F { ... }`, where an `F` is expected and as `F(f)`.
//!
//! **The translation.** One final class `Obj` holds a tag (the concrete class) and every
//! property of every class as a `var`, zero until written. Each body that a declaration
//! gives is a function `b_<T>_m<k>(o, x)`, each member a dispatcher `d_m<k>(o, x)` that tests
//! the tag and calls the body the generator resolved for that class, a `super` call the body
//! the generator resolved for the supertype, and each constructor a function that writes the
//! properties and runs the `init` blocks level by level from the root, as Kotlin's order
//! says. Tests and casts are the constants the generator computes. An object expression is a
//! named final class `T<j>` whose constructor is given what the expression captures, and a
//! lambda converted to `F` is a function value.
//!
//! Both forms must be accepted, and `prism run --check-allocations` must give them the same
//! exit status and output: no use after a release, no leak, and the same function reached by
//! every call. A fixed set of seeds runs in the suite; `PRISM_FUZZ_SECONDS=<n>` runs new seeds
//! for `n` seconds from `PRISM_FUZZ_SEED`, `PRISM_FUZZ_PROGRAMS=<n>` changes the fixed set's
//! size, and `PRISM_FUZZ_ONE_HIERARCHY=<seed>` prints and runs one seed. A failure names its
//! seed and leaves both programs under the test's temporary directory.

use std::collections::{BTreeMap, BTreeSet};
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

/// Whether the member keyed `key` is a property `val m<k>: Int`, read without arguments, rather
/// than a function `m<k>(x: Int): Int`: one key in four.
fn is_property(key: usize) -> bool {
    key % 4 == 3
}

/// What follows `m<k>` in a call with `argument`: `(argument)`, or nothing for a property.
fn call_suffix(key: usize, argument: &str) -> String {
    if is_property(key) {
        String::new()
    } else {
        format!("({})", argument)
    }
}

/// A class or an interface of a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Owner {
    Interface(usize),
    Class(usize),
}

impl Owner {
    fn name(self) -> String {
        match self {
            Owner::Interface(index) => format!("I{}", index),
            Owner::Class(index) => format!("C{}", index),
        }
    }
}

/// Whose implementation a `super` call reaches.
#[derive(Debug, Clone)]
enum SuperTarget {
    /// `super.m(...)`: the superclass's.
    Plain,
    /// `super<T>.m(...)`, naming a direct supertype.
    Named(Owner),
}

/// An `Int` expression of a member's body.
#[derive(Debug, Clone)]
enum Expr {
    /// The parameter `x`.
    Parameter,
    Constant(i64),
    /// The property `p<i>` of the class `C<i>`, the body's class or an ancestor.
    Property(usize),
    /// `m<k>(argument)` on `this`, dispatched.
    Call(usize, Box<Expr>),
    /// `super.m<k>(argument)`: the body of `owner`, resolved by the generator.
    Super {
        target: SuperTarget,
        key: usize,
        owner: Owner,
        argument: Box<Expr>,
    },
    Add(Box<Expr>, Box<Expr>),
    Twice(Box<Expr>),
}

impl Expr {
    fn class_form(&self) -> String {
        match self {
            Expr::Parameter => "x".to_string(),
            Expr::Constant(value) => value.to_string(),
            Expr::Property(class) => format!("p{}", class),
            Expr::Call(key, argument) => {
                format!("m{}{}", key, call_suffix(*key, &argument.class_form()))
            }
            Expr::Super {
                target,
                key,
                argument,
                ..
            } => match target {
                SuperTarget::Plain => format!(
                    "super.m{}{}",
                    key,
                    call_suffix(*key, &argument.class_form())
                ),
                SuperTarget::Named(owner) => format!(
                    "super<{}>.m{}{}",
                    owner.name(),
                    key,
                    call_suffix(*key, &argument.class_form())
                ),
            },
            Expr::Add(a, b) => format!("{} + {}", a.class_form(), b.class_form()),
            Expr::Twice(a) => format!("({}) * 2", a.class_form()),
        }
    }

    fn translated(&self) -> String {
        match self {
            Expr::Parameter => "x".to_string(),
            Expr::Constant(value) => value.to_string(),
            Expr::Property(class) => format!("o.p{}", class),
            Expr::Call(key, argument) => format!("d_m{}(o, {})", key, argument.translated()),
            Expr::Super {
                key,
                owner,
                argument,
                ..
            } => format!("b_{}_m{}(o, {})", owner.name(), key, argument.translated()),
            Expr::Add(a, b) => format!("{} + {}", a.translated(), b.translated()),
            Expr::Twice(a) => format!("({}) * 2", a.translated()),
        }
    }
}

/// How a class declares a member.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Modifier {
    /// `public open fun`.
    Open,
    /// `public fun`, final.
    Final,
    /// `public abstract fun`.
    Abstract,
    /// `override fun`, open in an open or abstract class.
    Override,
    /// `final override fun`.
    FinalOverride,
}

#[derive(Debug, Clone)]
struct Member {
    key: usize,
    modifier: Modifier,
    /// `None` for an abstract member and a stored property.
    body: Option<Expr>,
    /// For a stored property of a class, `val m<k>: Int = a + <stored>`.
    stored: Option<i64>,
    /// Whether it is `protected`: a function a class introduces, called only in the bodies of
    /// its class and subclasses.
    protected: bool,
}

impl Member {
    fn has_body(&self) -> bool {
        self.body.is_some() || self.stored.is_some()
    }

    /// Whether a subclass may override it.
    fn is_open(&self, class_is_open: bool) -> bool {
        match self.modifier {
            Modifier::Open | Modifier::Abstract => true,
            Modifier::Override => class_is_open,
            Modifier::Final | Modifier::FinalOverride => false,
        }
    }
}

#[derive(Debug, Clone)]
struct Interface {
    supertypes: Vec<usize>,
    /// Members it declares: its own (`Open` or `Abstract`) and overrides of inherited defaults.
    members: Vec<Member>,
    file: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClassKind {
    Open,
    Abstract,
    Final,
}

/// An override of `toString()`: a prefix, then the properties of the class's chain it prints,
/// then optionally the superclass's text.
#[derive(Debug, Clone)]
struct Text {
    properties: Vec<usize>,
    strings: Vec<usize>,
    super_text: Option<usize>,
}

#[derive(Debug, Clone)]
struct Class {
    superclass: Option<usize>,
    /// The superclass's argument: this class's parameter plus this.
    super_offset: i64,
    interfaces: Vec<usize>,
    kind: ClassKind,
    members: Vec<Member>,
    /// Whether it declares `val s<i>: String`.
    has_string: bool,
    /// Whether it declares `var l<i>: Any? = null`, which `main` points at an object made
    /// before, so that objects of other units' classes hold and release each other.
    has_link: bool,
    /// Private properties that only lay the object out (the translation has none): 0 none, 1
    /// an `Int` before every other property, 2 a `String` and an `Any?` after `p<i>`. They
    /// move the own part of every subclass, often another unit's (D13).
    private_fields: u8,
    /// `init { println("C<i>.init ${m<k>(1)}") }`.
    init_call: Option<usize>,
    text: Option<Text>,
    /// Whether it overrides `equals` and `hashCode` by its own property.
    equality: bool,
    /// Whether the class itself is `public` (always, in a program of several files).
    public: bool,
    file: usize,
}

impl Class {
    fn is_open(&self) -> bool {
        self.kind != ClassKind::Final
    }
}

/// A generated program: its declarations and the statements of `main`.
struct Program {
    interfaces: Vec<Interface>,
    classes: Vec<Class>,
    /// The number of model files; 0 puts every declaration in `main.prism`.
    files: usize,
    keys: usize,
    /// Whether the classes and interfaces are `public`: always in a program of several files,
    /// sometimes in one file, where private classes make D9's rule 4 direct calls.
    public: bool,
    /// The keys of the `protected` members, which `main` cannot call.
    protected: BTreeSet<usize>,
}

impl Program {
    /// The keys `main` may call on a value of `owner`.
    fn callable(&self, owner: Owner) -> Vec<usize> {
        self.visible(owner)
            .into_iter()
            .filter(|key| !self.protected.contains(key))
            .collect()
    }

    fn declared(&self, owner: Owner, key: usize) -> Option<&Member> {
        let members = match owner {
            Owner::Interface(index) => &self.interfaces[index].members,
            Owner::Class(index) => &self.classes[index].members,
        };
        members.iter().find(|member| member.key == key)
    }

    /// The class and its superclasses, nearest first.
    fn chain(&self, class: usize) -> Vec<usize> {
        let mut chain = vec![class];
        while let Some(superclass) = self.classes[*chain.last().unwrap()].superclass {
            chain.push(superclass);
        }
        chain
    }

    /// Every interface `owner` implements or extends, itself excluded.
    fn all_interfaces(&self, owner: Owner) -> BTreeSet<usize> {
        let mut pending: Vec<usize> = match owner {
            Owner::Interface(index) => self.interfaces[index].supertypes.clone(),
            Owner::Class(index) => self
                .chain(index)
                .iter()
                .flat_map(|class| self.classes[*class].interfaces.clone())
                .collect(),
        };
        let mut found = BTreeSet::new();
        while let Some(interface) = pending.pop() {
            if found.insert(interface) {
                pending.extend(self.interfaces[interface].supertypes.iter().copied());
            }
        }
        found
    }

    /// Whether interface `sub` extends `sup`, transitively.
    fn extends(&self, sub: usize, sup: usize) -> bool {
        self.all_interfaces(Owner::Interface(sub)).contains(&sup)
    }

    /// The keys `owner` has: declared by it or by a supertype.
    fn visible(&self, owner: Owner) -> BTreeSet<usize> {
        let mut owners: Vec<Owner> = self
            .all_interfaces(owner)
            .into_iter()
            .map(Owner::Interface)
            .collect();
        match owner {
            Owner::Interface(_) => owners.push(owner),
            Owner::Class(index) => {
                owners.extend(self.chain(index).into_iter().map(Owner::Class));
            }
        }
        owners
            .into_iter()
            .flat_map(|owner| match owner {
                Owner::Interface(index) => self.interfaces[index].members.clone(),
                Owner::Class(index) => self.classes[index].members.clone(),
            })
            .map(|member| member.key)
            .collect()
    }

    /// The most specific default bodies for `key` among `interfaces`: a body that another
    /// declaring interface of the set overrides does not count.
    fn defaults(&self, interfaces: &BTreeSet<usize>, key: usize) -> Vec<usize> {
        let declaring: Vec<usize> = interfaces
            .iter()
            .copied()
            .filter(|interface| self.declared(Owner::Interface(*interface), key).is_some())
            .collect();
        declaring
            .iter()
            .copied()
            .filter(|interface| {
                self.declared(Owner::Interface(*interface), key)
                    .is_some_and(|member| member.has_body())
            })
            .filter(|body| {
                !declaring
                    .iter()
                    .any(|other| other != body && self.extends(*other, *body))
            })
            .collect()
    }

    /// The body that implements `key` in `owner`, `None` when it is abstract (Kotlin's
    /// resolution, which the generator keeps unambiguous by overriding).
    fn resolve(&self, owner: Owner, key: usize) -> Option<Owner> {
        match owner {
            Owner::Interface(index) => {
                if let Some(member) = self.declared(owner, key) {
                    return member.has_body().then_some(owner);
                }
                let mut set = self.all_interfaces(owner);
                set.insert(index);
                let defaults = self.defaults(&set, key);
                (defaults.len() == 1).then(|| Owner::Interface(defaults[0]))
            }
            Owner::Class(index) => {
                for class in self.chain(index) {
                    if let Some(member) = self.declared(Owner::Class(class), key) {
                        return member.has_body().then_some(Owner::Class(class));
                    }
                }
                let defaults = self.defaults(&self.all_interfaces(owner), key);
                (defaults.len() == 1).then(|| Owner::Interface(defaults[0]))
            }
        }
    }

    /// The nearest declaration of `key` in the chain of the class `class`, with its class.
    fn nearest_in_chain(&self, class: usize, key: usize) -> Option<(usize, &Member)> {
        self.chain(class).into_iter().find_map(|class| {
            self.declared(Owner::Class(class), key)
                .map(|member| (class, member))
        })
    }

    /// Whether a subclass of `class` may override `key`.
    fn overridable(&self, class: usize, key: usize) -> bool {
        match self.nearest_in_chain(class, key) {
            Some((owner, member)) => member.is_open(self.classes[owner].is_open()),
            None => true,
        }
    }

    /// The class whose `toString` override the class `class` uses, if any.
    fn text_owner(&self, class: usize) -> Option<usize> {
        self.chain(class)
            .into_iter()
            .find(|class| self.classes[*class].text.is_some())
    }

    /// The class whose `equals` override the class `class` uses, if any.
    fn equality_owner(&self, class: usize) -> Option<usize> {
        self.chain(class)
            .into_iter()
            .find(|class| self.classes[*class].equality)
    }

    fn concrete(&self) -> Vec<usize> {
        (0..self.classes.len())
            .filter(|class| self.classes[*class].kind != ClassKind::Abstract)
            .collect()
    }

    /// Whether the class `class` is `sup` or a subtype of it.
    fn is_subtype(&self, class: usize, sup: Owner) -> bool {
        match sup {
            Owner::Class(index) => self.chain(class).contains(&index),
            Owner::Interface(index) => self.all_interfaces(Owner::Class(class)).contains(&index),
        }
    }

    /// The file a declaration is written in.
    fn file_of(&self, owner: Owner) -> usize {
        match owner {
            Owner::Interface(index) => self.interfaces[index].file,
            Owner::Class(index) => self.classes[index].file,
        }
    }
}

/// What a body may use: the keys below its own that `this` has, the properties of its class's
/// chain, and the `super` calls it may make.
struct BodyContext {
    /// Whether the body has the parameter `x`: a property's has none.
    parameter: bool,
    calls: Vec<usize>,
    properties: Vec<usize>,
    supers: Vec<(SuperTarget, Owner)>,
}

fn expression(rng: &mut Rng, context: &BodyContext, depth: usize) -> Expr {
    let atom = |rng: &mut Rng| -> Expr {
        match rng.below(4) {
            0 if context.parameter => Expr::Parameter,
            1 if !context.properties.is_empty() => Expr::Property(rng.pick(&context.properties)),
            _ => Expr::Constant(rng.below(7) as i64),
        }
    };
    if depth == 0 {
        return atom(rng);
    }
    match rng.below(6) {
        0 | 1 if !context.calls.is_empty() => Expr::Call(
            rng.pick(&context.calls),
            Box::new(expression(rng, context, depth - 1)),
        ),
        2 => Expr::Add(
            Box::new(expression(rng, context, depth - 1)),
            Box::new(expression(rng, context, depth - 1)),
        ),
        3 => Expr::Twice(Box::new(expression(rng, context, depth - 1))),
        _ => atom(rng),
    }
}

/// A body for `key`: an expression, sometimes added to a `super` call of the same member.
fn body(rng: &mut Rng, context: &BodyContext, key: usize) -> Expr {
    let own = expression(rng, context, 2);
    if !context.supers.is_empty() && rng.chance(60) {
        let (target, owner) = rng.pick(&context.supers);
        let call = Expr::Super {
            target,
            key,
            owner,
            argument: Box::new(expression(rng, context, 1)),
        };
        return Expr::Add(Box::new(call), Box::new(own));
    }
    own
}

fn generate(seed: u64) -> Program {
    let mut rng = Rng::new(seed);
    let files = rng.below(3);
    let mut program = Program {
        interfaces: Vec::new(),
        classes: Vec::new(),
        files,
        keys: 0,
        public: files > 0 || rng.chance(50),
        protected: BTreeSet::new(),
    };
    let file_after = |rng: &mut Rng, lowest: usize| -> usize {
        if files == 0 {
            0
        } else {
            lowest + rng.below(files - lowest)
        }
    };
    // Interfaces.
    for index in 0..rng.below(5) {
        let supertypes: Vec<usize> = (0..index).filter(|_| rng.chance(30)).take(2).collect();
        let lowest = supertypes
            .iter()
            .map(|interface| program.interfaces[*interface].file)
            .max()
            .unwrap_or(0);
        let file = file_after(&mut rng, lowest);
        program.interfaces.push(Interface {
            supertypes: supertypes.clone(),
            members: Vec::new(),
            file,
        });
        let owner = Owner::Interface(index);
        let mut members = Vec::new();
        // Overrides of inherited members, with a body.
        let inherited: Vec<usize> = program.visible(owner).into_iter().collect();
        for key in inherited {
            if !rng.chance(20) {
                continue;
            }
            let supers: Vec<(SuperTarget, Owner)> = supertypes
                .iter()
                .filter(|interface| {
                    program
                        .declared(Owner::Interface(**interface), key)
                        .is_some_and(|member| member.has_body())
                })
                .map(|interface| {
                    (
                        SuperTarget::Named(Owner::Interface(*interface)),
                        Owner::Interface(*interface),
                    )
                })
                .collect();
            let context = BodyContext {
                parameter: !is_property(key),
                calls: program
                    .visible(owner)
                    .into_iter()
                    .filter(|other| *other < key)
                    .collect(),
                properties: Vec::new(),
                supers,
            };
            members.push(Member {
                key,
                modifier: Modifier::Override,
                body: Some(body(&mut rng, &context, key)),
                stored: None,
                protected: false,
            });
        }
        // New members.
        let visible: Vec<usize> = program.visible(owner).into_iter().collect();
        for _ in 0..1 + rng.below(2) {
            let key = program.keys;
            program.keys += 1;
            let has_body = rng.chance(50);
            let context = BodyContext {
                parameter: !is_property(key),
                calls: visible.clone(),
                properties: Vec::new(),
                supers: Vec::new(),
            };
            members.push(Member {
                key,
                modifier: if has_body {
                    Modifier::Open
                } else {
                    Modifier::Abstract
                },
                body: has_body.then(|| body(&mut rng, &context, key)),
                stored: None,
                protected: false,
            });
        }
        program.interfaces[index].members = members;
    }
    // Classes.
    let class_count = 1 + rng.below(5);
    for index in 0..class_count {
        let candidates: Vec<usize> = (0..index)
            .filter(|class| program.classes[*class].is_open() && program.chain(*class).len() < 4)
            .collect();
        let superclass = if !candidates.is_empty() && rng.chance(70) {
            Some(rng.pick(&candidates))
        } else {
            None
        };
        let inherited_interfaces = superclass
            .map(|superclass| program.all_interfaces(Owner::Class(superclass)))
            .unwrap_or_default();
        // An interface whose member the superclass has made final cannot be listed: the
        // class would inherit two implementations and could override neither.
        let interfaces: Vec<usize> = (0..program.interfaces.len())
            .filter(|interface| !inherited_interfaces.contains(interface))
            .filter(|interface| {
                superclass.is_none_or(|superclass| {
                    program
                        .visible(Owner::Interface(*interface))
                        .into_iter()
                        .all(|key| program.overridable(superclass, key))
                })
            })
            .filter(|_| rng.chance(35))
            .collect();
        let kind = if index + 1 == class_count {
            if rng.chance(50) {
                ClassKind::Open
            } else {
                ClassKind::Final
            }
        } else {
            match rng.below(20) {
                0..=8 => ClassKind::Open,
                9..=13 => ClassKind::Abstract,
                _ => ClassKind::Final,
            }
        };
        let lowest = superclass
            .map(|superclass| program.classes[superclass].file)
            .into_iter()
            .chain(
                interfaces
                    .iter()
                    .map(|interface| program.interfaces[*interface].file),
            )
            .max()
            .unwrap_or(0);
        let file = file_after(&mut rng, lowest);
        let public = program.public;
        program.classes.push(Class {
            superclass,
            super_offset: rng.below(4) as i64,
            interfaces: interfaces.clone(),
            kind,
            members: Vec::new(),
            has_string: rng.chance(40),
            has_link: rng.chance(30),
            private_fields: rng.below(3) as u8,
            init_call: None,
            text: None,
            equality: false,
            public,
            file,
        });
        let owner = Owner::Class(index);
        let properties: Vec<usize> = program.chain(index);
        let all_interfaces = program.all_interfaces(owner);
        let mut members = Vec::new();
        // Inherited members: overridden when the class must, sometimes when it may.
        let inherited: Vec<usize> = program.visible(owner).into_iter().collect();
        for key in &inherited {
            let key = *key;
            let in_super = superclass
                .is_some_and(|superclass| program.visible(Owner::Class(superclass)).contains(&key));
            let defaults = program.defaults(&all_interfaces, key);
            let (must, may) = if in_super {
                let superclass = superclass.unwrap();
                let new_default = defaults
                    .iter()
                    .any(|interface| !inherited_interfaces.contains(interface));
                let overridable = program.overridable(superclass, key);
                let abstract_above = program.resolve(Owner::Class(superclass), key).is_none();
                (
                    overridable && (new_default || (abstract_above && kind != ClassKind::Abstract)),
                    overridable,
                )
            } else {
                (
                    defaults.len() > 1 || (defaults.is_empty() && kind != ClassKind::Abstract),
                    true,
                )
            };
            if !(must || (may && rng.chance(40))) {
                continue;
            }
            // `super` calls: the superclass's body, by `super` alone when no listed interface
            // has the member, and each listed interface's own body.
            let mut supers = Vec::new();
            if let Some(superclass) = superclass {
                if let Some(owner) = program.resolve(Owner::Class(superclass), key) {
                    let listed_has_it = interfaces.iter().any(|interface| {
                        program.visible(Owner::Interface(*interface)).contains(&key)
                    });
                    if !listed_has_it && rng.chance(50) {
                        supers.push((SuperTarget::Plain, owner));
                    } else {
                        supers.push((SuperTarget::Named(Owner::Class(superclass)), owner));
                    }
                }
            }
            for interface in &interfaces {
                if program
                    .declared(Owner::Interface(*interface), key)
                    .is_some_and(|member| member.has_body())
                {
                    supers.push((
                        SuperTarget::Named(Owner::Interface(*interface)),
                        Owner::Interface(*interface),
                    ));
                }
            }
            let context = BodyContext {
                parameter: !is_property(key),
                calls: inherited
                    .iter()
                    .copied()
                    .filter(|other| *other < key)
                    .collect(),
                properties: properties.clone(),
                supers,
            };
            let modifier = if kind != ClassKind::Final && rng.chance(15) {
                Modifier::FinalOverride
            } else {
                Modifier::Override
            };
            // A property may be overridden by a stored one.
            let stored = (is_property(key) && rng.chance(35)).then(|| rng.below(7) as i64);
            members.push(Member {
                key,
                modifier,
                body: stored.is_none().then(|| body(&mut rng, &context, key)),
                stored,
                protected: false,
            });
        }
        // New members.
        for _ in 0..rng.below(3) {
            let key = program.keys;
            program.keys += 1;
            let modifier = match kind {
                ClassKind::Final => Modifier::Final,
                ClassKind::Open => {
                    if rng.chance(70) {
                        Modifier::Open
                    } else {
                        Modifier::Final
                    }
                }
                ClassKind::Abstract => match rng.below(10) {
                    0..=4 => Modifier::Open,
                    5..=6 => Modifier::Final,
                    _ => Modifier::Abstract,
                },
            };
            let context = BodyContext {
                parameter: !is_property(key),
                calls: inherited.clone(),
                properties: properties.clone(),
                supers: Vec::new(),
            };
            let stored = (is_property(key) && modifier != Modifier::Abstract && rng.chance(35))
                .then(|| rng.below(7) as i64);
            let protected = !is_property(key) && kind != ClassKind::Final && rng.chance(20);
            if protected {
                program.protected.insert(key);
            }
            members.push(Member {
                key,
                modifier,
                body: (modifier != Modifier::Abstract && stored.is_none())
                    .then(|| body(&mut rng, &context, key)),
                stored,
                protected,
            });
        }
        members.sort_by_key(|member| member.key);
        let visible_after: Vec<usize> = {
            program.classes[index].members = members;
            program.visible(owner).into_iter().collect()
        };
        if !visible_after.is_empty() && rng.chance(40) {
            program.classes[index].init_call = Some(rng.pick(&visible_after));
        }
        if rng.chance(35) {
            let strings: Vec<usize> = program
                .chain(index)
                .into_iter()
                .filter(|class| program.classes[*class].has_string)
                .collect();
            let super_text = superclass
                .filter(|superclass| program.text_owner(*superclass).is_some() && rng.chance(50));
            program.classes[index].text = Some(Text {
                properties: properties
                    .iter()
                    .copied()
                    .filter(|_| rng.chance(60))
                    .collect(),
                strings: strings.into_iter().filter(|_| rng.chance(60)).collect(),
                super_text,
            });
        }
        program.classes[index].equality = rng.chance(20);
    }
    program
}

/// The statements of `main` in both forms, and the helper functions each form needs.
struct Main {
    classes: Vec<String>,
    translated: Vec<String>,
    /// `via`, test and equality functions of the class form, each once.
    helpers: BTreeMap<String, String>,
    /// The translation's own declarations: the classes object expressions become.
    translated_helpers: BTreeMap<String, String>,
}

impl Main {
    fn line(&mut self, classes: String, translated: String) {
        self.classes.push(classes);
        self.translated.push(translated);
    }

    fn helper(&mut self, name: String, text: String) {
        self.helpers.entry(name).or_insert(text);
    }

    fn translated_helper(&mut self, name: String, text: String) {
        self.translated_helpers.entry(name).or_insert(text);
    }
}

/// An `Int` expression of a member of an object expression or of a SAM lambda (D18): what
/// it may read of what it captures.
#[derive(Debug, Clone)]
enum ObjectBody {
    /// The parameter: `x`, or `it` in a lambda that names none.
    Parameter,
    Constant(i64),
    /// The captured `Int` local `a<j>`.
    Captured,
    /// `o<c>.m<k>(argument)` on the captured object of the program's class `C<c>`.
    ObjectCall(usize, Box<ObjectBody>),
    /// `obj<p>.m<k>(argument)` on an earlier object expression's object, captured.
    PreviousCall(usize, Box<ObjectBody>),
    /// `hv`, a property of the receiver the object expression is written in.
    OuterProperty,
    /// `hm(argument)`, a member of the receiver the object expression is written in.
    OuterCall(Box<ObjectBody>),
    /// `m<k>(argument)`, another member of the object itself, of a lower key.
    OwnCall(usize, Box<ObjectBody>),
    Add(Box<ObjectBody>, Box<ObjectBody>),
    Twice(Box<ObjectBody>),
}

/// What an object expression's or a lambda's body may use.
struct ObjectContext {
    /// The name of the captured `Int`.
    captured: String,
    /// The name of the parameter, `None` in a property's initializer.
    parameter: Option<String>,
    /// The captured object of a program class, by its name, with the keys it may call.
    object: Option<(String, Vec<usize>)>,
    /// The captured earlier object expression's object, by its name, with its keys.
    previous: Option<(String, Vec<usize>)>,
    /// Whether the object expression is written in a member of `H<j>`.
    outer: bool,
    /// The object's own keys below the member's.
    own: Vec<usize>,
}

impl ObjectBody {
    fn generate(rng: &mut Rng, context: &ObjectContext, depth: usize) -> ObjectBody {
        let leaf = depth >= 3 || rng.chance(25);
        let argument = |rng: &mut Rng| Box::new(ObjectBody::generate(rng, context, depth + 1));
        if !leaf {
            match rng.below(7) {
                0 => return ObjectBody::Add(argument(rng), argument(rng)),
                1 => return ObjectBody::Twice(argument(rng)),
                2 if context.object.is_some() => {
                    let keys = &context.object.as_ref().expect("an object").1;
                    if !keys.is_empty() {
                        return ObjectBody::ObjectCall(rng.pick(keys), argument(rng));
                    }
                }
                3 if context.previous.is_some() => {
                    let keys = &context.previous.as_ref().expect("an object").1;
                    if !keys.is_empty() {
                        return ObjectBody::PreviousCall(rng.pick(keys), argument(rng));
                    }
                }
                4 if context.outer => return ObjectBody::OuterCall(argument(rng)),
                5 if !context.own.is_empty() => {
                    return ObjectBody::OwnCall(rng.pick(&context.own), argument(rng));
                }
                _ => {}
            }
        }
        match rng.below(5) {
            0 if context.parameter.is_some() => ObjectBody::Parameter,
            1 => ObjectBody::Captured,
            2 if context.outer => ObjectBody::OuterProperty,
            _ => ObjectBody::Constant(rng.below(9) as i64),
        }
    }

    /// The expression in the class form, where the object expression captures.
    fn class_form(&self, context: &ObjectContext) -> String {
        match self {
            ObjectBody::Parameter => context.parameter.clone().unwrap_or_default(),
            ObjectBody::Constant(value) => value.to_string(),
            ObjectBody::Captured => context.captured.clone(),
            ObjectBody::ObjectCall(key, argument) => format!(
                "{}.m{}{}",
                context.object.as_ref().expect("an object").0,
                key,
                call_suffix(*key, &argument.class_form(context))
            ),
            ObjectBody::PreviousCall(key, argument) => format!(
                "{}.m{}{}",
                context.previous.as_ref().expect("an object").0,
                key,
                call_suffix(*key, &argument.class_form(context))
            ),
            ObjectBody::OuterProperty => "hv".to_string(),
            ObjectBody::OuterCall(argument) => format!("hm({})", argument.class_form(context)),
            ObjectBody::OwnCall(key, argument) => {
                format!(
                    "m{}{}",
                    key,
                    call_suffix(*key, &argument.class_form(context))
                )
            }
            ObjectBody::Add(a, b) => {
                format!("{} + {}", a.class_form(context), b.class_form(context))
            }
            ObjectBody::Twice(a) => format!("({}) * 2", a.class_form(context)),
        }
    }

    /// The expression in the translation, where the object is a named final class `T<j>`
    /// whose properties are the captures, and a lambda is a function value.
    fn translated(&self, context: &ObjectContext) -> String {
        match self {
            ObjectBody::Parameter => context.parameter.clone().unwrap_or_default(),
            ObjectBody::Constant(value) => value.to_string(),
            ObjectBody::Captured => context.captured.clone(),
            ObjectBody::ObjectCall(key, argument) => format!(
                "d_m{}({}, {})",
                key,
                context.object.as_ref().expect("an object").0,
                argument.translated(context)
            ),
            ObjectBody::PreviousCall(key, argument) => format!(
                "{}.m{}{}",
                context.previous.as_ref().expect("an object").0,
                key,
                call_suffix(*key, &argument.translated(context))
            ),
            ObjectBody::OuterProperty => "h.hv".to_string(),
            ObjectBody::OuterCall(argument) => format!("h.hm({})", argument.translated(context)),
            ObjectBody::OwnCall(key, argument) => {
                format!(
                    "m{}{}",
                    key,
                    call_suffix(*key, &argument.translated(context))
                )
            }
            ObjectBody::Add(a, b) => {
                format!("{} + {}", a.translated(context), b.translated(context))
            }
            ObjectBody::Twice(a) => format!("({}) * 2", a.translated(context)),
        }
    }
}

/// Where an object expression is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ObjectSite {
    /// In `main`, capturing its locals.
    Main,
    /// In `make<j>(...)`, which returns it: it captures the function's parameters.
    Factory,
    /// In a member of the final class `H<j>`, capturing its parameters and the receiver.
    Member,
    /// In the body of a loop of `main`, one object per iteration, capturing the loop's
    /// variable.
    Loop,
}

/// Object expressions and SAM conversions in `main` (D18), each with its translation: an
/// object expression is a named final class `T<j>` given its captures, a lambda converted to
/// the `fun interface` `F` is a function value. Objects capture `Int` locals, objects of the
/// program's classes, each other's objects and the receiver of the member they are written in.
fn object_statements(
    rng: &mut Rng,
    program: &Program,
    main: &mut Main,
    objects: &[(String, usize)],
) {
    if program.interfaces.is_empty() || objects.is_empty() {
        return;
    }
    // The objects made so far that a later one may capture: name, interface.
    let mut made: Vec<(String, usize)> = Vec::new();
    for index in 0..rng.below(5) {
        let interface = rng.below(program.interfaces.len());
        let keys: Vec<usize> = program
            .visible(Owner::Interface(interface))
            .into_iter()
            .collect();
        if keys.is_empty() {
            continue;
        }
        let site = match rng.below(4) {
            0 => ObjectSite::Main,
            1 => ObjectSite::Factory,
            2 => ObjectSite::Member,
            _ => ObjectSite::Loop,
        };
        let name = format!("obj{}", index);
        let captured = format!("a{}", index);
        let object = rng.chance(70).then(|| rng.pick(objects));
        let previous = (site != ObjectSite::Loop && rng.chance(60) && !made.is_empty())
            .then(|| rng.pick(&made));
        let base = ObjectContext {
            captured: captured.clone(),
            parameter: None,
            object: object
                .as_ref()
                .map(|(object, class)| (object.clone(), program.callable(Owner::Class(*class)))),
            previous: previous.as_ref().map(|(previous, interface)| {
                (
                    previous.clone(),
                    program
                        .visible(Owner::Interface(*interface))
                        .into_iter()
                        .collect(),
                )
            }),
            outer: site == ObjectSite::Member,
            own: Vec::new(),
        };
        // Every member is overridden, so that no default body of the program runs on it.
        let mut class_members = String::new();
        let mut translated_members = String::new();
        let mut own = Vec::new();
        for key in &keys {
            let context = ObjectContext {
                captured: base.captured.clone(),
                parameter: (!is_property(*key)).then(|| "x".to_string()),
                object: base.object.clone(),
                previous: base.previous.clone(),
                outer: base.outer,
                own: own.clone(),
            };
            let body = ObjectBody::generate(rng, &context, 0);
            if is_property(*key) {
                let _ = writeln!(
                    class_members,
                    "        override val m{}: Int = {}",
                    key,
                    body.class_form(&context)
                );
                let _ = writeln!(
                    translated_members,
                    "    val m{}: Int = {}",
                    key,
                    body.translated(&context)
                );
            } else {
                let _ = writeln!(
                    class_members,
                    "        override fun m{}(x: Int): Int = {}",
                    key,
                    body.class_form(&context)
                );
                let _ = writeln!(
                    translated_members,
                    "    fun m{}(x: Int): Int = {}",
                    key,
                    body.translated(&context)
                );
            }
            own.push(*key);
        }
        let expression = format!("object : I{} {{\n{}    }}", interface, class_members);
        // The translation's class, given what the object captures.
        let mut fields = vec![format!("val {}: Int", captured)];
        let mut arguments = vec![captured.clone()];
        let mut parameters = vec![format!("{}: Int", captured)];
        if let Some((object, class)) = &object {
            fields.push(format!("val {}: Obj", object));
            arguments.push(object.clone());
            parameters.push(format!("{}: C{}", object, class));
        }
        if let Some((previous, previous_interface)) = &previous {
            let previous_index = previous.trim_start_matches("obj");
            fields.push(format!("val {}: T{}", previous, previous_index));
            arguments.push(previous.clone());
            parameters.push(format!("{}: I{}", previous, previous_interface));
        }
        if site == ObjectSite::Member {
            fields.push(format!("val h: H{}", index));
        }
        main.translated_helper(
            format!("T{}", index),
            format!(
                "class T{}({}) {{\n{}}}\n",
                index,
                fields.join(", "),
                translated_members
            ),
        );
        let value = 1 + rng.below(5);
        let mut translated_arguments = arguments.clone();
        match site {
            ObjectSite::Main => {
                main.line(
                    format!("val {} = {}", captured, value),
                    format!("val {} = {}", captured, value),
                );
                main.line(
                    format!("val {} = {}", name, expression.replace("\n", "\n    ")),
                    format!("val {} = T{}({})", name, index, arguments.join(", ")),
                );
            }
            ObjectSite::Factory => {
                main.helper(
                    format!("make_object{}", index),
                    format!(
                        "fun make_object{}({}): I{} = {}\n",
                        index,
                        parameters.join(", "),
                        interface,
                        expression.replace("\n    ", "\n")
                    ),
                );
                main.line(
                    format!("val {} = {}", captured, value),
                    format!("val {} = {}", captured, value),
                );
                main.line(
                    format!(
                        "val {} = make_object{}({})",
                        name,
                        index,
                        arguments.join(", ")
                    ),
                    format!("val {} = T{}({})", name, index, arguments.join(", ")),
                );
            }
            ObjectSite::Member => {
                let outer = 1 + rng.below(5);
                main.helper(
                    format!("H{}", index),
                    format!(
                        "class H{}(val hv: Int) {{\n    fun hm(x: Int): Int = x * 3 + hv\n\n    fun make({}): I{} = {}\n}}\n",
                        index,
                        parameters.join(", "),
                        interface,
                        expression
                    ),
                );
                main.translated_helper(
                    format!("H{}", index),
                    format!(
                        "class H{}(val hv: Int) {{\n    fun hm(x: Int): Int = x * 3 + hv\n}}\n",
                        index
                    ),
                );
                main.line(
                    format!("val {} = {}", captured, value),
                    format!("val {} = {}", captured, value),
                );
                main.line(
                    format!("val h{} = H{}({})", index, index, outer),
                    format!("val h{} = H{}({})", index, index, outer),
                );
                translated_arguments.push(format!("h{}", index));
                main.line(
                    format!("val {} = h{}.make({})", name, index, arguments.join(", ")),
                    format!(
                        "val {} = T{}({})",
                        name,
                        index,
                        translated_arguments.join(", ")
                    ),
                );
            }
            ObjectSite::Loop => {
                let key = rng.pick(&keys);
                let argument = rng.below(7);
                main.line(
                    format!(
                        "for ({} in 1..2) {{\n        val {} = {}\n        println({}.m{}{})\n    }}",
                        captured,
                        name,
                        expression.replace("\n", "\n        "),
                        name,
                        key,
                        call_suffix(key, &argument.to_string())
                    ),
                    format!(
                        "for ({} in 1..2) {{\n        val {} = T{}({})\n        println({}.m{}{})\n    }}",
                        captured,
                        name,
                        index,
                        arguments.join(", "),
                        name,
                        key,
                        call_suffix(key, &argument.to_string())
                    ),
                );
                continue;
            }
        }
        // Calls through the object's own type and through its interface, and tests.
        for _ in 0..1 + rng.below(3) {
            let key = rng.pick(&keys);
            let argument = rng.below(7);
            if rng.chance(50) {
                main.line(
                    format!(
                        "println({}.m{}{})",
                        name,
                        key,
                        call_suffix(key, &argument.to_string())
                    ),
                    format!(
                        "println({}.m{}{})",
                        name,
                        key,
                        call_suffix(key, &argument.to_string())
                    ),
                );
            } else {
                let helper = format!("via_I{}_m{}", interface, key);
                main.helper(
                    helper.clone(),
                    format!(
                        "fun {}(o: I{}, x: Int): Int = o.m{}{}",
                        helper,
                        interface,
                        key,
                        call_suffix(key, "x")
                    ),
                );
                main.line(
                    format!("println({}({}, {}))", helper, name, argument),
                    format!(
                        "println({}.m{}{})",
                        name,
                        key,
                        call_suffix(key, &argument.to_string())
                    ),
                );
            }
        }
        let tested = rng.below(program.interfaces.len());
        let passes = tested == interface || program.extends(interface, tested);
        main.line(
            format!("println(({} as Any) is I{})", name, tested),
            format!("println({})", passes),
        );
        made.push((name, interface));
    }
    sam_statements(rng, program, main, objects);
}

/// Lambdas converted to the `fun interface` `F` (D18): `F { ... }`, a lambda where an `F` is
/// expected, `F(f)` of a function value; the translation keeps the lambdas as function values.
fn sam_statements(rng: &mut Rng, program: &Program, main: &mut Main, objects: &[(String, usize)]) {
    if !rng.chance(60) {
        return;
    }
    main.helper(
        "F".to_string(),
        "fun interface F {\n    fun apply(x: Int): Int\n\n    fun twice(x: Int): Int = apply(apply(x))\n}\n".to_string(),
    );
    main.helper(
        "useF".to_string(),
        "fun useF(f: F, x: Int): Int = f.twice(x) + f.apply(1)\n".to_string(),
    );
    main.translated_helper(
        "F".to_string(),
        "fun F_twice(f: &(Int) -> Int, x: Int): Int = f(f(x))\n\nfun useF(f: &(Int) -> Int, x: Int): Int = F_twice(f, x) + f(1)\n".to_string(),
    );
    for index in 0..1 + rng.below(3) {
        let captured = format!("b{}", index);
        let object = rng.chance(60).then(|| rng.pick(objects));
        let implicit = rng.chance(40);
        let context = ObjectContext {
            captured: captured.clone(),
            parameter: Some(if implicit { "it" } else { "x" }.to_string()),
            object: object
                .as_ref()
                .map(|(object, class)| (object.clone(), program.callable(Owner::Class(*class)))),
            previous: None,
            outer: false,
            own: Vec::new(),
        };
        let body = ObjectBody::generate(rng, &context, 0);
        let header = if implicit { "" } else { "x -> " };
        let lambda = format!("{{ {}{} }}", header, body.class_form(&context));
        let translated = format!("{{ {}{} }}", header, body.translated(&context));
        let value = 1 + rng.below(5);
        main.line(
            format!("val {} = {}", captured, value),
            format!("val {} = {}", captured, value),
        );
        let name = format!("f{}", index);
        let argument = rng.below(7);
        match rng.below(4) {
            0 => main.line(
                format!("val {} = F {}", name, lambda),
                format!("val {}: (Int) -> Int = {}", name, translated),
            ),
            1 => main.line(
                format!("val {}: F = {}", name, lambda),
                format!("val {}: (Int) -> Int = {}", name, translated),
            ),
            2 => {
                main.line(
                    format!("val fn{}: (Int) -> Int = {}", index, lambda),
                    format!("val {}: (Int) -> Int = {}", name, translated),
                );
                main.line(format!("val {} = F(fn{})", name, index), String::new());
            }
            _ => {
                main.line(
                    format!("println(useF({}, {}))", lambda, argument),
                    format!("println(useF({}, {}))", translated, argument),
                );
                continue;
            }
        }
        main.line(
            format!("println({}.apply({}))", name, argument),
            format!("println({}({}))", name, argument),
        );
        main.line(
            format!("println({}.twice({}))", name, argument),
            format!("println(F_twice({}, {}))", name, argument),
        );
        main.line(
            format!("println(useF({}, {}))", name, argument),
            format!("println(useF({}, {}))", name, argument),
        );
    }
}

/// The supertypes of the class `class` that `main` can name, itself included.
fn named_supertypes(program: &Program, class: usize) -> Vec<Owner> {
    let mut owners: Vec<Owner> = program.chain(class).into_iter().map(Owner::Class).collect();
    owners.extend(
        program
            .all_interfaces(Owner::Class(class))
            .into_iter()
            .map(Owner::Interface),
    );
    owners
}

fn main_statements(rng: &mut Rng, program: &Program) -> Main {
    let mut main = Main {
        classes: Vec::new(),
        translated: Vec::new(),
        helpers: BTreeMap::new(),
        translated_helpers: BTreeMap::new(),
    };
    let concrete = program.concrete();
    let mut objects: Vec<(String, usize)> = Vec::new();
    for class in &concrete {
        let seed = 1 + rng.below(6);
        let name = format!("o{}", class);
        main.line(
            format!("val {} = C{}({})", name, class, seed),
            format!("val {} = make{}({})", name, class, seed),
        );
        main.line(
            format!("val w{}: Any = {}", class, name),
            format!("val w{} = {}", class, name),
        );
        objects.push((name, *class));
    }
    // Links from each object to one made before it: no cycle, so everything is released.
    for (position, (object, class)) in objects.iter().enumerate() {
        if position == 0 {
            continue;
        }
        for level in program.chain(*class) {
            if program.classes[level].has_link && rng.chance(70) {
                let (target, _) = &objects[rng.below(position)];
                let line = format!("{}.l{} = {}", object, level, target);
                main.line(line.clone(), line);
            }
        }
    }
    for _ in 0..8 + rng.below(10) {
        let (object, class) = rng.pick(&objects);
        let keys: Vec<usize> = program.callable(Owner::Class(class));
        let argument = rng.below(7);
        match rng.below(9) {
            // A call through the class itself.
            0 if !keys.is_empty() => {
                let key = rng.pick(&keys);
                main.line(
                    format!(
                        "println({}.m{}{})",
                        object,
                        key,
                        call_suffix(key, &argument.to_string())
                    ),
                    format!("println(d_m{}({}, {}))", key, object, argument),
                );
            }
            // A call through a supertype.
            1 | 2 => {
                let owner = rng.pick(&named_supertypes(program, class));
                let keys: Vec<usize> = program.callable(owner);
                if keys.is_empty() {
                    continue;
                }
                let key = rng.pick(&keys);
                let name = format!("via_{}_m{}", owner.name(), key);
                main.helper(
                    name.clone(),
                    format!(
                        "fun {}(o: {}, x: Int): Int = o.m{}{}",
                        name,
                        owner.name(),
                        key,
                        call_suffix(key, "x")
                    ),
                );
                main.line(
                    format!("println({}({}, {}))", name, object, argument),
                    format!("println(d_m{}({}, {}))", key, object, argument),
                );
            }
            // A test of an `Any`, and a narrowed call.
            3 => {
                let target = if !program.interfaces.is_empty() && rng.chance(40) {
                    Owner::Interface(rng.below(program.interfaces.len()))
                } else {
                    Owner::Class(rng.below(program.classes.len()))
                };
                let passes = program.is_subtype(class, target);
                let keys: Vec<usize> = program.callable(target);
                if keys.is_empty() || rng.chance(40) {
                    main.line(
                        format!("println(w{} is {})", class, target.name()),
                        format!("println({})", passes),
                    );
                } else {
                    let key = rng.pick(&keys);
                    main.line(
                        format!(
                            "if (w{} is {}) {{ println(w{}.m{}{}) }} else {{ println(-1) }}",
                            class,
                            target.name(),
                            class,
                            key,
                            call_suffix(key, &argument.to_string())
                        ),
                        if passes {
                            format!("println(d_m{}({}, {}))", key, object, argument)
                        } else {
                            "println(-1)".to_string()
                        },
                    );
                }
            }
            // `as?` to a supertype or another class.
            4 => {
                let target = Owner::Class(rng.below(program.classes.len()));
                let keys: Vec<usize> = program.callable(target);
                if keys.is_empty() {
                    continue;
                }
                let key = rng.pick(&keys);
                let passes = program.is_subtype(class, target);
                let local = format!("c{}", main.classes.len());
                main.line(
                    format!(
                        "val {} = w{} as? {}\n    if ({} != null) {{ println({}.m{}{}) }} else {{ println(-1) }}",
                        local,
                        class,
                        target.name(),
                        local,
                        local,
                        key,
                        call_suffix(key, &argument.to_string())
                    ),
                    if passes {
                        format!("println(d_m{}({}, {}))", key, object, argument)
                    } else {
                        "println(-1)".to_string()
                    },
                );
            }
            // `as` to a supertype the object has.
            5 => {
                let owner = rng.pick(&named_supertypes(program, class));
                let keys: Vec<usize> = program.callable(owner);
                if keys.is_empty() {
                    continue;
                }
                let key = rng.pick(&keys);
                main.line(
                    format!(
                        "println((w{} as {}).m{}{})",
                        class,
                        owner.name(),
                        key,
                        call_suffix(key, &argument.to_string())
                    ),
                    format!("println(d_m{}({}, {}))", key, object, argument),
                );
            }
            // A test of a value of an open class's type.
            6 => {
                let ancestors: Vec<usize> = program
                    .chain(class)
                    .into_iter()
                    .filter(|ancestor| program.classes[*ancestor].is_open())
                    .collect();
                if ancestors.is_empty() {
                    continue;
                }
                let ancestor = rng.pick(&ancestors);
                let mut targets: Vec<Owner> = (0..program.classes.len())
                    .filter(|other| program.chain(*other).contains(&ancestor))
                    .map(Owner::Class)
                    .collect();
                targets.extend((0..program.interfaces.len()).map(Owner::Interface));
                let target = rng.pick(&targets);
                let name = format!("test_C{}_{}", ancestor, target.name());
                main.helper(
                    name.clone(),
                    format!(
                        "fun {}(o: C{}): Boolean = o is {}",
                        name,
                        ancestor,
                        target.name()
                    ),
                );
                main.line(
                    format!("println({}({}))", name, object),
                    format!("println({})", program.is_subtype(class, target)),
                );
            }
            // Text.
            7 => {
                if program.text_owner(class).is_none() {
                    continue;
                }
                if rng.chance(50) {
                    main.line(
                        format!("println({})", object),
                        format!("println(text({}))", object),
                    );
                } else {
                    main.line(
                        format!("println(\"[${{w{}}}]\")", class),
                        format!("println(\"[${{text({})}}]\")", object),
                    );
                }
            }
            // Equality and hashes.
            _ => {
                let (other, other_class) = rng.pick(&objects);
                main.line(
                    format!("println(w{} == w{})", class, other_class),
                    format!("println(eq({}, {}))", object, other),
                );
                let common = program
                    .chain(class)
                    .into_iter()
                    .find(|ancestor| program.chain(other_class).contains(ancestor));
                if let Some(common) = common {
                    let name = format!("eq_C{}", common);
                    main.helper(
                        name.clone(),
                        format!(
                            "fun {}(a: C{}, b: C{}): Boolean = a == b",
                            name, common, common
                        ),
                    );
                    main.line(
                        format!("println({}({}, {}))", name, object, other),
                        format!("println(eq({}, {}))", object, other),
                    );
                }
                if let Some(owner) = program.equality_owner(class) {
                    main.line(
                        format!("println({}.hashCode())", object),
                        format!("println({}.p{})", object, owner),
                    );
                }
            }
        }
    }
    // Object expressions and lambdas converted to a `fun interface` (D18).
    object_statements(rng, program, &mut main, &objects);
    // A loop over a list of a supertype every object has.
    let mut common: Option<BTreeSet<Owner>> = None;
    for (_, class) in &objects {
        let owners: BTreeSet<Owner> = named_supertypes(program, *class).into_iter().collect();
        common = Some(match common {
            None => owners,
            Some(known) => known.intersection(&owners).copied().collect(),
        });
    }
    let common: Vec<Owner> = common.unwrap_or_default().into_iter().collect();
    if !common.is_empty() {
        let owner = rng.pick(&common);
        let keys: Vec<usize> = program.callable(owner);
        if !keys.is_empty() {
            let key = rng.pick(&keys);
            let names: Vec<String> = objects.iter().map(|(name, _)| name.clone()).collect();
            main.line(
                format!(
                    "for (e in listOf<{}>({})) {{ println(e.m{}{}) }}",
                    owner.name(),
                    names.join(", "),
                    key,
                    call_suffix(key, "3")
                ),
                format!(
                    "for (e in listOf<Obj>({})) {{ println(d_m{}(e, 3)) }}",
                    names.join(", "),
                    key
                ),
            );
        }
    }
    main
}

fn member_line(member: &Member, in_interface: bool) -> String {
    let visibility = if member.protected {
        "protected"
    } else {
        "public"
    };
    let head = match member.modifier {
        Modifier::Open | Modifier::Abstract if in_interface => format!("{} ", visibility),
        Modifier::Open => format!("{} open ", visibility),
        Modifier::Final => format!("{} ", visibility),
        Modifier::Abstract => format!("{} abstract ", visibility),
        Modifier::Override => "override ".to_string(),
        Modifier::FinalOverride => "final override ".to_string(),
    };
    if is_property(member.key) {
        let signature = format!("{}val m{}: Int", head, member.key);
        return match (&member.body, member.stored) {
            (_, Some(stored)) => format!("    {} = a + {}\n", signature, stored),
            (Some(body), None) => {
                format!("    {} get() = ({}) % 1009\n", signature, body.class_form())
            }
            (None, None) => format!("    {}\n", signature),
        };
    }
    let signature = format!("{}fun m{}(x: Int): Int", head, member.key);
    match &member.body {
        Some(body) => format!("    {} = ({}) % 1009\n", signature, body.class_form()),
        None => format!("    {}\n", signature),
    }
}

fn interface_declaration(program: &Program, index: usize) -> String {
    let interface = &program.interfaces[index];
    let visibility = if program.public { "public " } else { "" };
    let supertypes = if interface.supertypes.is_empty() {
        String::new()
    } else {
        let names: Vec<String> = interface
            .supertypes
            .iter()
            .map(|supertype| format!("I{}", supertype))
            .collect();
        format!(" : {}", names.join(", "))
    };
    let mut text = format!("{}interface I{}{} {{\n", visibility, index, supertypes);
    for member in &interface.members {
        text.push_str(&member_line(member, true));
    }
    text.push_str("}\n");
    text
}

fn class_declaration(program: &Program, index: usize) -> String {
    let class = &program.classes[index];
    let mut head = String::new();
    if class.public {
        head.push_str("public ");
    }
    match class.kind {
        ClassKind::Open => head.push_str("open "),
        ClassKind::Abstract => head.push_str("abstract "),
        ClassKind::Final => {}
    }
    let mut supertypes: Vec<String> = Vec::new();
    if let Some(superclass) = class.superclass {
        supertypes.push(format!("C{}(a + {})", superclass, class.super_offset));
    }
    supertypes.extend(
        class
            .interfaces
            .iter()
            .map(|interface| format!("I{}", interface)),
    );
    // The superclass is written among the interfaces at any place.
    if supertypes.len() > 1 && index % 2 == 1 {
        supertypes.rotate_left(1);
    }
    let supertypes = if supertypes.is_empty() {
        String::new()
    } else {
        format!(" : {}", supertypes.join(", "))
    };
    let mut text = format!("{}class C{}(a: Int){} {{\n", head, index, supertypes);
    match class.private_fields {
        1 => {
            let _ = writeln!(text, "    private val h{}: Int = a + 1", index);
            let _ = writeln!(
                text,
                "    public val p{}: Int = a * 2 + {} + h{} - (a + 1)",
                index, index, index
            );
        }
        2 => {
            let _ = writeln!(text, "    public val p{}: Int = a * 2 + {}", index, index);
            let _ = writeln!(text, "    private val hs{}: String = \"h${{a}}\"", index);
            let _ = writeln!(
                text,
                "    private var hl{}: Any? = hs{}.length",
                index, index
            );
        }
        _ => {
            let _ = writeln!(text, "    public val p{}: Int = a * 2 + {}", index, index);
        }
    }
    if class.has_string {
        let _ = writeln!(text, "    public val s{}: String = \"s${{a}}\"", index);
    }
    if class.has_link {
        let _ = writeln!(text, "    public var l{}: Any? = null", index);
    }
    // Stored properties are initialized before the `init` block, in written order.
    for member in class
        .members
        .iter()
        .filter(|member| member.stored.is_some())
    {
        text.push_str(&member_line(member, false));
    }
    if let Some(key) = class.init_call {
        let _ = writeln!(
            text,
            "    init {{ println(\"C{}.init ${{m{}{}}}\") }}",
            index,
            key,
            call_suffix(key, "1")
        );
    }
    for member in class
        .members
        .iter()
        .filter(|member| member.stored.is_none())
    {
        text.push_str(&member_line(member, false));
    }
    if let Some(text_override) = &class.text {
        let mut parts = format!("C{}", index);
        for property in &text_override.properties {
            let _ = write!(parts, " ${{p{}}}", property);
        }
        for string in &text_override.strings {
            let _ = write!(parts, " ${{s{}}}", string);
        }
        if text_override.super_text.is_some() {
            parts.push_str(" <${super.toString()}>");
        }
        let _ = writeln!(text, "    override fun toString(): String = \"{}\"", parts);
    }
    if class.equality {
        let _ = writeln!(
            text,
            "    override fun equals(other: Any?): Boolean = other is C{} && other.p{} == p{}",
            index, index, index
        );
        let _ = writeln!(text, "    override fun hashCode(): Int = p{}", index);
    }
    text.push_str("}\n");
    text
}

/// The program of `seed` with classes, as files by name, and its translation.
fn program(seed: u64) -> (Vec<(String, String)>, String) {
    let program = generate(seed);
    let mut rng = Rng::new(seed ^ 0x5DEE_CE66);
    let main = main_statements(&mut rng, &program);
    // The class form.
    let header = "import /prism/core\nimport /prism/collections/list_of\n";
    let mut files: Vec<String> = vec![String::new(); program.files.max(1)];
    let mut main_declarations = String::new();
    let mut owners: Vec<Owner> = (0..program.interfaces.len())
        .map(Owner::Interface)
        .collect();
    owners.extend((0..program.classes.len()).map(Owner::Class));
    for owner in owners {
        let text = match owner {
            Owner::Interface(index) => interface_declaration(&program, index),
            Owner::Class(index) => class_declaration(&program, index),
        };
        if program.files == 0 {
            main_declarations.push_str(&text);
            main_declarations.push('\n');
        } else {
            let file = &mut files[program.file_of(owner)];
            file.push_str(&text);
            file.push('\n');
        }
    }
    let mut sources: Vec<(String, String)> = Vec::new();
    for (index, body) in files.iter().enumerate().take(program.files) {
        let mut text = header.to_string();
        for lower in 0..index {
            let _ = writeln!(text, "import m{}", lower);
        }
        text.push('\n');
        text.push_str(body);
        sources.push((format!("m{}.prism", index), text));
    }
    let mut text = header.to_string();
    for index in 0..program.files {
        let _ = writeln!(text, "import m{}", index);
    }
    text.push('\n');
    text.push_str(&main_declarations);
    for helper in main.helpers.values() {
        text.push_str(helper);
        text.push('\n');
    }
    text.push_str("\nfun main() {\n");
    for line in &main.classes {
        let _ = writeln!(text, "    {}", line);
    }
    text.push_str("}\n");
    sources.push(("main.prism".to_string(), text));
    (sources, translation(&program, &main))
}

/// The program without dispatch.
fn translation(program: &Program, main: &Main) -> String {
    let mut text = "import /prism/core\nimport /prism/collections/list_of\n\n".to_string();
    text.push_str("class Obj(val tag: Int) {\n");
    for class in 0..program.classes.len() {
        let _ = writeln!(text, "    var p{}: Int = 0", class);
        if program.classes[class].has_string {
            let _ = writeln!(text, "    var s{}: String = \"\"", class);
        }
        if program.classes[class].has_link {
            let _ = writeln!(text, "    var l{}: Any? = null", class);
        }
        for member in &program.classes[class].members {
            if member.stored.is_some() {
                let _ = writeln!(text, "    var v{}_{}: Int = 0", class, member.key);
            }
        }
    }
    text.push_str("}\n\n");
    // Bodies.
    let mut bodies: Vec<(Owner, &Member)> = Vec::new();
    for (index, interface) in program.interfaces.iter().enumerate() {
        bodies.extend(
            interface
                .members
                .iter()
                .map(|member| (Owner::Interface(index), member)),
        );
    }
    for (index, class) in program.classes.iter().enumerate() {
        bodies.extend(
            class
                .members
                .iter()
                .map(|member| (Owner::Class(index), member)),
        );
    }
    for (owner, member) in bodies {
        if let (Owner::Class(class), Some(_)) = (owner, member.stored) {
            let _ = writeln!(
                text,
                "fun b_{}_m{}(o: Obj, x: Int): Int = o.v{}_{}",
                owner.name(),
                member.key,
                class,
                member.key
            );
        }
        if let Some(body) = &member.body {
            let _ = writeln!(
                text,
                "fun b_{}_m{}(o: Obj, x: Int): Int = ({}) % 1009",
                owner.name(),
                member.key,
                body.translated()
            );
        }
    }
    // Dispatchers.
    let concrete = program.concrete();
    for key in 0..program.keys {
        let _ = writeln!(text, "fun d_m{}(o: Obj, x: Int): Int {{", key);
        for class in &concrete {
            if let Some(owner) = program.resolve(Owner::Class(*class), key) {
                let _ = writeln!(
                    text,
                    "    if (o.tag == {}) {{ return b_{}_m{}(o, x) }}",
                    class,
                    owner.name(),
                    key
                );
            }
        }
        text.push_str("    return 0\n}\n");
    }
    // Text: one function per override, and the dispatcher.
    for (index, class) in program.classes.iter().enumerate() {
        let Some(text_override) = &class.text else {
            continue;
        };
        let mut parts = format!("C{}", index);
        for property in &text_override.properties {
            let _ = write!(parts, " ${{o.p{}}}", property);
        }
        for string in &text_override.strings {
            let _ = write!(parts, " ${{o.s{}}}", string);
        }
        if let Some(superclass) = text_override.super_text {
            let owner = program
                .text_owner(superclass)
                .expect("checked when generated");
            let _ = write!(parts, " <${{t_C{}(o)}}>", owner);
        }
        let _ = writeln!(text, "fun t_C{}(o: Obj): String = \"{}\"", index, parts);
    }
    text.push_str("fun text(o: Obj): String {\n");
    for class in &concrete {
        if let Some(owner) = program.text_owner(*class) {
            let _ = writeln!(
                text,
                "    if (o.tag == {}) {{ return t_C{}(o) }}",
                class, owner
            );
        }
    }
    text.push_str("    return \"\"\n}\n");
    // Equality.
    text.push_str("fun eq(a: Obj, b: Obj): Boolean {\n");
    for class in &concrete {
        if let Some(owner) = program.equality_owner(*class) {
            let tags: Vec<String> = concrete
                .iter()
                .filter(|other| program.chain(**other).contains(&owner))
                .map(|other| format!("b.tag == {}", other))
                .collect();
            let test = if tags.is_empty() {
                "false".to_string()
            } else {
                format!("({})", tags.join(" || "))
            };
            let _ = writeln!(
                text,
                "    if (a.tag == {}) {{ return {} && b.p{} == a.p{} }}",
                class, test, owner, owner
            );
        }
    }
    text.push_str("    return a === b\n}\n");
    // Construction, in Kotlin's order.
    for class in &concrete {
        let chain = program.chain(*class);
        let _ = writeln!(text, "fun make{}(a: Int): Obj {{", class);
        let _ = writeln!(text, "    val o = Obj({})", class);
        let _ = writeln!(text, "    val a{} = a", class);
        for pair in chain.windows(2) {
            let _ = writeln!(
                text,
                "    val a{} = a{} + {}",
                pair[1], pair[0], program.classes[pair[0]].super_offset
            );
        }
        for level in chain.iter().rev() {
            let _ = writeln!(text, "    o.p{} = a{} * 2 + {}", level, level, level);
            if program.classes[*level].has_string {
                let _ = writeln!(text, "    o.s{} = \"s${{a{}}}\"", level, level);
            }
            for member in &program.classes[*level].members {
                if let Some(stored) = member.stored {
                    let _ = writeln!(
                        text,
                        "    o.v{}_{} = a{} + {}",
                        level, member.key, level, stored
                    );
                }
            }
            if let Some(key) = program.classes[*level].init_call {
                let _ = writeln!(
                    text,
                    "    println(\"C{}.init ${{d_m{}(o, 1)}}\")",
                    level, key
                );
            }
        }
        text.push_str("    return o\n}\n");
    }
    for helper in main.translated_helpers.values() {
        text.push('\n');
        text.push_str(helper);
    }
    text.push_str("\nfun main() {\n");
    for line in &main.translated {
        let _ = writeln!(text, "    {}", line);
    }
    text.push_str("}\n");
    text
}

fn unique_temp_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "prism_hierarchy_programs_{}_{}_{}",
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

/// Runs both forms of the program of `seed`: `Ok` with the number of files of the class form
/// when they behave alike, else what differs.
fn check_seed(seed: u64, root: &Path, cache: &Path) -> Result<usize, String> {
    let (classes, translated) = program(seed);
    let directory = root.join(format!("seed-{}", seed));
    let with_classes = run(&directory.join("classes"), cache, &classes);
    let without = run(
        &directory.join("translated"),
        cache,
        &[("main.prism".to_string(), translated)],
    );
    let describe = |what: &str| {
        format!(
            "seed {}: {}\n  with classes: status {:?}\n{}\n  translated: status {:?}\n{}\n  both programs are under {}",
            seed,
            what,
            with_classes.status,
            indent(&with_classes.stderr),
            without.status,
            indent(&without.stderr),
            directory.display()
        )
    };
    if without.status != Some(0) {
        return Err(describe("the translation does not run"));
    }
    if with_classes.status != Some(0) {
        return Err(describe(
            "the program with classes does not run as its translation",
        ));
    }
    if with_classes.stdout != without.stdout {
        let first = with_classes
            .stdout
            .lines()
            .zip(without.stdout.lines())
            .position(|(a, b)| a != b)
            .unwrap_or_else(|| {
                with_classes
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
    Ok(classes.len())
}

/// What a run of seeds gave.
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
            println!("hierarchy programs: seeds from {} for {} s", first, seconds);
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

/// interfaces-and-inheritance: every program with dispatch behaves as its translation without
/// it (task 7.4).
#[test]
fn hierarchy_programs_behave_as_their_translations() {
    let (seeds, deadline) = seeds_and_deadline();
    let tally = check_seeds(seeds, deadline);
    println!(
        "hierarchy programs: {} programs checked: {} in one file, {} in two, {} in three",
        tally.checked, tally.by_files[0], tally.by_files[1], tally.by_files[2]
    );
    assert!(
        tally.failures.is_empty(),
        "{} of {} programs differ from their translation:\n{}",
        tally.failures.len(),
        tally.checked,
        tally.failures.join("\n")
    );
}

/// One seed, for reproducing a failure: `PRISM_FUZZ_ONE_HIERARCHY=<seed>` prints both forms.
#[test]
fn one_hierarchy_program() {
    let Some(seed) = std::env::var("PRISM_FUZZ_ONE_HIERARCHY")
        .ok()
        .and_then(|seed| seed.parse::<u64>().ok())
    else {
        return;
    };
    let (classes, translated) = program(seed);
    for (name, text) in &classes {
        println!("--- {}\n{}", name, text);
    }
    println!("--- translated\n{}", translated);
    let root = unique_temp_dir("one");
    println!("{:?}", check_seed(seed, &root, &root.join("cache")));
}
