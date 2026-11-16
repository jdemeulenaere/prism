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
//! **The translation.** One final class `Obj` holds a tag (the concrete class) and every
//! property of every class as a `var`, zero until written. Each body that a declaration
//! gives is a function `b_<T>_m<k>(o, x)`, each member a dispatcher `d_m<k>(o, x)` that tests
//! the tag and calls the body the generator resolved for that class, a `super` call the body
//! the generator resolved for the supertype, and each constructor a function that writes the
//! properties and runs the `init` blocks level by level from the root, as Kotlin's order
//! says. Tests and casts are the constants the generator computes.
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
}

impl Main {
    fn line(&mut self, classes: String, translated: String) {
        self.classes.push(classes);
        self.translated.push(translated);
    }

    fn helper(&mut self, name: String, text: String) {
        self.helpers.entry(name).or_insert(text);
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
    let _ = writeln!(text, "    public val p{}: Int = a * 2 + {}", index, index);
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
