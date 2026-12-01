//! Flow facts: what a body's tests prove about its stable paths, where the checker stands
//! (`smart-casts`).
//!
//! The type checker is one forward pass over a body. This module keeps, beside it, the facts
//! that hold at the point the pass has reached: which stable paths (`s`, `u.nick`) are known not
//! to be `null`. The checker tells it about every stretch of code that may not run or may not
//! reach what follows (a branch, the right operand of `&&`, a loop body, a lambda), about every
//! test, and about every assignment; it asks, at each read of a place, whether a fact narrows
//! it.
//!
//! - [`Paths`] gives each tested path a [`PathId`] (D1). A body that tests nothing interns
//!   nothing, and each of its reads costs one comparison ([`FlowFacts::is_idle`]).
//! - [`FactList`] is what a condition gives when it is true or false (D2): cells in one arena,
//!   concatenated in constant time.
//! - [`Scoped`] is the implementation the compiler uses (D4 to D8): a fact belongs to the scope
//!   that learned it, and a scope is hidden, kept or ended in one step.
//! - [`Reference`] is the same interface over whole maps copied at every branch (D13). In a
//!   build with debug assertions every [`FlowFacts`] runs both and panics where they disagree,
//!   so every test that checks a body, the fixture corpus included, is a differential test.
//!
//! [`FlowFacts`] is what the checker holds, in its body builder: it forwards each call to both
//! implementations, keeps what the two share (path ids, lists, the lists of the last condition
//! and chain nodes, the narrowed reads of the body) and reports the reads that a loop or a
//! lambda makes impossible (`E4040`).
//!
//! `is` facts (`interfaces-and-inheritance`) enter through [`Fact::types`]. Two things here
//! assume a fact holds one piece of knowledge and must be revisited with them: an entry has one
//! loop depth for all it knows ([`Scoped::assume`]), and the meet of two facts is written whole.

use crate::types::Type;
use prism_ast::Span;
use prism_typed_tree::{DeclarationPath, ExpressionId, LocalId};
use std::collections::HashMap;

/// A stable path that a condition tested or an assignment gave a fact (D1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct PathId(u32);

/// What is known of the value of a path (D2).
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Fact {
    /// The value is not `null`.
    pub(crate) not_null: bool,
    /// Types the value is known to have, none of them implied by another: `is` facts. Empty
    /// until `interfaces-and-inheritance`.
    pub(crate) types: Vec<Type>,
}

impl Fact {
    /// The fact of a path that is not `null`.
    pub(crate) fn not_null() -> Self {
        Self {
            not_null: true,
            types: Vec::new(),
        }
    }

    fn is_empty(&self) -> bool {
        !self.not_null && self.types.is_empty()
    }

    /// What both facts hold: what is known where two paths of control join.
    fn meet(&self, other: &Fact) -> Fact {
        Fact {
            not_null: self.not_null && other.not_null,
            types: self
                .types
                .iter()
                .filter(|ty| other.types.contains(ty))
                .cloned()
                .collect(),
        }
    }

    /// What either fact holds: what is known when both are.
    fn and(&self, other: &Fact) -> Fact {
        let mut types = self.types.clone();
        for ty in &other.types {
            if !types.contains(ty) {
                types.push(ty.clone());
            }
        }
        Fact {
            not_null: self.not_null || other.not_null,
            types,
        }
    }

    /// Whether this fact already says everything `other` says.
    fn implies(&self, other: &Fact) -> bool {
        (self.not_null || !other.not_null) && other.types.iter().all(|ty| self.types.contains(ty))
    }
}

// --- Paths

struct RootData {
    /// The binding at the root, `None` for a top-level value.
    local: Option<LocalId>,
    /// Whether nothing can assign the root or what it refers to: a top-level value, or a `val`
    /// that is not a mutable reference. A fact about it holds inside a lambda and across the
    /// iterations of a loop (D6, D7).
    fixed: bool,
}

/// The ids of the body's tested paths: a root per binding or top-level value, and
/// `(parent, field index)` in one map (D1).
#[derive(Default)]
struct Paths {
    /// The root of each path.
    root: Vec<u32>,
    roots: Vec<RootData>,
    /// The path of each binding, by its id; `NONE` for a binding without one.
    by_local: Vec<u32>,
    by_value: HashMap<DeclarationPath, PathId>,
    fields: HashMap<(PathId, u32), PathId>,
}

const NONE: u32 = u32::MAX;

impl Paths {
    fn local(&self, local: LocalId) -> Option<PathId> {
        match self.by_local.get(local.0 as usize) {
            Some(&id) if id != NONE => Some(PathId(id)),
            _ => None,
        }
    }

    fn new_root(&mut self, local: Option<LocalId>, fixed: bool) -> PathId {
        let id = PathId(self.root.len() as u32);
        self.root.push(self.roots.len() as u32);
        self.roots.push(RootData { local, fixed });
        id
    }

    fn intern_local(&mut self, local: LocalId, fixed: bool) -> PathId {
        if let Some(id) = self.local(local) {
            return id;
        }
        let id = self.new_root(Some(local), fixed);
        let index = local.0 as usize;
        if self.by_local.len() <= index {
            self.by_local.resize(index + 1, NONE);
        }
        self.by_local[index] = id.0;
        id
    }

    fn intern_value(&mut self, value: &DeclarationPath) -> PathId {
        if let Some(&id) = self.by_value.get(value) {
            return id;
        }
        let id = self.new_root(None, true);
        self.by_value.insert(value.clone(), id);
        id
    }

    fn intern_field(&mut self, parent: PathId, index: usize) -> PathId {
        let key = (parent, index as u32);
        if let Some(&id) = self.fields.get(&key) {
            return id;
        }
        let id = PathId(self.root.len() as u32);
        self.root.push(self.root[parent.0 as usize]);
        self.fields.insert(key, id);
        id
    }

    fn root_of(&self, path: PathId) -> u32 {
        self.root[path.0 as usize]
    }

    fn is_fixed(&self, root: u32) -> bool {
        self.roots[root as usize].fixed
    }
}

// --- Lists

/// A list of facts, one per path: what a condition gives when it is true, or when it is
/// false (D2). The cells live in the arena of the body's [`FlowFacts`]; a list is moved, not
/// copied, since concatenation links its cells into another.
#[derive(Debug, Default)]
pub(crate) struct FactList {
    head: u32,
    tail: u32,
}

impl FactList {
    const EMPTY: FactList = FactList { head: 0, tail: 0 };

    pub(crate) fn is_empty(&self) -> bool {
        self.head == 0
    }
}

struct ListCell {
    path: PathId,
    fact: Fact,
    /// What each implementation calls the value the path's root held when the fact was
    /// observed: the scoped pass's epoch, the reference's version. A cell is used only while
    /// the root still holds that value, so that `s != null && clear(&mut s)` proves nothing.
    stamps: [u32; 2],
    /// The next cell, as an index plus one; 0 at the end.
    next: u32,
}

/// What a condition gives (D2).
#[derive(Debug, Default)]
pub(crate) struct Implications {
    pub(crate) when_true: FactList,
    pub(crate) when_false: FactList,
}

impl Implications {
    pub(crate) fn is_empty(&self) -> bool {
        self.when_true.is_empty() && self.when_false.is_empty()
    }

    /// What the negation gives.
    pub(crate) fn negated(self) -> Implications {
        Implications {
            when_true: self.when_false,
            when_false: self.when_true,
        }
    }
}

// --- The scoped implementation

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// The checker is inside the scope.
    Open,
    /// The scope ended, and the statement it belongs to is still being checked: its entries
    /// are hidden from its siblings.
    Aside,
    /// Nothing of the scope holds any more.
    Dead,
}

/// A list of entries of a scope, as cells of one arena: appended to and concatenated in
/// constant time.
#[derive(Debug, Clone, Copy, Default)]
struct EntryList {
    /// Indices plus one into the cells; 0 when empty.
    head: u32,
    tail: u32,
    len: u32,
}

/// A fact written for a path in a scope (D4).
struct Entry {
    path: PathId,
    fact: Fact,
    /// The scope it was written in; its state is that of the scope's union.
    scope: u32,
    /// The entry a read of the path returned when this one was written, which a read returns
    /// while this one's scope is hidden. An index plus one; 0 for none.
    seen: u32,
    /// The entry it was written over on the path's stack.
    below: u32,
    /// The epoch of the path's root when it was written (D5).
    epoch: u32,
    /// The number of loops open when what it knows was established (D6).
    loop_depth: u32,
    /// The number of lambdas open when it was written (D7).
    lambda_depth: u32,
    /// Whether it is in its scope's list of facts about assigned roots.
    in_second: bool,
}

/// An assignment of a root in a scope: the root's epoch there (D5).
struct Write {
    root: u32,
    epoch: u32,
    scope: u32,
    seen: u32,
    below: u32,
    span: Span,
}

#[derive(Default, Clone)]
struct RootState {
    /// The newest write of the root; an index plus one.
    top: u32,
    /// The time of its last assignment, in assignments of the body.
    last_write: u32,
    last_write_span: Span,
    /// The join or loop end that last listed it.
    listed: u32,
}

struct OpenScope {
    facts: u32,
    writes: u32,
    exits: bool,
}

struct ScopedLoop {
    /// The time the loop started at.
    start: u32,
    lambda_depth: u32,
    /// The reads that a fact from before the loop narrowed, with the root of each (D6).
    provisional: Vec<(usize, u32)>,
    /// The writes of the branches that left the loop (D18).
    kept: EntryList,
}

/// A scope that ended, until the statement it belongs to joins or absorbs it.
#[derive(Debug)]
struct ScopedBranch {
    facts: u32,
    writes: u32,
    exits: bool,
}

/// Facts by scopes (D4 to D8). See the module's documentation.
struct Scoped {
    // Union-find over scopes: `parent`, with the state and the lists of a union at its
    // representative. A branch has two scopes, one for its facts and one for its writes.
    parent: Vec<u32>,
    size: Vec<u32>,
    state: Vec<State>,
    /// A facts scope's entries; a writes scope's writes.
    first: Vec<EntryList>,
    /// A facts scope's entries about roots that were assigned on the way to them (D5).
    second: Vec<EntryList>,
    /// `(entry, next cell plus one)`.
    cells: Vec<(u32, u32)>,
    entries: Vec<Entry>,
    writes: Vec<Write>,
    /// The newest entry of each path; an index plus one.
    top: Vec<u32>,
    /// The join that last examined each path.
    examined: Vec<u32>,
    roots: Vec<RootState>,
    open: Vec<OpenScope>,
    loops: Vec<ScopedLoop>,
    lambda_depth: u32,
    next_epoch: u32,
    /// The number of assignments so far.
    clock: u32,
    joins: u32,
    /// Scratch of a join: the facts to write after it.
    results: Vec<(PathId, Fact, u32)>,
    /// Scratch of a join and of a loop's end: roots.
    scratch_roots: Vec<(u32, Span)>,
}

impl Scoped {
    fn new() -> Self {
        Scoped {
            parent: Vec::new(),
            size: Vec::new(),
            state: Vec::new(),
            first: Vec::new(),
            second: Vec::new(),
            cells: Vec::new(),
            entries: Vec::new(),
            writes: Vec::new(),
            top: Vec::new(),
            examined: Vec::new(),
            roots: Vec::new(),
            open: Vec::new(),
            loops: Vec::new(),
            lambda_depth: 0,
            next_epoch: 0,
            clock: 0,
            joins: 0,
            results: Vec::new(),
            scratch_roots: Vec::new(),
        }
    }

    // Scopes.

    fn new_scope(&mut self) -> u32 {
        let id = self.parent.len() as u32;
        self.parent.push(id);
        self.size.push(1);
        self.state.push(State::Open);
        self.first.push(EntryList::default());
        self.second.push(EntryList::default());
        id
    }

    fn find(&mut self, mut scope: u32) -> u32 {
        while self.parent[scope as usize] != scope {
            let grandparent = self.parent[self.parent[scope as usize] as usize];
            self.parent[scope as usize] = grandparent;
            scope = grandparent;
        }
        scope
    }

    fn state_of(&mut self, scope: u32) -> State {
        let scope = self.find(scope);
        self.state[scope as usize]
    }

    /// Merges the scope `child` into `into`: its entries are now `into`'s, in `into`'s state.
    fn union(&mut self, child: u32, into: u32) {
        let (child, into) = (self.find(child), self.find(into));
        if child == into {
            return;
        }
        let state = self.state[into as usize];
        let first = Self::concat(
            &mut self.cells,
            self.first[into as usize],
            self.first[child as usize],
        );
        let second = Self::concat(
            &mut self.cells,
            self.second[into as usize],
            self.second[child as usize],
        );
        let (root, other) = if self.size[child as usize] > self.size[into as usize] {
            (child, into)
        } else {
            (into, child)
        };
        self.parent[other as usize] = root;
        self.size[root as usize] += self.size[other as usize];
        self.state[root as usize] = state;
        self.first[root as usize] = first;
        self.second[root as usize] = second;
    }

    fn concat(cells: &mut [(u32, u32)], a: EntryList, b: EntryList) -> EntryList {
        if a.head == 0 {
            return b;
        }
        if b.head == 0 {
            return a;
        }
        cells[a.tail as usize - 1].1 = b.head;
        EntryList {
            head: a.head,
            tail: b.tail,
            len: a.len + b.len,
        }
    }

    fn append(cells: &mut Vec<(u32, u32)>, list: &mut EntryList, entry: u32) {
        cells.push((entry, 0));
        let cell = cells.len() as u32;
        if list.head == 0 {
            list.head = cell;
        } else {
            cells[list.tail as usize - 1].1 = cell;
        }
        list.tail = cell;
        list.len += 1;
    }

    fn current_facts(&mut self) -> u32 {
        let scope = self.open.last().expect("the body's scope is open").facts;
        self.find(scope)
    }

    fn current_writes(&mut self) -> u32 {
        let scope = self.open.last().expect("the body's scope is open").writes;
        self.find(scope)
    }

    fn open(&mut self) {
        let facts = self.new_scope();
        let writes = self.new_scope();
        self.open.push(OpenScope {
            facts,
            writes,
            exits: false,
        });
    }

    /// Ends the innermost scope. One that exits is dead at once: its facts hold nowhere, and
    /// its writes reach only the code after the loop it may have left, which keeps them (D18).
    fn close(&mut self) -> ScopedBranch {
        let scope = self.open.pop().expect("a scope is open");
        let (facts, writes) = (self.find(scope.facts), self.find(scope.writes));
        if scope.exits {
            self.state[facts as usize] = State::Dead;
            self.state[writes as usize] = State::Dead;
            let lambda_depth = self.lambda_depth;
            let list = std::mem::take(&mut self.first[writes as usize]);
            if let Some(innermost) = self.loops.last_mut() {
                if innermost.lambda_depth == lambda_depth {
                    innermost.kept = Self::concat(&mut self.cells, innermost.kept, list);
                }
            }
        } else {
            self.state[facts as usize] = State::Aside;
            self.state[writes as usize] = State::Aside;
        }
        ScopedBranch {
            facts: scope.facts,
            writes: scope.writes,
            exits: scope.exits,
        }
    }

    /// Ends a scope that may not have run (the right operand of `&&`, a loop body, a lambda):
    /// its facts die, and its writes are those of the scope around it.
    fn absorb(&mut self, branch: ScopedBranch) {
        if branch.exits {
            return;
        }
        let facts = self.find(branch.facts);
        self.state[facts as usize] = State::Dead;
        let writes = self.current_writes();
        self.union(branch.writes, writes);
    }

    fn mark_exit(&mut self) {
        self.open.last_mut().expect("a scope is open").exits = true;
    }

    /// Joins the two branches of one statement into the scope around them (D4).
    fn join(&mut self, paths: &Paths, a: ScopedBranch, b: ScopedBranch) {
        match (a.exits, b.exits) {
            (true, true) => self.mark_exit(),
            (false, true) => self.keep(a),
            (true, false) => self.keep(b),
            (false, false) => self.join_both(paths, a, b),
        }
    }

    /// The only branch that reaches the code after its statement: its facts and writes are
    /// those of the scope around it, in one step.
    fn keep(&mut self, branch: ScopedBranch) {
        let facts = self.current_facts();
        self.union(branch.facts, facts);
        let writes = self.current_writes();
        self.union(branch.writes, writes);
    }

    fn join_both(&mut self, paths: &Paths, a: ScopedBranch, b: ScopedBranch) {
        let (facts_a, facts_b) = (self.find(a.facts), self.find(b.facts));
        let (writes_a, writes_b) = (self.find(a.writes), self.find(b.writes));
        self.joins += 1;
        let join = self.joins;
        let mut results = std::mem::take(&mut self.results);
        results.clear();
        // A fact about a root that nothing assigned holds after the join only if both branches
        // learned it, so the shorter list names every candidate. A fact about an assigned root
        // may meet the fact from before the other branch: each is examined (D5).
        let shorter = if self.first[facts_a as usize].len <= self.first[facts_b as usize].len {
            facts_a
        } else {
            facts_b
        };
        let lists = [
            self.first[shorter as usize],
            self.second[facts_a as usize],
            self.second[facts_b as usize],
        ];
        for list in lists {
            let mut cell = list.head;
            while cell != 0 {
                let (entry, next) = self.cells[cell as usize - 1];
                cell = next;
                let path = self.entries[entry as usize].path;
                if self.examined[path.0 as usize] == join {
                    continue;
                }
                self.examined[path.0 as usize] = join;
                if let Some((fact, depth)) =
                    self.joined(paths, path, facts_a, facts_b, writes_a, writes_b)
                {
                    results.push((path, fact, depth));
                }
            }
        }
        // A root both branches assigned holds a value of neither alone after the join.
        let mut both = std::mem::take(&mut self.scratch_roots);
        both.clear();
        let shorter = if self.first[writes_a as usize].len <= self.first[writes_b as usize].len {
            writes_a
        } else {
            writes_b
        };
        let mut cell = self.first[shorter as usize].head;
        while cell != 0 {
            let (write, next) = self.cells[cell as usize - 1];
            cell = next;
            let root = self.writes[write as usize].root;
            if self.roots[root as usize].listed == join {
                continue;
            }
            self.roots[root as usize].listed = join;
            let (own_a, own_b) = self.own_writes(root, writes_a, writes_b);
            if own_a != 0 && own_b != 0 {
                both.push((root, self.writes[own_b as usize - 1].span));
            }
        }
        self.state[facts_a as usize] = State::Dead;
        self.state[facts_b as usize] = State::Dead;
        let writes = self.current_writes();
        self.union(writes_a, writes);
        let writes = self.current_writes();
        self.union(writes_b, writes);
        for &(root, span) in &both {
            self.new_epoch(root, span);
        }
        self.scratch_roots = both;
        for (path, fact, depth) in results.drain(..) {
            self.write(paths, path, fact, depth);
        }
        self.results = results;
    }

    /// What holds for `path` after the join of the branches `a` and `b`, which are aside: the
    /// meet of what each ends with, its own valid entry or, in a branch that did not assign
    /// the root, the one from before. `None` when a branch ends with nothing, and when both
    /// end with the entry from before, which stands by itself.
    fn joined(
        &mut self,
        paths: &Paths,
        path: PathId,
        facts_a: u32,
        facts_b: u32,
        writes_a: u32,
        writes_b: u32,
    ) -> Option<(Fact, u32)> {
        let (own_a, own_b) = self.own_entries(path, facts_a, facts_b);
        let root = paths.root_of(path);
        let before = match if own_b != 0 { own_b } else { own_a } {
            0 => 0,
            own => self.seen_entry(own - 1),
        };
        // Inside a lambda, a fact from outside holds only if nothing can assign its root (D7).
        let before = match before {
            0 => 0,
            before
                if self.entries[before as usize - 1].lambda_depth < self.lambda_depth
                    && !paths.is_fixed(root) =>
            {
                0
            }
            before => before,
        };
        let (own_write_a, own_write_b) = self.own_writes(root, writes_a, writes_b);
        let epoch_before = match if own_write_b != 0 {
            own_write_b
        } else {
            own_write_a
        } {
            0 => self.epoch(root),
            own => match self.seen_write(own - 1) {
                0 => 0,
                write => self.writes[write as usize - 1].epoch,
            },
        };
        let epoch_of = |writes: &[Write], own: u32| match own {
            0 => epoch_before,
            own => writes[own as usize - 1].epoch,
        };
        let (epoch_a, epoch_b) = (
            epoch_of(&self.writes, own_write_a),
            epoch_of(&self.writes, own_write_b),
        );
        // What a branch ends with: its own entry while the root still holds the value it was
        // written for, else the entry from before if the branch did not assign the root.
        let end = |entries: &[Entry], own: u32, epoch: u32| match own {
            0 if before != 0 && entries[before as usize - 1].epoch == epoch => before,
            0 => 0,
            own if entries[own as usize - 1].epoch == epoch => own,
            _ => 0,
        };
        let (end_a, end_b) = (
            end(&self.entries, own_a, epoch_a),
            end(&self.entries, own_b, epoch_b),
        );
        if end_a == 0 || end_b == 0 || end_a == end_b {
            return None;
        }
        let (entry_a, entry_b) = (
            &self.entries[end_a as usize - 1],
            &self.entries[end_b as usize - 1],
        );
        let fact = entry_a.fact.meet(&entry_b.fact);
        if fact.is_empty() {
            return None;
        }
        let depth = entry_a.loop_depth.min(entry_b.loop_depth);
        // The entry from before says the same and still stands: nothing to write.
        if before != 0 && epoch_a == epoch_before && epoch_b == epoch_before {
            let before = &self.entries[before as usize - 1];
            if before.epoch == epoch_before && before.loop_depth == depth && before.fact == fact {
                return None;
            }
        }
        Some((fact, depth))
    }

    /// The newest entries of `path` written in the branches `a` and `b`, as indices plus one,
    /// 0 for none. Dead entries and those a newer one of their branch shadows leave the stack.
    fn own_entries(&mut self, path: PathId, a: u32, b: u32) -> (u32, u32) {
        let (mut own_a, mut own_b) = (0, 0);
        let mut previous = 0;
        let mut current = self.top[path.0 as usize];
        while current != 0 {
            let entry = &self.entries[current as usize - 1];
            let (scope, below) = (entry.scope, entry.below);
            let scope = self.find(scope);
            let unlink = if self.state[scope as usize] == State::Dead {
                true
            } else if scope == b {
                own_b != 0 || {
                    own_b = current;
                    false
                }
            } else if scope == a {
                own_a != 0 || {
                    own_a = current;
                    false
                }
            } else {
                break;
            };
            if unlink {
                match previous {
                    0 => self.top[path.0 as usize] = below,
                    previous => self.entries[previous as usize - 1].below = below,
                }
            } else {
                previous = current;
            }
            current = below;
        }
        (own_a, own_b)
    }

    /// As [`Self::own_entries`], for the writes of `root`.
    fn own_writes(&mut self, root: u32, a: u32, b: u32) -> (u32, u32) {
        let (mut own_a, mut own_b) = (0, 0);
        let mut previous = 0;
        let mut current = self.root_state(root).top;
        while current != 0 {
            let write = &self.writes[current as usize - 1];
            let (scope, below) = (write.scope, write.below);
            let scope = self.find(scope);
            let unlink = if self.state[scope as usize] == State::Dead {
                true
            } else if scope == b {
                own_b != 0 || {
                    own_b = current;
                    false
                }
            } else if scope == a {
                own_a != 0 || {
                    own_a = current;
                    false
                }
            } else {
                break;
            };
            if unlink {
                match previous {
                    0 => self.roots[root as usize].top = below,
                    previous => self.writes[previous as usize - 1].below = below,
                }
            } else {
                previous = current;
            }
            current = below;
        }
        (own_a, own_b)
    }

    // Entries.

    /// The entry a hidden entry was written over, as seen from an open scope: the first open
    /// one of its `seen` chain, which loses the hidden and dead entries skipped. An index plus
    /// one; 0 for none.
    fn seen_entry(&mut self, entry: u32) -> u32 {
        loop {
            let seen = self.entries[entry as usize].seen;
            if seen == 0 {
                return 0;
            }
            let scope = self.entries[seen as usize - 1].scope;
            if self.state_of(scope) == State::Open {
                return seen;
            }
            self.entries[entry as usize].seen = self.entries[seen as usize - 1].seen;
        }
    }

    fn seen_write(&mut self, write: u32) -> u32 {
        loop {
            let seen = self.writes[write as usize].seen;
            if seen == 0 {
                return 0;
            }
            let scope = self.writes[seen as usize - 1].scope;
            if self.state_of(scope) == State::Open {
                return seen;
            }
            self.writes[write as usize].seen = self.writes[seen as usize - 1].seen;
        }
    }

    /// The entry of `path` the current scope sees, whatever its root holds now: an index plus
    /// one; 0 for none.
    fn visible_entry(&mut self, path: PathId) -> u32 {
        let index = path.0 as usize;
        if self.top.len() <= index {
            self.top.resize(index + 1, 0);
            self.examined.resize(index + 1, 0);
        }
        loop {
            let top = self.top[index];
            if top == 0 {
                return 0;
            }
            let entry = &self.entries[top as usize - 1];
            let (scope, below) = (entry.scope, entry.below);
            match self.state_of(scope) {
                State::Dead => self.top[index] = below,
                State::Open => return top,
                State::Aside => return self.seen_entry(top - 1),
            }
        }
    }

    fn root_state(&mut self, root: u32) -> &mut RootState {
        let index = root as usize;
        if self.roots.len() <= index {
            self.roots.resize(index + 1, RootState::default());
        }
        &mut self.roots[index]
    }

    fn visible_write(&mut self, root: u32) -> u32 {
        loop {
            let top = self.root_state(root).top;
            if top == 0 {
                return 0;
            }
            let write = &self.writes[top as usize - 1];
            let (scope, below) = (write.scope, write.below);
            match self.state_of(scope) {
                State::Dead => self.roots[root as usize].top = below,
                State::Open => return top,
                State::Aside => return self.seen_write(top - 1),
            }
        }
    }

    /// The epoch of `root` in the current scope: 0 until something assigns it.
    fn epoch(&mut self, root: u32) -> u32 {
        match self.visible_write(root) {
            0 => 0,
            write => self.writes[write as usize - 1].epoch,
        }
    }

    /// Gives `root` a fresh epoch in the current scope.
    fn new_epoch(&mut self, root: u32, span: Span) {
        self.next_epoch += 1;
        let epoch = self.next_epoch;
        let visible = self.visible_write(root);
        let current = self.current_writes();
        if visible != 0 {
            let scope = self.writes[visible as usize - 1].scope;
            if self.find(scope) == current {
                let write = &mut self.writes[visible as usize - 1];
                write.epoch = epoch;
                write.span = span;
                return;
            }
        }
        let below = self.root_state(root).top;
        self.writes.push(Write {
            root,
            epoch,
            scope: current,
            seen: visible,
            below,
            span,
        });
        let write = self.writes.len() as u32;
        self.roots[root as usize].top = write;
        Self::append(
            &mut self.cells,
            &mut self.first[current as usize],
            write - 1,
        );
    }

    fn assigned(&mut self, root: u32, span: Span) {
        self.clock += 1;
        let clock = self.clock;
        let state = self.root_state(root);
        state.last_write = clock;
        state.last_write_span = span;
        self.new_epoch(root, span);
    }

    /// Writes `fact` for `path` in the current scope, as established at `depth` loops: over the
    /// scope's own entry, or as a new one.
    fn write(&mut self, paths: &Paths, path: PathId, fact: Fact, depth: u32) {
        let root = paths.root_of(path);
        let epoch = self.epoch(root);
        let visible = self.visible_entry(path);
        let current = self.current_facts();
        let lambda_depth = self.lambda_depth;
        let entry = if visible != 0 && {
            let scope = self.entries[visible as usize - 1].scope;
            self.find(scope) == current
        } {
            let entry = &mut self.entries[visible as usize - 1];
            entry.fact = fact;
            entry.epoch = epoch;
            entry.loop_depth = depth;
            entry.lambda_depth = lambda_depth;
            visible - 1
        } else {
            let below = self.top[path.0 as usize];
            self.entries.push(Entry {
                path,
                fact,
                scope: current,
                seen: visible,
                below,
                epoch,
                loop_depth: depth,
                lambda_depth,
                in_second: false,
            });
            let entry = self.entries.len() as u32;
            self.top[path.0 as usize] = entry;
            Self::append(
                &mut self.cells,
                &mut self.first[current as usize],
                entry - 1,
            );
            entry - 1
        };
        // A fact about a root that was assigned on the way here is examined at every join
        // (D5): the branch beside it may end with the fact from before.
        if !self.entries[entry as usize].in_second && self.visible_write(root) != 0 {
            self.entries[entry as usize].in_second = true;
            Self::append(&mut self.cells, &mut self.second[current as usize], entry);
        }
    }

    /// The entry of `path` that holds here, as an index plus one: the one the scope sees, if its
    /// root still holds the value it was written for and, inside a lambda, if it was written
    /// there or nothing can assign the root (D5, D7).
    fn usable_entry(&mut self, paths: &Paths, path: PathId) -> u32 {
        let visible = self.visible_entry(path);
        if visible == 0 {
            return 0;
        }
        let root = paths.root_of(path);
        let (epoch, lambda_depth) = {
            let entry = &self.entries[visible as usize - 1];
            (entry.epoch, entry.lambda_depth)
        };
        if epoch != self.epoch(root) {
            return 0;
        }
        if lambda_depth < self.lambda_depth && !paths.is_fixed(root) {
            return 0;
        }
        visible
    }

    /// Learns `fact` for `path`. What was known before is kept with it, unless it was
    /// established outside a loop the checker is in and something may assign the root: a test
    /// inside the loop holds on every iteration, which the fact from before does not (D6).
    fn assume(&mut self, paths: &Paths, path: PathId, fact: &Fact) {
        let depth = self.loops.len() as u32;
        let usable = self.usable_entry(paths, path);
        let fixed = paths.is_fixed(paths.root_of(path));
        let base = match usable {
            0 => None,
            usable => {
                let entry = &self.entries[usable as usize - 1];
                (fixed || entry.loop_depth >= depth).then_some(&entry.fact)
            }
        };
        let fact = match base {
            Some(base) if base.implies(fact) => return,
            Some(base) => base.and(fact),
            None => fact.clone(),
        };
        self.write(paths, path, fact, depth);
    }

    /// What is known of `path` here, and the loop that must not assign its root for that to
    /// hold: the outermost loop entered since the fact was established (D6).
    fn read(&mut self, paths: &Paths, path: PathId) -> Option<(Fact, Option<usize>)> {
        let usable = self.usable_entry(paths, path);
        if usable == 0 {
            return None;
        }
        let entry = &self.entries[usable as usize - 1];
        let provisional = (!paths.is_fixed(paths.root_of(path))
            && (entry.loop_depth as usize) < self.loops.len())
        .then_some(entry.loop_depth as usize);
        Some((entry.fact.clone(), provisional))
    }

    // Loops and lambdas.

    fn enter_loop(&mut self) {
        self.loops.push(ScopedLoop {
            start: self.clock,
            lambda_depth: self.lambda_depth,
            provisional: Vec::new(),
            kept: EntryList::default(),
        });
    }

    /// Assigns, in the current scope, each root that a branch leaving the innermost loop
    /// assigned (D18).
    fn flush_kept(&mut self) {
        let Some(innermost) = self.loops.last_mut() else {
            return;
        };
        let kept = std::mem::take(&mut innermost.kept);
        let mut roots = std::mem::take(&mut self.scratch_roots);
        roots.clear();
        self.joins += 1;
        let listing = self.joins;
        let mut cell = kept.head;
        while cell != 0 {
            let (write, next) = self.cells[cell as usize - 1];
            cell = next;
            let write = &self.writes[write as usize];
            let state = &mut self.roots[write.root as usize];
            if state.listed != listing {
                state.listed = listing;
                roots.push((write.root, write.span));
            }
        }
        for &(root, span) in &roots {
            self.new_epoch(root, span);
        }
        self.scratch_roots = roots;
    }

    /// Ends the innermost loop, returning the reads it makes impossible, each with the
    /// assignment that does.
    fn exit_loop(&mut self) -> Vec<(usize, Span)> {
        let mut impossible = Vec::new();
        let Some(innermost) = self.loops.last_mut() else {
            return impossible;
        };
        let start = innermost.start;
        for (read, root) in std::mem::take(&mut innermost.provisional) {
            let state = self.root_state(root);
            if state.last_write > start {
                impossible.push((read, state.last_write_span));
            }
        }
        self.flush_kept();
        self.loops.pop();
        impossible
    }

    fn enter_lambda(&mut self) {
        self.lambda_depth += 1;
        self.open();
    }

    /// Ends a lambda's body: a scope that may run later, or not at all. Its end is reached
    /// however the body leaves.
    fn exit_lambda(&mut self) {
        self.open.last_mut().expect("a scope is open").exits = false;
        let branch = self.close();
        self.absorb(branch);
        self.lambda_depth -= 1;
    }

    /// Finds the newest non-dead write of `root` in `target_scope`, returning its index plus one.
    fn newest_write_in(&mut self, root: u32, target_scope: u32) -> u32 {
        let mut current = self.root_state(root).top;
        while current != 0 {
            let write = &self.writes[current as usize - 1];
            let (scope, below) = (write.scope, write.below);
            let scope = self.find(scope);
            if scope == target_scope {
                return current;
            }
            if self.state[scope as usize] != State::Dead && scope != target_scope {
                // Keep scanning past other `Aside` scopes only until we pass `target_scope`,
                // stopping at an open scope below all aside scopes.
                if self.state[scope as usize] == State::Open {
                    break;
                }
            }
            current = below;
        }
        0
    }

    /// Finds the newest non-dead entry of `path` in `target_scope`, returning its index plus one.
    fn newest_entry_in(&mut self, path: PathId, target_scope: u32) -> u32 {
        let mut current = self.top[path.0 as usize];
        while current != 0 {
            let entry = &self.entries[current as usize - 1];
            let (scope, below) = (entry.scope, entry.below);
            let scope = self.find(scope);
            if scope == target_scope {
                return current;
            }
            if self.state[scope as usize] == State::Open {
                break;
            }
            current = below;
        }
        0
    }

    fn apply_fact(&mut self, paths: &Paths, path: PathId, fact: Fact, depth: u32) {
        let usable = self.usable_entry(paths, path);
        let fixed = paths.is_fixed(paths.root_of(path));
        let base = match usable {
            0 => None,
            usable => {
                let entry = &self.entries[usable as usize - 1];
                (fixed || entry.loop_depth >= depth)
                    .then_some((entry.fact.clone(), entry.loop_depth))
            }
        };
        let (fact, depth) = match base {
            Some((base, _)) if base.implies(&fact) => return,
            Some((base, base_depth)) => (base.and(&fact), base_depth.min(depth)),
            None => (fact, depth),
        };
        self.write(paths, path, fact, depth);
    }

    /// Combines the joined `try`+`catch` branch `tc` with a `finally` block `fin` checked inside
    /// `env` (the pre-`try` state with `try`+`catch` writes invalidated), applying the sequential
    /// result into the enclosing scope.
    fn finish_finally(
        &mut self,
        paths: &Paths,
        tc: Option<ScopedBranch>,
        tc_exits: bool,
        env: ScopedBranch,
        fin: ScopedBranch,
    ) {
        let (facts_env, writes_env) = (self.find(env.facts), self.find(env.writes));
        let (facts_fin, writes_fin) = (self.find(fin.facts), self.find(fin.writes));
        if tc_exits || fin.exits {
            let lambda_depth = self.lambda_depth;
            if let Some(tc) = tc {
                if !tc.exits {
                    let (facts_tc, writes_tc) = (self.find(tc.facts), self.find(tc.writes));
                    self.state[facts_tc as usize] = State::Dead;
                    self.state[writes_tc as usize] = State::Dead;
                    let list = std::mem::take(&mut self.first[writes_tc as usize]);
                    if let Some(innermost) = self.loops.last_mut() {
                        if innermost.lambda_depth == lambda_depth {
                            innermost.kept = Self::concat(&mut self.cells, innermost.kept, list);
                        }
                    }
                }
            }
            self.state[facts_env as usize] = State::Dead;
            self.state[writes_env as usize] = State::Dead;
            if !fin.exits {
                self.state[facts_fin as usize] = State::Dead;
                self.state[writes_fin as usize] = State::Dead;
                let list = std::mem::take(&mut self.first[writes_fin as usize]);
                if let Some(innermost) = self.loops.last_mut() {
                    if innermost.lambda_depth == lambda_depth {
                        innermost.kept = Self::concat(&mut self.cells, innermost.kept, list);
                    }
                }
            }
            self.mark_exit();
            return;
        }

        // Collect `fin`'s own writes and surviving facts before killing `fin` and `env`.
        self.joins += 1;
        let listing = self.joins;
        let mut fin_writes = Vec::new();
        let mut cell = self.first[writes_fin as usize].head;
        while cell != 0 {
            let (write, next) = self.cells[cell as usize - 1];
            cell = next;
            let root = self.writes[write as usize].root;
            if self.roots[root as usize].listed == listing {
                continue;
            }
            self.roots[root as usize].listed = listing;
            let newest = self.newest_write_in(root, writes_fin);
            if newest != 0 {
                let w = &self.writes[newest as usize - 1];
                fin_writes.push((root, w.span, w.epoch));
            }
        }
        let mut fin_facts = Vec::new();
        for list in [
            self.first[facts_fin as usize],
            self.second[facts_fin as usize],
        ] {
            let mut cell = list.head;
            while cell != 0 {
                let (entry, next) = self.cells[cell as usize - 1];
                cell = next;
                let path = self.entries[entry as usize].path;
                if self.examined[path.0 as usize] == listing {
                    continue;
                }
                self.examined[path.0 as usize] = listing;
                let newest = self.newest_entry_in(path, facts_fin);
                if newest == 0 {
                    continue;
                }
                let root = paths.root_of(path);
                let end_epoch =
                    if let Some(&(_, _, epoch)) = fin_writes.iter().find(|&&(r, _, _)| r == root) {
                        epoch
                    } else {
                        let env_w = self.newest_write_in(root, writes_env);
                        if env_w != 0 {
                            self.writes[env_w as usize - 1].epoch
                        } else {
                            self.epoch(root)
                        }
                    };
                let e = &self.entries[newest as usize - 1];
                if e.epoch == end_epoch {
                    fin_facts.push((path, e.fact.clone(), e.loop_depth));
                }
            }
        }

        self.state[facts_fin as usize] = State::Dead;
        self.state[writes_fin as usize] = State::Dead;
        self.state[facts_env as usize] = State::Dead;
        self.state[writes_env as usize] = State::Dead;

        if let Some(tc) = tc {
            self.keep(tc);
        }
        for &(root, span, _) in &fin_writes {
            self.new_epoch(root, span);
        }
        for (path, fact, depth) in fin_facts {
            self.apply_fact(paths, path, fact, depth);
        }
    }
}

// --- The reference implementation

#[derive(Debug, Clone, PartialEq)]
struct ReferenceFact {
    fact: Fact,
    loop_depth: u32,
    /// What wrote it: two facts of one origin are one fact, kept as it is where paths join.
    origin: u32,
}

/// The state of a scope: every fact that holds in it, copied from the scope around it.
#[derive(Debug, Clone, Default)]
struct Frame {
    facts: HashMap<PathId, ReferenceFact>,
    /// The version of each assigned root: which of its assignments it holds the value of.
    versions: HashMap<u32, u32>,
    /// The roots the scope assigned.
    assigned: Vec<u32>,
    exits: bool,
}

struct ReferenceLoop {
    lambda_depth: u32,
    /// Every root assigned inside the loop.
    assigned: Vec<u32>,
    /// The roots assigned by the branches that left the loop.
    kept: Vec<u32>,
    provisional: Vec<(usize, u32)>,
}

/// Facts by copied maps (D13): the same interface as [`Scoped`], with nothing shared between
/// scopes, so that each rule reads as its definition.
struct Reference {
    frames: Vec<Frame>,
    loops: Vec<ReferenceLoop>,
    lambda_depth: u32,
    next: u32,
}

impl Reference {
    fn new() -> Self {
        Reference {
            frames: Vec::new(),
            loops: Vec::new(),
            lambda_depth: 0,
            next: 0,
        }
    }

    fn fresh(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    fn top(&mut self) -> &mut Frame {
        self.frames.last_mut().expect("the body's scope is open")
    }

    fn open(&mut self) {
        let top = self.top();
        let frame = Frame {
            facts: top.facts.clone(),
            versions: top.versions.clone(),
            assigned: Vec::new(),
            exits: false,
        };
        self.frames.push(frame);
    }

    fn close(&mut self) -> Frame {
        let frame = self.frames.pop().expect("a scope is open");
        if frame.exits {
            let lambda_depth = self.lambda_depth;
            if let Some(innermost) = self.loops.last_mut() {
                if innermost.lambda_depth == lambda_depth {
                    innermost.kept.extend(&frame.assigned);
                }
            }
        }
        frame
    }

    fn absorb(&mut self, paths: &Paths, branch: Frame) {
        if branch.exits {
            return;
        }
        let top = self.top();
        for &root in &branch.assigned {
            top.facts.retain(|path, _| paths.root_of(*path) != root);
            top.versions.insert(root, branch.versions[&root]);
            top.assigned.push(root);
        }
    }

    fn mark_exit(&mut self) {
        self.top().exits = true;
    }

    fn join(&mut self, a: Frame, b: Frame) {
        match (a.exits, b.exits) {
            (true, true) => self.mark_exit(),
            (false, true) => self.keep(a),
            (true, false) => self.keep(b),
            (false, false) => {
                let mut facts = HashMap::new();
                for (path, in_a) in &a.facts {
                    let Some(in_b) = b.facts.get(path) else {
                        continue;
                    };
                    if in_a.origin == in_b.origin {
                        facts.insert(*path, in_a.clone());
                        continue;
                    }
                    let fact = in_a.fact.meet(&in_b.fact);
                    if !fact.is_empty() {
                        let origin = self.fresh();
                        facts.insert(
                            *path,
                            ReferenceFact {
                                fact,
                                loop_depth: in_a.loop_depth.min(in_b.loop_depth),
                                origin,
                            },
                        );
                    }
                }
                let mut versions = a.versions.clone();
                for &root in &b.assigned {
                    let version = if a.assigned.contains(&root) {
                        self.fresh()
                    } else {
                        b.versions[&root]
                    };
                    versions.insert(root, version);
                }
                let top = self.top();
                top.facts = facts;
                top.versions = versions;
                top.assigned.extend(a.assigned);
                top.assigned.extend(b.assigned);
            }
        }
    }

    fn keep(&mut self, branch: Frame) {
        let top = self.top();
        top.facts = branch.facts;
        top.versions = branch.versions;
        top.assigned.extend(branch.assigned);
    }

    fn version(&mut self, root: u32) -> u32 {
        self.top().versions.get(&root).copied().unwrap_or(0)
    }

    fn assigned(&mut self, paths: &Paths, root: u32) {
        let version = self.fresh();
        let top = self.top();
        top.facts.retain(|path, _| paths.root_of(*path) != root);
        top.versions.insert(root, version);
        top.assigned.push(root);
        for open in &mut self.loops {
            open.assigned.push(root);
        }
    }

    fn assume(&mut self, paths: &Paths, path: PathId, fact: &Fact) {
        let depth = self.loops.len() as u32;
        let fixed = paths.is_fixed(paths.root_of(path));
        let origin = self.fresh();
        let top = self.top();
        let base = top
            .facts
            .get(&path)
            .filter(|known| fixed || known.loop_depth >= depth);
        let fact = match base {
            Some(base) if base.fact.implies(fact) => return,
            Some(base) => base.fact.and(fact),
            None => fact.clone(),
        };
        top.facts.insert(
            path,
            ReferenceFact {
                fact,
                loop_depth: depth,
                origin,
            },
        );
    }

    fn read(&mut self, paths: &Paths, path: PathId) -> Option<(Fact, Option<usize>)> {
        let loops = self.loops.len();
        let known = self.top().facts.get(&path)?;
        let provisional = (!paths.is_fixed(paths.root_of(path))
            && (known.loop_depth as usize) < loops)
            .then_some(known.loop_depth as usize);
        Some((known.fact.clone(), provisional))
    }

    fn enter_loop(&mut self) {
        self.loops.push(ReferenceLoop {
            lambda_depth: self.lambda_depth,
            assigned: Vec::new(),
            kept: Vec::new(),
            provisional: Vec::new(),
        });
    }

    fn flush_kept(&mut self, paths: &Paths) {
        let Some(innermost) = self.loops.last_mut() else {
            return;
        };
        let mut kept = std::mem::take(&mut innermost.kept);
        kept.sort_unstable();
        kept.dedup();
        for root in kept {
            self.assigned(paths, root);
        }
    }

    fn exit_loop(&mut self, paths: &Paths) -> Vec<usize> {
        let Some(innermost) = self.loops.last() else {
            return Vec::new();
        };
        let impossible = innermost
            .provisional
            .iter()
            .filter(|(_, root)| innermost.assigned.contains(root))
            .map(|(read, _)| *read)
            .collect();
        self.flush_kept(paths);
        self.loops.pop();
        impossible
    }

    fn enter_lambda(&mut self, paths: &Paths) {
        self.lambda_depth += 1;
        self.open();
        // Only what nothing can assign holds when the lambda runs.
        self.top()
            .facts
            .retain(|path, _| paths.is_fixed(paths.root_of(*path)));
    }

    fn exit_lambda(&mut self, paths: &Paths) {
        self.top().exits = false;
        let frame = self.close();
        self.absorb(paths, frame);
        self.lambda_depth -= 1;
    }

    fn apply_fact(&mut self, paths: &Paths, path: PathId, fact: Fact, depth: u32) {
        let fixed = paths.is_fixed(paths.root_of(path));
        let origin = self.fresh();
        let top = self.top();
        let base = top
            .facts
            .get(&path)
            .filter(|known| fixed || known.loop_depth >= depth);
        let (fact, depth) = match base {
            Some(base) if base.fact.implies(&fact) => return,
            Some(base) => (base.fact.and(&fact), base.loop_depth.min(depth)),
            None => (fact, depth),
        };
        top.facts.insert(
            path,
            ReferenceFact {
                fact,
                loop_depth: depth,
                origin,
            },
        );
    }

    fn finish_finally(
        &mut self,
        paths: &Paths,
        tc: Option<Frame>,
        tc_exits: bool,
        env: Frame,
        fin: Frame,
    ) {
        if tc_exits || fin.exits {
            let lambda_depth = self.lambda_depth;
            if let Some(tc) = tc {
                if !tc.exits {
                    if let Some(innermost) = self.loops.last_mut() {
                        if innermost.lambda_depth == lambda_depth {
                            innermost.kept.extend(&tc.assigned);
                        }
                    }
                }
            }
            if !fin.exits {
                if let Some(innermost) = self.loops.last_mut() {
                    if innermost.lambda_depth == lambda_depth {
                        innermost.kept.extend(&fin.assigned);
                    }
                }
            }
            self.mark_exit();
            return;
        }

        let mut fin_writes = fin.assigned;
        fin_writes.sort_unstable();
        fin_writes.dedup();

        let fin_facts: Vec<(PathId, ReferenceFact)> = fin
            .facts
            .into_iter()
            .filter(|(path, rf)| env.facts.get(path).map(|e| e.origin) != Some(rf.origin))
            .collect();

        if let Some(tc) = tc {
            self.keep(tc);
        }
        for root in fin_writes {
            let version = self.fresh();
            let top = self.top();
            top.facts.retain(|path, _| paths.root_of(*path) != root);
            top.versions.insert(root, version);
            top.assigned.push(root);
        }
        for (path, rf) in fin_facts {
            self.apply_fact(paths, path, rf.fact, rf.loop_depth);
        }
    }
}

// --- What the checker holds

/// A scope that ended, until its statement joins or absorbs it.
#[derive(Debug)]
pub(crate) struct Branch {
    /// `None` for a scope that ended while the body was idle: it learned and assigned nothing.
    scoped: Option<ScopedBranch>,
    reference: Option<Box<Frame>>,
    exits: bool,
}

impl Branch {
    /// Whether the scope's end cannot be reached (D8).
    pub(crate) fn exits(&self) -> bool {
        self.exits
    }
}

/// What the checker opened while the body was idle (no path had an id): nothing can be learned
/// or assigned there, so a scope is only counted, with whether its end can be reached, and
/// opened for real if a path gets its id while it is still open.
#[derive(Debug, Clone, Copy)]
enum Pending {
    Scope { exits: bool },
    Loop,
    Lambda,
}

/// Why a read that a fact narrowed is not a smart cast (`E4040`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Impossible {
    /// The loop around the read assigns the local, and the fact is from before the loop.
    Loop,
    /// A lambda assigns the local.
    Lambda,
}

/// A narrowed read of a path rooted at a binding.
struct NarrowedRead {
    node: ExpressionId,
    local: LocalId,
    impossible: Option<(Impossible, Span)>,
}

/// A read that [`FlowFacts::finish`] reports.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ImpossibleRead {
    /// The smart cast node.
    pub(crate) node: ExpressionId,
    pub(crate) local: LocalId,
    pub(crate) reason: Impossible,
    /// The assignment that makes it impossible.
    pub(crate) assignment: Span,
}

/// The facts of the body being checked. See the module's documentation.
pub(crate) struct FlowFacts {
    paths: Paths,
    cells: Vec<ListCell>,
    /// The cell that last named each path, in [`Self::intersect`].
    marks: Vec<u32>,
    scoped: Scoped,
    reference: Option<Reference>,
    /// What the condition nodes built and not yet used give.
    conditions: HashMap<ExpressionId, Implications>,
    /// What is not `null` when a safe navigation is not: its stable receivers.
    chains: HashMap<ExpressionId, FactList>,
    reads: Vec<NarrowedRead>,
    /// The loop each implementation makes the last read provisional in.
    last_read: Option<(Option<usize>, Option<usize>)>,
    /// The bindings a lambda assigns, with the assignment (D7).
    lambda_assigned: HashMap<LocalId, Span>,
    /// The scopes, loops and lambdas opened while the body is idle, outermost first.
    pending: Vec<Pending>,
    /// The body's own scope while it is not opened, with whether its end cannot be reached:
    /// a body that tests nothing never opens it, so the pass allocates nothing for it (D23).
    /// `None` once the first path has its id.
    unopened: Option<bool>,
    /// Active write logs for enclosing `try` (and `try`+`catch` before `finally`) regions:
    /// empty when outside any `try`, so bodies without `try` pay nothing.
    write_logs: Vec<Vec<(LocalId, Span)>>,
}

impl Default for FlowFacts {
    fn default() -> Self {
        Self::new()
    }
}

impl FlowFacts {
    pub(crate) fn new() -> Self {
        Self::with_reference(cfg!(debug_assertions))
    }

    fn with_reference(reference: bool) -> Self {
        FlowFacts {
            paths: Paths::default(),
            cells: Vec::new(),
            marks: Vec::new(),
            scoped: Scoped::new(),
            reference: reference.then(Reference::new),
            conditions: HashMap::new(),
            chains: HashMap::new(),
            reads: Vec::new(),
            last_read: None,
            lambda_assigned: HashMap::new(),
            pending: Vec::new(),
            unopened: Some(false),
            write_logs: Vec::new(),
        }
    }

    /// Whether no path of the body has an id: nothing was tested, so nothing is narrowed.
    pub(crate) fn is_idle(&self) -> bool {
        self.paths.root.is_empty()
    }

    // Paths.

    pub(crate) fn local_path(&self, local: LocalId) -> Option<PathId> {
        self.paths.local(local)
    }

    /// The path of the binding `local`; `fixed` says that nothing can assign it or what it
    /// refers to.
    pub(crate) fn intern_local(&mut self, local: LocalId, fixed: bool) -> PathId {
        self.materialize();
        self.paths.intern_local(local, fixed)
    }

    pub(crate) fn value_path(&self, value: &DeclarationPath) -> Option<PathId> {
        self.paths.by_value.get(value).copied()
    }

    pub(crate) fn intern_value(&mut self, value: &DeclarationPath) -> PathId {
        self.materialize();
        self.paths.intern_value(value)
    }

    pub(crate) fn field_path(&self, parent: PathId, index: usize) -> Option<PathId> {
        self.paths.fields.get(&(parent, index as u32)).copied()
    }

    pub(crate) fn intern_field(&mut self, parent: PathId, index: usize) -> PathId {
        self.paths.intern_field(parent, index)
    }

    // Lists.

    /// The list of one fact, observed now.
    pub(crate) fn list_of(&mut self, path: PathId, fact: Fact) -> FactList {
        let root = self.paths.root_of(path);
        let stamps = [
            self.scoped.epoch(root),
            match &mut self.reference {
                Some(reference) => reference.version(root),
                None => 0,
            },
        ];
        self.push_cell(path, fact, stamps)
    }

    fn push_cell(&mut self, path: PathId, fact: Fact, stamps: [u32; 2]) -> FactList {
        self.cells.push(ListCell {
            path,
            fact,
            stamps,
            next: 0,
        });
        let cell = self.cells.len() as u32;
        FactList {
            head: cell,
            tail: cell,
        }
    }

    /// Both lists as one.
    pub(crate) fn concat(&mut self, a: FactList, b: FactList) -> FactList {
        if a.is_empty() {
            return b;
        }
        if b.is_empty() {
            return a;
        }
        self.cells[a.tail as usize - 1].next = b.head;
        FactList {
            head: a.head,
            tail: b.tail,
        }
    }

    /// A copy of `list`, each fact as it was observed: for a value read once and tested more
    /// than once, as the subject of a `when` is by each of its branches (D9). A branch checked
    /// after something assigned the subject's root learns nothing from the copy.
    pub(crate) fn duplicate(&mut self, list: &FactList) -> FactList {
        let mut copy = FactList::EMPTY;
        let mut cell = list.head;
        while cell != 0 {
            let (path, fact, stamps, next) = {
                let cell = &self.cells[cell as usize - 1];
                (cell.path, cell.fact.clone(), cell.stamps, cell.next)
            };
            let one = self.push_cell(path, fact, stamps);
            copy = self.concat(copy, one);
            cell = next;
        }
        copy
    }

    /// The facts both lists give: what holds whichever of two outcomes happened, `earlier`
    /// being the list of the outcome decided first. A fact is kept only if each root still holds
    /// the value both tests observed: on the path of `earlier`, the rest of the condition did
    /// not run, so a fact that something assigned since proves nothing
    /// (`(s == null || clear(&mut s)) && s == null`, when false).
    pub(crate) fn intersect(&mut self, earlier: FactList, later: FactList) -> FactList {
        if earlier.is_empty() || later.is_empty() {
            return FactList::EMPTY;
        }
        if self.marks.len() < self.paths.root.len() {
            self.marks.resize(self.paths.root.len(), 0);
        }
        let mut cell = earlier.head;
        while cell != 0 {
            let (path, next) = {
                let cell = &self.cells[cell as usize - 1];
                (cell.path, cell.next)
            };
            if self.is_current(cell) {
                // Two cells of one list for a path say both facts.
                let previous = self.marks[path.0 as usize];
                if previous != 0 {
                    let fact = self.cells[previous as usize - 1].fact.clone();
                    let merged = self.cells[cell as usize - 1].fact.and(&fact);
                    self.cells[cell as usize - 1].fact = merged;
                }
                self.marks[path.0 as usize] = cell;
            }
            cell = next;
        }
        let mut result = FactList::EMPTY;
        let mut cell = later.head;
        while cell != 0 {
            let (path, next) = {
                let cell = &self.cells[cell as usize - 1];
                (cell.path, cell.next)
            };
            let mark = self.marks[path.0 as usize];
            if mark != 0 && self.is_current(cell) {
                let fact = self.cells[mark as usize - 1]
                    .fact
                    .meet(&self.cells[cell as usize - 1].fact);
                if !fact.is_empty() {
                    let stamps = self.cells[cell as usize - 1].stamps;
                    let one = self.push_cell(path, fact, stamps);
                    result = self.concat(result, one);
                }
            }
            cell = next;
        }
        // The marks of this intersection must not be read by the next one.
        let mut cell = earlier.head;
        while cell != 0 {
            let path = self.cells[cell as usize - 1].path;
            self.marks[path.0 as usize] = 0;
            cell = self.cells[cell as usize - 1].next;
        }
        result
    }

    /// Whether the root of the cell `cell` still holds the value its fact was observed on.
    fn is_current(&mut self, cell: u32) -> bool {
        let (path, stamps) = {
            let cell = &self.cells[cell as usize - 1];
            (cell.path, cell.stamps)
        };
        let root = self.paths.root_of(path);
        let current = stamps[0] == self.scoped.epoch(root);
        let expected = self
            .reference
            .as_mut()
            .map(|reference| stamps[1] == reference.version(root));
        if let Some(expected) = expected {
            self.check(
                current == expected,
                "a fact of a condition is stale for one implementation only",
            );
        }
        current
    }

    /// Records what the condition node `node` gives, for the expression that uses it.
    pub(crate) fn set_condition(&mut self, node: ExpressionId, implications: Implications) {
        if !implications.is_empty() {
            self.conditions.insert(node, implications);
        }
    }

    /// What the condition node `node` gives, if it gives anything.
    pub(crate) fn take_condition(&mut self, node: ExpressionId) -> Implications {
        if self.conditions.is_empty() {
            return Implications::default();
        }
        self.conditions.remove(&node).unwrap_or_default()
    }

    /// What the condition node `node` gives when false, left with the node for the expression
    /// that uses it: a view of that list for what is checked meanwhile and runs only when the
    /// condition is false, the next condition of a `when` branch (D9). A view is only assumed.
    pub(crate) fn condition_when_false(&self, node: ExpressionId) -> FactList {
        match self.conditions.get(&node) {
            Some(implications) => FactList {
                head: implications.when_false.head,
                tail: implications.when_false.tail,
            },
            None => FactList::EMPTY,
        }
    }

    /// Records what is not `null` when the safe navigation `node` is not.
    pub(crate) fn set_chain(&mut self, node: ExpressionId, receivers: FactList) {
        if !receivers.is_empty() {
            self.chains.insert(node, receivers);
        }
    }

    pub(crate) fn take_chain(&mut self, node: ExpressionId) -> FactList {
        if self.chains.is_empty() {
            return FactList::EMPTY;
        }
        self.chains.remove(&node).unwrap_or_default()
    }

    // Scopes.

    /// Opens for real what was opened while the body was idle, before the first path gets
    /// its id.
    fn materialize(&mut self) {
        if let Some(exits) = self.unopened.take() {
            self.scoped.open();
            if let Some(reference) = &mut self.reference {
                reference.frames.push(Frame::default());
            }
            if exits {
                self.mark_scope_exit();
            }
        }
        if self.pending.is_empty() {
            return;
        }
        for pending in std::mem::take(&mut self.pending) {
            match pending {
                Pending::Scope { exits } => {
                    self.open_scope();
                    if exits {
                        self.mark_scope_exit();
                    }
                }
                Pending::Loop => self.open_loop(),
                Pending::Lambda => self.open_lambda(),
            }
        }
    }

    fn open_scope(&mut self) {
        self.scoped.open();
        if let Some(reference) = &mut self.reference {
            reference.open();
        }
    }

    fn close_scope(&mut self) -> Branch {
        let scoped = self.scoped.close();
        Branch {
            exits: scoped.exits,
            scoped: Some(scoped),
            reference: self
                .reference
                .as_mut()
                .map(|reference| Box::new(reference.close())),
        }
    }

    fn mark_scope_exit(&mut self) {
        self.scoped.mark_exit();
        if let Some(reference) = &mut self.reference {
            reference.mark_exit();
        }
    }

    fn open_loop(&mut self) {
        self.scoped.enter_loop();
        if let Some(reference) = &mut self.reference {
            reference.enter_loop();
        }
    }

    fn open_lambda(&mut self) {
        self.scoped.enter_lambda();
        if let Some(reference) = &mut self.reference {
            reference.enter_lambda(&self.paths);
        }
    }

    /// The scope a branch that ended while the body was idle would have been: one that
    /// learned and assigned nothing.
    fn realized(&mut self, branch: Branch) -> Branch {
        if branch.scoped.is_some() {
            return branch;
        }
        self.open_scope();
        if branch.exits {
            self.mark_scope_exit();
        }
        self.close_scope()
    }

    /// Opens a scope: a stretch of code that may not run, or may not reach what follows.
    pub(crate) fn open(&mut self) {
        if self.is_idle() {
            self.pending.push(Pending::Scope { exits: false });
            return;
        }
        self.open_scope();
    }

    /// Ends the innermost scope, for its statement to join or absorb.
    pub(crate) fn close(&mut self) -> Branch {
        if self.is_idle() {
            let exits = match self.pending.pop() {
                Some(Pending::Scope { exits }) => exits,
                other => panic!("internal error: a scope ends where {:?} is open", other),
            };
            return Branch {
                scoped: None,
                reference: None,
                exits,
            };
        }
        self.close_scope()
    }

    /// Joins the two branches of one statement: after it holds what holds at the end of every
    /// branch that reaches it (D4).
    pub(crate) fn join(&mut self, a: Branch, b: Branch) {
        if self.is_idle() {
            // Neither learned anything: only whether the code after them can be reached.
            if a.exits && b.exits {
                self.mark_exit();
            }
            return;
        }
        let (a, b) = (self.realized(a), self.realized(b));
        if let (Some(a), Some(b)) = (a.scoped, b.scoped) {
            self.scoped.join(&self.paths, a, b);
        }
        if let (Some(reference), Some(a), Some(b)) = (&mut self.reference, a.reference, b.reference)
        {
            reference.join(*a, *b);
        }
    }

    /// Ends a scope that may not have run: what it learned holds nowhere, and what it assigned
    /// may have been assigned (D8).
    pub(crate) fn absorb(&mut self, branch: Branch) {
        let Some(scoped) = branch.scoped else {
            return;
        };
        self.scoped.absorb(scoped);
        if let (Some(reference), Some(frame)) = (&mut self.reference, branch.reference) {
            reference.absorb(&self.paths, *frame);
        }
    }

    /// Learns the facts of `list` in the current scope, those whose root still holds the value
    /// they were observed on.
    pub(crate) fn assume(&mut self, list: &FactList) {
        let mut cell = list.head;
        while cell != 0 {
            let (path, next) = {
                let cell = &self.cells[cell as usize - 1];
                (cell.path, cell.next)
            };
            if self.is_current(cell) {
                let fact = &self.cells[cell as usize - 1].fact;
                self.scoped.assume(&self.paths, path, fact);
                if let Some(reference) = &mut self.reference {
                    reference.assume(&self.paths, path, fact);
                }
            }
            cell = next;
        }
    }

    /// The facts of `list` whose root still holds the value they were observed on: what a
    /// loop's condition gives when false, kept from the end of the condition, where it holds, to
    /// the end of the loop, where [`Self::assume_now`] learns it.
    pub(crate) fn retain_current(&mut self, list: FactList) -> FactList {
        let mut kept = FactList::EMPTY;
        let mut cell = list.head;
        while cell != 0 {
            let next = self.cells[cell as usize - 1].next;
            if self.is_current(cell) {
                self.cells[cell as usize - 1].next = 0;
                let one = FactList {
                    head: cell,
                    tail: cell,
                };
                kept = self.concat(kept, one);
            }
            cell = next;
        }
        kept
    }

    /// Learns the facts of `list` in the current scope, whatever was assigned since they were
    /// observed: the caller knows that they hold here. After a loop that no `break` leaves, its
    /// condition was false the last time it ran, however often the body assigned what it tests
    /// (D6).
    pub(crate) fn assume_now(&mut self, list: &FactList) {
        let mut cell = list.head;
        while cell != 0 {
            let (path, next) = {
                let cell = &self.cells[cell as usize - 1];
                (cell.path, cell.next)
            };
            let fact = &self.cells[cell as usize - 1].fact;
            self.scoped.assume(&self.paths, path, fact);
            if let Some(reference) = &mut self.reference {
                reference.assume(&self.paths, path, fact);
            }
            cell = next;
        }
    }

    /// Says that the end of the current scope cannot be reached (D8).
    pub(crate) fn mark_exit(&mut self) {
        // The innermost scope opened while idle, if any: a lambda's end is always reached.
        for pending in self.pending.iter_mut().rev() {
            match pending {
                Pending::Scope { exits } => {
                    *exits = true;
                    return;
                }
                Pending::Lambda => return,
                Pending::Loop => {}
            }
        }
        if let Some(exits) = &mut self.unopened {
            *exits = true;
            return;
        }
        self.mark_scope_exit();
    }

    pub(crate) fn enter_loop(&mut self) {
        if self.is_idle() {
            self.pending.push(Pending::Loop);
            return;
        }
        self.open_loop();
    }

    /// Makes the writes of the branches that left the innermost loop visible here: the
    /// condition of a `do`/`while` that a `continue` reaches.
    pub(crate) fn flush_kept(&mut self) {
        if self.is_idle() {
            return;
        }
        self.scoped.flush_kept();
        if let Some(reference) = &mut self.reference {
            reference.flush_kept(&self.paths);
        }
    }

    /// Ends the innermost loop: the reads that a fact from before it narrowed are impossible
    /// if the loop assigns their local (D6).
    pub(crate) fn exit_loop(&mut self) {
        if self.is_idle() {
            let ended = self.pending.pop();
            debug_assert!(matches!(ended, Some(Pending::Loop)), "{:?}", ended);
            return;
        }
        let mut impossible = self.scoped.exit_loop();
        impossible.sort_by_key(|(read, _)| *read);
        let expected = self.reference.as_mut().map(|reference| {
            let mut expected = reference.exit_loop(&self.paths);
            expected.sort_unstable();
            expected
        });
        if let Some(expected) = expected {
            let found: Vec<usize> = impossible.iter().map(|(read, _)| *read).collect();
            self.check(
                found == expected,
                "the reads a loop makes impossible differ",
            );
        }
        for (read, span) in impossible {
            let read = &mut self.reads[read];
            if read.impossible.is_none() {
                read.impossible = Some((Impossible::Loop, span));
            }
        }
    }

    pub(crate) fn enter_lambda(&mut self) {
        if self.is_idle() {
            self.pending.push(Pending::Lambda);
            return;
        }
        self.open_lambda();
    }

    pub(crate) fn exit_lambda(&mut self) {
        if self.is_idle() {
            let ended = self.pending.pop();
            debug_assert!(matches!(ended, Some(Pending::Lambda)), "{:?}", ended);
            return;
        }
        self.scoped.exit_lambda();
        if let Some(reference) = &mut self.reference {
            reference.exit_lambda(&self.paths);
        }
    }

    // Reads and writes.

    /// What is known of `path` here. A read that this narrows must then be recorded with
    /// [`Self::narrowed`].
    pub(crate) fn read(&mut self, path: PathId) -> Option<Fact> {
        let scoped = self.scoped.read(&self.paths, path);
        let reference = self
            .reference
            .as_mut()
            .map(|reference| reference.read(&self.paths, path));
        if let Some(reference) = &reference {
            self.check(
                scoped.as_ref().map(|(fact, _)| fact) == reference.as_ref().map(|(fact, _)| fact),
                "a read is narrowed by one implementation only",
            );
            self.check(
                scoped.as_ref().map(|(_, loop_)| loop_)
                    == reference.as_ref().map(|(_, loop_)| loop_),
                "a read is provisional in different loops",
            );
        }
        let (fact, provisional) = scoped?;
        self.last_read = Some((
            provisional,
            reference.flatten().and_then(|(_, provisional)| provisional),
        ));
        Some(fact)
    }

    /// Whether a fact makes `path` not `null` here: asked of a smart cast built earlier whose
    /// place is evaluated only now, after code checked since (the target of an assignment
    /// after its value, an indexed list after its index).
    pub(crate) fn still_narrows(&mut self, path: PathId) -> bool {
        let scoped = self
            .scoped
            .read(&self.paths, path)
            .is_some_and(|(fact, _)| fact.not_null);
        let reference = self.reference.as_mut().map(|reference| {
            reference
                .read(&self.paths, path)
                .is_some_and(|(fact, _)| fact.not_null)
        });
        if let Some(reference) = reference {
            self.check(
                scoped == reference,
                "a fact still holds for one implementation only",
            );
        }
        scoped
    }

    /// Whether a fact makes `path` not `null` here whatever the rest of a loop around it
    /// does: one that is not from before a loop the checker is in. The node `node` reads the
    /// path at its declared type and hands that fact to the binding it is assigned to (D29),
    /// so the read is recorded as one that used the fact: a lambda that assigns the path's
    /// binding makes it impossible, as it does a narrowed read (D7).
    pub(crate) fn carries(&mut self, path: PathId, node: ExpressionId) -> bool {
        let Some(fact) = self.read(path) else {
            return false;
        };
        let provisional = self.last_read.take().unwrap_or((None, None));
        if !fact.not_null || provisional.0.is_some() {
            return false;
        }
        let root = self.paths.root_of(path);
        if let Some(local) = self.paths.roots[root as usize].local {
            self.reads.push(NarrowedRead {
                node,
                local,
                impossible: None,
            });
        }
        true
    }

    /// Whether a lambda the binding `local` is declared outside of was seen assigning it.
    pub(crate) fn is_assigned_in_lambda(&self, local: LocalId) -> bool {
        self.lambda_assigned.contains_key(&local)
    }

    /// Where the root of `path` was last assigned, if it was.
    pub(crate) fn last_assignment(&mut self, path: PathId) -> Option<Span> {
        let root = self.paths.root_of(path);
        let state = self.scoped.root_state(root);
        (state.last_write != 0).then_some(state.last_write_span)
    }

    /// Records that the read of `path` by the smart cast `node` was narrowed by the fact
    /// [`Self::read`] just returned.
    pub(crate) fn narrowed(&mut self, path: PathId, node: ExpressionId) {
        let provisional = self.last_read.take().unwrap_or((None, None));
        let root = self.paths.root_of(path);
        let Some(local) = self.paths.roots[root as usize].local else {
            return;
        };
        let read = self.reads.len();
        self.reads.push(NarrowedRead {
            node,
            local,
            impossible: None,
        });
        if let Some(open) = provisional.0 {
            self.scoped.loops[open].provisional.push((read, root));
        }
        if let (Some(reference), Some(open)) = (&mut self.reference, provisional.1) {
            reference.loops[open].provisional.push((read, root));
        }
    }

    /// Starts recording all local assignments (including inside exiting branches) until the
    /// matching [`Self::pop_write_log`]. Used by `try`/`catch`/`finally`.
    pub(crate) fn push_write_log(&mut self) {
        self.write_logs.push(Vec::new());
    }

    /// Stops recording local assignments and returns the writes recorded since the matching
    /// [`Self::push_write_log`].
    pub(crate) fn pop_write_log(&mut self) -> Vec<(LocalId, Span)> {
        self.write_logs
            .pop()
            .expect("internal error: pop_write_log without matching push_write_log")
    }

    /// Invalidates pre-existing facts for every binding in `writes` in the current scope
    /// without re-recording into outer write logs or `lambda_assigned`.
    pub(crate) fn replay_writes(&mut self, writes: &[(LocalId, Span)]) {
        if self.is_idle() || writes.is_empty() {
            return;
        }
        let mut seen = Vec::new();
        for &(local, span) in writes {
            if seen.contains(&local) {
                continue;
            }
            seen.push(local);
            let Some(path) = self.paths.local(local) else {
                continue;
            };
            let root = self.paths.root_of(path);
            self.scoped.assigned(root, span);
            if let Some(reference) = &mut self.reference {
                reference.assigned(&self.paths, root);
            }
        }
    }

    /// Combines `tc` (joined `try`+`catch` branch) with `fin` (`finally` checked inside `env`),
    /// leaving the enclosing scope with the post-`finally` facts and writes.
    pub(crate) fn finish_finally(&mut self, tc: Branch, env: Branch, fin: Branch) {
        if self.is_idle() {
            if tc.exits || fin.exits {
                self.mark_exit();
            }
            return;
        }
        let tc_exits = tc.exits;
        let env = self.realized(env);
        let fin = self.realized(fin);
        if let (Some(env_s), Some(fin_s)) = (env.scoped, fin.scoped) {
            self.scoped
                .finish_finally(&self.paths, tc.scoped, tc_exits, env_s, fin_s);
        }
        if let (Some(reference), Some(env_r), Some(fin_r)) =
            (&mut self.reference, env.reference, fin.reference)
        {
            reference.finish_finally(
                &self.paths,
                tc.reference.map(|b| *b),
                tc_exits,
                *env_r,
                *fin_r,
            );
        }
    }

    /// Says that the binding `local` is assigned, or that what it holds may be replaced through
    /// it, at `span` (D5, D17): every fact of a path that starts at it ends. `in_lambda` says
    /// that a lambda the binding is declared outside of does it (D7).
    pub(crate) fn assigned(&mut self, local: LocalId, span: Span, in_lambda: bool) {
        for log in &mut self.write_logs {
            log.push((local, span));
        }
        if in_lambda {
            self.lambda_assigned.entry(local).or_insert(span);
        }
        let Some(path) = self.paths.local(local) else {
            return;
        };
        let root = self.paths.root_of(path);
        self.scoped.assigned(root, span);
        if let Some(reference) = &mut self.reference {
            reference.assigned(&self.paths, root);
        }
    }

    /// Ends the body: the reads that are not smart casts after all, in the order they were
    /// made, each reported once.
    pub(crate) fn finish(&mut self) -> Vec<ImpossibleRead> {
        let mut impossible = Vec::new();
        for read in &self.reads {
            let reason = read.impossible.or_else(|| {
                self.lambda_assigned
                    .get(&read.local)
                    .map(|span| (Impossible::Lambda, *span))
            });
            if let Some((reason, assignment)) = reason {
                impossible.push(ImpossibleRead {
                    node: read.node,
                    local: read.local,
                    reason,
                    assignment,
                });
            }
        }
        impossible
    }

    /// Whether the body's own scope alone is open, as it must be when the body ends.
    pub(crate) fn is_balanced(&self) -> bool {
        self.pending.is_empty()
            && (self.unopened.is_some() || self.scoped.open.len() == 1)
            && self.scoped.loops.is_empty()
            && self.scoped.lambda_depth == 0
            && self.write_logs.is_empty()
    }

    /// The differential test (D13): the two implementations agree, or this is a bug in one of
    /// them, which may be a read of a payload that is not there.
    fn check(&self, agree: bool, what: &str) {
        assert!(
            agree,
            "internal error: the flow pass and its reference disagree: {}",
            what
        );
    }
}

#[cfg(test)]
mod tests;
