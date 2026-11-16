//! The error paths of a body (D7 and D8 of `error-returns`): for every place an error can
//! arise, the chain of drops that releases exactly what the body holds there, newest first.
//!
//! The **raise sites** of a body, in block order, are its entry (the stack check, before `bb0`
//! runs), every statement and terminator that can raise an inline check's error
//! ([`prism_mir::raise`]), and every call whose callee returns an error word. At a statement or
//! an inline check of a terminator the body holds what may be initialized before it; at a
//! call's error edge, that without the operands the call moved (the callee released them) and
//! without its destination.
//!
//! Each local that needs a drop has at most one **node**: a block that drops it (under its
//! drop flag when it is *flagged*) and continues at its parent's node, down to the block that
//! returns the error. A site enters at the node of the newest local it holds. The nodes are
//! built while the sites are visited, keeping the chain of the last site as a sorted stack:
//!
//! - a local at the top that the site does not hold is popped, so a temporary moved into a
//!   call leaves later chains without a flag;
//! - a local the site holds that is not on the stack is put at its place: pushed when it is
//!   the newest, spliced in otherwise. Splicing adds it to the paths of earlier sites that
//!   passed below it, so it is flagged; a node put back with a new parent adds the nodes
//!   between to earlier paths through it, which are flagged in turn; a node's old parent is
//!   put back first, so that no earlier path loses a node;
//! - a node on the stack that the site may not hold is flagged.
//!
//! So every path only grows, and every node a site's path holds is held there with certainty
//! or flagged; flags are exact, so a flagged node is right for every site. The work per site is
//! a few word operations over the locals plus the nodes that change, linear in sites times
//! locals / 64.

use crate::analyses::{MaybeInitialized, MaybeUninitialized};
use crate::dataflow::Results;
use crate::location::Location;
use crate::move_paths::{Effect, MoveData};
use prism_mir::raise;
use prism_mir::{BlockId, Body, LocalId, LocalKind, TerminatorKind};
use prism_typed_tree::{ArenaId, TypeTable};
use std::collections::BTreeSet;

/// Where an error can arise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum SiteKind {
    /// The body's entry, before `bb0`'s first statement.
    Entry,
    /// Statement `index` of the block, which can raise.
    Statement(usize),
    /// The evaluation of the block's terminator's operands, or a built-in it calls.
    Terminator,
    /// The error edge of the block's call.
    Call,
}

/// A raise site and the local of the node it enters at, `None` for the block that returns the
/// error.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Site {
    pub block: BlockId,
    pub kind: SiteKind,
    pub entry: Option<LocalId>,
}

/// A local's node: the local whose node it continues at (`None`: the block that returns), and
/// whether it drops under the local's flag.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Node {
    pub parent: Option<LocalId>,
    pub flagged: bool,
}

/// The error paths of a body.
pub(crate) struct ErrorPaths {
    pub sites: Vec<Site>,
    /// The node of each local that has one, by local.
    pub nodes: Vec<Option<Node>>,
}

/// Bits over the locals of a body.
#[derive(Clone)]
struct Words(Vec<u64>);

impl Words {
    fn new(count: usize) -> Self {
        Words(vec![0; count.div_ceil(64)])
    }
    fn contains(&self, local: LocalId) -> bool {
        self.0[local.index() / 64] & (1 << (local.index() % 64)) != 0
    }
    fn insert(&mut self, local: LocalId) {
        self.0[local.index() / 64] |= 1 << (local.index() % 64);
    }
    fn remove(&mut self, local: LocalId) {
        self.0[local.index() / 64] &= !(1 << (local.index() % 64));
    }
    /// The locals of the word `word` at `index`, ascending.
    fn locals_of(index: usize, mut word: u64) -> impl Iterator<Item = LocalId> {
        std::iter::from_fn(move || {
            if word == 0 {
                return None;
            }
            let bit = word.trailing_zeros() as usize;
            word &= word - 1;
            Some(LocalId((index * 64 + bit) as u32))
        })
    }
}

/// The words of a set of locals that are not zero, by index, ascending.
type SparseWords = Vec<(usize, u64)>;

/// The chains being built.
struct Chains {
    nodes: Vec<Option<Node>>,
    /// The current chain, oldest first: each local's parent is the one before it.
    stack: BTreeSet<LocalId>,
    on_stack: Words,
    flagged: Words,
}

impl Chains {
    fn flag(&mut self, local: LocalId) {
        if let Some(node) = &mut self.nodes[local.index()] {
            node.flagged = true;
        }
        self.flagged.insert(local);
    }

    /// Puts `local` on the stack at its place, with its old parent first when it has a node,
    /// flagging what this adds to earlier paths and what the site may not hold.
    fn put(&mut self, local: LocalId, certain: &Words) {
        let old = self.nodes[local.index()].map(|node| node.parent);
        if let Some(Some(parent)) = old {
            if !self.on_stack.contains(parent) {
                self.put(parent, certain);
            }
        }
        let below = self.stack.range(..local).next_back().copied();
        let above = self.stack.range(local..).next().copied();
        match old {
            None => {
                self.nodes[local.index()] = Some(Node {
                    parent: below,
                    flagged: false,
                })
            }
            Some(parent) if parent != below => {
                // The nodes between its old parent and its place join the earlier paths that
                // went through it.
                let between: Vec<LocalId> = match parent {
                    Some(parent) => self.stack.range(parent..local).skip(1).copied().collect(),
                    None => self.stack.range(..local).copied().collect(),
                };
                for node in between {
                    self.flag(node);
                }
                if let Some(node) = &mut self.nodes[local.index()] {
                    node.parent = below;
                }
            }
            Some(_) => {}
        }
        if let Some(above) = above {
            // Spliced in below a node: it joins the earlier paths through that node.
            if let Some(node) = &mut self.nodes[above.index()] {
                node.parent = Some(local);
            }
            self.flag(local);
        }
        self.stack.insert(local);
        self.on_stack.insert(local);
        if !certain.contains(local) || self.flagged.contains(local) {
            self.flag(local);
        }
    }

    /// Brings the chain to the site holding `held`, `certain` of them with certainty, and
    /// gives the node the site enters at. `maybe_words` and `certain_words` are scratch sets,
    /// empty on entry and on return.
    ///
    /// The work is the words the site holds locals in plus the words the stack spans, never
    /// the body's locals: a body of thousands of calls, each a site, has many more locals
    /// than any site holds.
    fn visit(
        &mut self,
        held: &[(usize, u64)],
        certain: &[(usize, u64)],
        maybe_words: &mut Words,
        certain_words: &mut Words,
    ) -> Option<LocalId> {
        for (index, word) in held {
            maybe_words.0[*index] = *word;
        }
        for (index, word) in certain {
            certain_words.0[*index] = *word;
        }
        while let Some(top) = self.stack.last().copied() {
            if maybe_words.contains(top) {
                break;
            }
            self.stack.remove(&top);
            self.on_stack.remove(top);
        }
        // What stays below the top and may not be held is a hole.
        if let (Some(low), Some(high)) = (self.stack.first(), self.stack.last()) {
            for index in low.index() / 64..high.index() / 64 + 1 {
                let holes =
                    self.on_stack.0[index] & !certain_words.0[index] & !self.flagged.0[index];
                for local in Words::locals_of(index, holes) {
                    self.flag(local);
                }
            }
        }
        for (index, word) in held {
            let missing = word & !self.on_stack.0[*index];
            for local in Words::locals_of(*index, missing) {
                if !self.on_stack.contains(local) {
                    self.put(local, certain_words);
                }
            }
        }
        for (index, _) in held {
            maybe_words.0[*index] = 0;
        }
        for (index, _) in certain {
            certain_words.0[*index] = 0;
        }
        self.stack.last().copied()
    }
}

/// Whether a local of `body` is on error paths: it needs a drop and is neither a capture (its
/// environment owns it), a drop flag nor an access record.
fn is_candidate(body: &Body, types: &TypeTable, local: LocalId) -> bool {
    let declaration = &body.locals[local];
    !matches!(
        declaration.kind,
        LocalKind::Capture | LocalKind::DropFlag | LocalKind::AccessRecord
    ) && prism_mir::needs_drop(&declaration.ty, types)
}

/// The error paths of `body`, as lowered, from its initialization analyses.
pub(crate) fn error_paths(
    body: &Body,
    types: &TypeTable,
    data: &MoveData,
    maybe: &Results<MaybeInitialized>,
    uninitialized: &Results<MaybeUninitialized>,
) -> ErrorPaths {
    let count = body.locals.len();
    let mut candidates = Words::new(count);
    for local in body.locals.ids() {
        if is_candidate(body, types, local) {
            candidates.insert(local);
        }
    }
    let mut chains = Chains {
        nodes: vec![None; count],
        stack: BTreeSet::new(),
        on_stack: Words::new(count),
        flagged: Words::new(count),
    };
    let mut maybe_cursor = maybe.cursor(body);
    let mut uninitialized_cursor = uninitialized.cursor(body);
    let mut sites = Vec::new();
    let mut maybe_words = Words::new(count);
    let mut certain_words = Words::new(count);
    // The locals the analyses' states say a site holds, and those it holds for certain, by
    // the words they are in: the root path of a local has the local's index.
    let held = |maybe: &crate::dataflow::BitSet,
                uninitialized: &crate::dataflow::BitSet,
                moved: &[LocalId]|
     -> (SparseWords, SparseWords) {
        let mut may = Vec::new();
        let mut certain = Vec::new();
        for (index, word) in maybe.nonzero_words(candidates.0.len()) {
            let mut word = word & candidates.0[index];
            for local in moved {
                if local.index() / 64 == index {
                    word &= !(1 << (local.index() % 64));
                }
            }
            if word == 0 {
                continue;
            }
            may.push((index, word));
            let sure = word & !uninitialized.word(index);
            if sure != 0 {
                certain.push((index, sure));
            }
        }
        (may, certain)
    };
    for (block, data_block) in body.blocks.iter() {
        let terminator = Location::terminator(body, block);
        let mut locations: Vec<(SiteKind, Location)> = Vec::new();
        if block.index() == 0 {
            locations.push((SiteKind::Entry, Location::start(block)));
        }
        for (index, statement) in data_block.statements.iter().enumerate() {
            if raise::statement_raises(body, types, statement) {
                locations.push((
                    SiteKind::Statement(index),
                    Location {
                        block,
                        statement: index,
                    },
                ));
            }
        }
        if raise::terminator_raises(&data_block.terminator) {
            locations.push((SiteKind::Terminator, terminator));
        }
        if let TerminatorKind::Call { callee, .. } = &data_block.terminator.kind {
            if raise::call_has_error_edge(callee) {
                locations.push((SiteKind::Call, terminator));
            }
        }
        let moved: Vec<LocalId> = data
            .effects(terminator)
            .iter()
            .filter_map(|effect| match effect {
                Effect::Move(out) => Some(data.paths[data.moves[*out].path].place.local),
                _ => None,
            })
            .collect();
        let has_call_edge = locations.iter().any(|(kind, _)| *kind == SiteKind::Call);
        for (kind, location) in locations {
            // A call with an error edge moves its operands before it is made: an inline check
            // of its operands raises without them, as the edge does (D8 of `error-returns`).
            let gone: &[LocalId] = match kind {
                SiteKind::Call => &moved,
                SiteKind::Terminator if has_call_edge => &moved,
                _ => &[],
            };
            let (may, certain) = held(
                maybe_cursor.seek(location),
                uninitialized_cursor.seek(location),
                gone,
            );
            let entry = chains.visit(&may, &certain, &mut maybe_words, &mut certain_words);
            sites.push(Site { block, kind, entry });
        }
    }
    ErrorPaths {
        sites,
        nodes: chains.nodes,
    }
}

/// Whether the terminator of `block` is a raise site whose moved operands stay the body's when
/// it raises, so that their flags are cleared after it rather than before: a built-in that
/// checks before it consumes anything.
pub(crate) fn clears_after(body: &Body, block: BlockId) -> bool {
    let terminator = &body.blocks[block].terminator;
    match &terminator.kind {
        TerminatorKind::Call { callee, .. } => {
            !raise::call_has_error_edge(callee) && raise::terminator_raises(terminator)
        }
        _ => false,
    }
}
