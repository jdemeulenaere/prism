//! Node records (D10 of `ui-toolkit`): a node's kind, links, properties, decoded modifier
//! chain with the handler entries it holds, and layout state.

use crate::geometry::{Constraints, Rect, Size};
use crate::handle::{HandlerId, NodeId};
use crate::modifier::Element;
use crate::properties::{Alignment, Arrangement, Color, TextStyle};
use prism_runtime::SharedString;

/// The kinds of nodes, by the codes of `/prism/compose/ui` (D3). The window root, 0, is no
/// composable's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Window = 0,
    Column = 1,
    Row = 2,
    Box = 3,
    Text = 4,
    Spacer = 5,
    TextField = 6,
    /// A user layout of `Layout` (D10 of `layout-primitive`).
    Layout = 7,
}

impl NodeKind {
    /// The kind a composable creates with `code`; the window's code is not one.
    pub fn from_code(code: i64) -> Option<NodeKind> {
        Some(match code {
            1 => NodeKind::Column,
            2 => NodeKind::Row,
            3 => NodeKind::Box,
            4 => NodeKind::Text,
            5 => NodeKind::Spacer,
            6 => NodeKind::TextField,
            7 => NodeKind::Layout,
            _ => return None,
        })
    }

    /// The name dumps print.
    pub fn name(self) -> &'static str {
        match self {
            NodeKind::Window => "window",
            NodeKind::Column => "column",
            NodeKind::Row => "row",
            NodeKind::Box => "box",
            NodeKind::Text => "text",
            NodeKind::Spacer => "spacer",
            NodeKind::TextField => "textfield",
            NodeKind::Layout => "layout",
        }
    }

    /// Whether a node of this kind has its content measured by its measure policy: columns,
    /// rows, boxes, spacers and user layouts (D10 of `layout-primitive`). Texts, text fields
    /// and the window are measured natively.
    pub fn has_policy(self) -> bool {
        matches!(
            self,
            NodeKind::Column | NodeKind::Row | NodeKind::Box | NodeKind::Spacer | NodeKind::Layout
        )
    }

    /// The arrangement a node of this kind has until its composable sets one.
    pub fn default_arrangement(self) -> Arrangement {
        match self {
            NodeKind::Row => Arrangement::Start,
            _ => Arrangement::Top,
        }
    }

    /// The alignment a node of this kind has until its composable sets one.
    pub fn default_alignment(self) -> Alignment {
        match self {
            NodeKind::Column => Alignment::START,
            NodeKind::Row => Alignment::TOP,
            _ => Alignment::TOP_START,
        }
    }
}

/// A node's text (D18 of `strings-as-objects`): a share of a string object, which the node
/// holds as any holder does, and, for a text that holds a lone surrogate and so cannot be lent
/// as Rust text, a copy of it with U+FFFD for each, which measurement, drawing and dumps read.
/// Text shaping counts and advances by scalar value; only the program sees units.
#[derive(Debug)]
pub struct NodeText {
    string: SharedString,
    /// Owned for `text` to point into, when the string holds a lone surrogate.
    #[allow(dead_code)]
    replaced: Option<Box<str>>,
    /// The text measurement and drawing read: the string's own bytes, or `replaced`. Both stay
    /// where they are for as long as this value holds them, wherever it moves.
    text: *const str,
}

impl NodeText {
    /// The empty text, the runtime's static empty string.
    pub fn empty() -> NodeText {
        NodeText::new("")
    }

    /// A new string holding `text`.
    pub fn new(text: &str) -> NodeText {
        NodeText::shared(SharedString::new(text))
    }

    /// The text of the string `string`, which the node now holds a reference to.
    pub fn shared(string: SharedString) -> NodeText {
        let replaced = match string.view().as_str() {
            Some(_) => None,
            None => Some(string.to_text().into_owned().into_boxed_str()),
        };
        let text: *const str = match &replaced {
            Some(text) => &**text,
            None => string
                .view()
                .as_str()
                .expect("a string without a lone surrogate is UTF-8"),
        };
        NodeText {
            string,
            replaced,
            text,
        }
    }

    pub fn as_str(&self) -> &str {
        // SAFETY: `text` points at the string's bytes, which this value holds a reference to
        // and which never change, or at `replaced`, which it owns.
        unsafe { &*self.text }
    }

    /// The string the node holds.
    pub fn string(&self) -> &SharedString {
        &self.string
    }

    /// The string, which the caller holds a reference to from then on.
    pub fn into_string(self) -> SharedString {
        self.string
    }
}

impl Clone for NodeText {
    fn clone(&self) -> NodeText {
        NodeText::shared(self.string.clone())
    }
}

/// One element of a node's chain, with the bounds at its position, relative to the node,
/// which layout records for drawing and input elements (D11). A layout element records no
/// bounds, so it keeps there what its measurement step last gave instead (D1 and D6 of
/// `layout-in-prism`): where it placed the rest of the chain, from its own top-left corner, as
/// `x` and `y`, and the size of the chain from it as `width` and `height`.
#[derive(Debug, Clone, Copy)]
pub struct ChainEntry {
    pub element: Element,
    pub bounds: Rect,
    /// For a layout element, the constraints its step last measured the rest of the chain under,
    /// which a clean node's next measurement reuses the rest's size for (D18 of
    /// `layout-in-prism`).
    pub rest_constraints: Option<Constraints>,
}

impl ChainEntry {
    pub fn new(element: Element) -> ChainEntry {
        ChainEntry {
            element,
            bounds: Rect::ZERO,
            rest_constraints: None,
        }
    }
}

/// The measurables of a node's chain positions (D14 of `kotlin-collections`): the words of the
/// `NodeMeasurable` objects of `/prism/compose/ui/measurable` that the node functions made for
/// it, one for the node as its parent's child (position 0) and one for the rest of its chain
/// after each layout step (the step's position plus one), each a counted reference the node
/// holds until it goes. A measurable names a node and a position, nothing else, so one made for
/// a position stays the position's whatever chain the node is given later.
#[derive(Debug)]
pub struct Measurables {
    /// The node's own, as its parent's child (position 0), or [`ABSENT_MEASURABLE`]: in the
    /// node itself, since every policy call reads it for each child.
    own: u64,
    /// By position from 1, the rest of the chain after each step; 0 where the node has none.
    rest: Vec<u64>,
    /// The `ArrayList<Measurable>` its measure policy is lent, holding its children's own
    /// measurables in order, or 0 where none was made yet or the policy kept the last one:
    /// Compose's `_childDelegates` of the node's `MeasurePassDelegate` (D14 of
    /// `kotlin-collections`), a counted reference the node holds.
    children: u64,
    /// Whether the children changed since `children` was filled: Compose's
    /// `childDelegatesDirty`, set by [`Measurables::mark_children_dirty`].
    children_dirty: bool,
}

impl Default for Measurables {
    fn default() -> Self {
        Self {
            own: ABSENT_MEASURABLE,
            rest: Vec::new(),
            children: 0,
            children_dirty: true,
        }
    }
}

impl Measurables {
    /// The measurable of `position`, if the node has one.
    pub fn get(&self, position: usize) -> Option<u64> {
        match position {
            0 => (self.own != ABSENT_MEASURABLE).then_some(self.own),
            _ => self
                .rest
                .get(position - 1)
                .copied()
                .filter(|word| *word != 0),
        }
    }

    /// The word a policy or a step is given for `position`: its measurable, or
    /// [`ABSENT_MEASURABLE`].
    pub fn word(&self, position: usize) -> u64 {
        self.get(position).unwrap_or(ABSENT_MEASURABLE)
    }

    /// The node's own measurable, as its parent's child, or [`ABSENT_MEASURABLE`]: one load.
    pub fn own(&self) -> u64 {
        self.own
    }

    /// Holds `word`, a reference the caller gives up, as the measurable of `position`,
    /// releasing the one it replaces.
    pub fn set(&mut self, position: usize, word: u64) {
        let slot = match position {
            0 => &mut self.own,
            _ => {
                if self.rest.len() < position {
                    self.rest.resize(position, 0);
                }
                &mut self.rest[position - 1]
            }
        };
        let old = std::mem::replace(slot, word);
        release_word(old);
    }

    /// The list of the children's measurables its policy is lent, or 0, and whether it must be
    /// filled again before it is lent: when it was never filled or the children changed since.
    pub fn children(&self) -> (u64, bool) {
        (self.children, self.children_dirty || self.children == 0)
    }

    /// Holds `list`, a reference the caller gives up, as the list of the children's measurables,
    /// still to be filled, releasing the one it replaces.
    pub fn set_children(&mut self, list: u64) {
        let old = std::mem::replace(&mut self.children, list);
        self.children_dirty = true;
        release_word(old);
    }

    /// Notes that the list of the children's measurables holds them as they are.
    pub fn children_filled(&mut self) {
        self.children_dirty = false;
    }

    /// Lets go of the list of the children's measurables, if it is `list`, and gives whether
    /// it was: the node's reference is the caller's to release.
    pub fn take_children(&mut self, list: u64) -> bool {
        if self.children == list && list != 0 {
            self.children = 0;
            true
        } else {
            false
        }
    }

    /// Notes that the node's children or a child's own measurable changed, so that the list
    /// its policy is lent is filled again first: Compose's `markChildrenDirty`.
    pub fn mark_children_dirty(&mut self) {
        self.children_dirty = true;
    }

    /// Releases the list of the children's measurables, if any.
    pub fn release_children(&mut self) {
        release_word(std::mem::replace(&mut self.children, 0));
    }

    /// The first position `chain` needs a measurable at that the node lacks: 0, then each
    /// layout step's position plus one.
    pub fn missing(&self, chain: &[ChainEntry]) -> Option<usize> {
        if self.get(0).is_none() {
            return Some(0);
        }
        chain
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.element.is_step())
            .map(|(position, _)| position + 1)
            .find(|position| self.get(*position).is_none())
    }
}

impl Drop for Measurables {
    fn drop(&mut self) {
        release_word(std::mem::replace(&mut self.own, ABSENT_MEASURABLE));
        self.release_children();
        for word in self.rest.drain(..) {
            release_word(word);
        }
    }
}

/// The word a policy or a step is given for a position whose node has no measurable: the `Int`
/// 0, an immediate that owns nothing. Only a node the node functions of `/prism/compose/ui` did
/// not make lacks one (the runtime's own tests build such trees): Prism code that met it would
/// fail its cast to `NodeMeasurable` rather than read through it, and a toolkit layout's
/// policy, which reads its children with no cast, is not called with it (its measurement
/// reports an error, as a raising policy's does).
pub const ABSENT_MEASURABLE: u64 =
    prism_runtime::word_layout::narrow(prism_runtime::word_layout::INT, 0);

/// Releases a measurable's word, if it holds one: a `NodeMeasurable` has no drop entry, so this
/// calls no generated code. The words of the crate's own tests are immediates, which own
/// nothing.
fn release_word(word: u64) {
    if word != 0 && word != ABSENT_MEASURABLE {
        // SAFETY: the word is a reference the node held, or an immediate.
        unsafe { prism_runtime::prism_rt_word_release(word) }
    }
}

/// A node of the tree.
#[derive(Debug)]
pub struct Node {
    pub kind: NodeKind,
    /// Its creation number, from 1 per app, never reused.
    pub number: u64,
    pub parent: Option<NodeId>,
    pub first_child: Option<NodeId>,
    pub last_child: Option<NodeId>,
    pub previous: Option<NodeId>,
    pub next: Option<NodeId>,

    /// A text's text or a text field's value.
    pub text: NodeText,
    pub style: TextStyle,
    pub arrangement: Arrangement,
    pub alignment: Alignment,
    pub enabled: bool,
    pub content_color: Color,
    /// The chain, each callback element naming a closure kept alive by `modifier_object` or
    /// `owned_callbacks`.
    pub chain: Vec<ChainEntry>,
    /// The retained `Modifier` object pointer (0 when none or built from Rust tests), whose
    /// linked nodes own counted shares of every callback in `chain`.
    pub modifier_object: u64,
    /// Function values retained directly by this node when built via Rust test helpers without
    /// a Prism `Modifier` object.
    pub owned_callbacks: Vec<prism_runtime::FunctionValue>,
    /// A text field's value-change handler.
    pub value_change: Option<HandlerId>,
    /// The measure policy of a node of a policy kind (D8 of `layout-primitive`).
    pub policy: Option<HandlerId>,
    /// Whether the policy is a toolkit layout's, lent only its children's own measurables.
    pub policy_lends_nodes: bool,
    /// Its first `weight` (0.0 for none) with its `fill`, and its first `align`, as its
    /// parent's policy reads them: [`Node::weight`] and [`Node::own_alignment`], kept when the
    /// chain is set so that a policy's read is one load.
    pub parent_data: (f64, bool, Option<Alignment>),

    /// The constraints of the last measurement, if any.
    pub last_constraints: Option<Constraints>,
    pub size: Size,
    /// The position relative to the parent's origin.
    pub x: i64,
    pub y: i64,
    /// Where the content (text or children) starts, relative to the node, and its size.
    pub content: Rect,
    /// The maximum width a text was broken at.
    pub break_width: i64,
    pub needs_measure: bool,
    pub child_needs_measure: bool,
    /// Whether its parent placed it in its last measurement: an unplaced node and its subtree
    /// are not drawn, hit or found by script targets (D7 of `layout-primitive`).
    pub placed: bool,
    /// The stamp of the measurement frame that last measured it, and of the one that last
    /// placed it (D6).
    pub stamp: u64,
    pub placed_stamp: u64,
    /// The measurables of its chain's positions, which its parent's policy and its steps are
    /// given (D14 of `kotlin-collections`).
    pub measurables: Measurables,
}

impl Node {
    pub fn new(kind: NodeKind, number: u64) -> Node {
        Node {
            kind,
            number,
            parent: None,
            first_child: None,
            last_child: None,
            previous: None,
            next: None,
            text: NodeText::empty(),
            style: TextStyle::DEFAULT,
            arrangement: kind.default_arrangement(),
            alignment: kind.default_alignment(),
            enabled: true,
            content_color: Color::UNSPECIFIED,
            chain: Vec::new(),
            modifier_object: 0,
            owned_callbacks: Vec::new(),
            value_change: None,
            policy: None,
            policy_lends_nodes: false,
            parent_data: (0.0, false, None),
            last_constraints: None,
            size: Size::ZERO,
            x: 0,
            y: 0,
            content: Rect::ZERO,
            break_width: 0,
            needs_measure: true,
            child_needs_measure: false,
            placed: true,
            stamp: 0,
            placed_stamp: 0,
            measurables: Measurables::default(),
        }
    }

    /// The node's weight in a row or column: the first `weight` of its chain.
    pub fn weight(&self) -> Option<(f64, bool)> {
        self.chain.iter().find_map(|entry| match entry.element {
            Element::Weight { weight, fill } => Some((weight, fill)),
            _ => None,
        })
    }

    /// The parent data its chain gives, to keep in [`Node::parent_data`].
    pub fn chain_parent_data(&self) -> (f64, bool, Option<Alignment>) {
        let (weight, fill) = self.weight().unwrap_or((0.0, false));
        (weight, fill, self.own_alignment())
    }

    /// Where a text field is hit, relative to the node: at its frame, where Compose's text
    /// field takes pointer input, after the caller's modifier, or at its content when it has
    /// no frame (`BasicTextField`). Both follow the steps before them, an `offset` included.
    pub fn text_field_hit_area(&self) -> Rect {
        self.chain
            .iter()
            .find(|entry| matches!(entry.element, Element::TextFieldFrame { .. }))
            .map_or(self.content, |entry| entry.bounds)
    }

    /// Moves this node's retained `Modifier` object and direct callback shares into the
    /// caller's deferred drop buffers so releasing a node while state is borrowed never runs
    /// user drop hooks re-entrantly.
    pub fn detach_owned(
        &mut self,
        dropped_objects: &mut Vec<*mut u8>,
        drops: &mut Vec<prism_runtime::FunctionValue>,
    ) {
        let object = std::mem::replace(&mut self.modifier_object, 0);
        if object != 0 {
            dropped_objects.push(object as *mut u8);
        }
        drops.append(&mut self.owned_callbacks);
    }

    /// The node's own alignment in its parent: the first `align` of its chain.
    pub fn own_alignment(&self) -> Option<Alignment> {
        self.chain.iter().find_map(|entry| match entry.element {
            Element::Align(alignment) => Some(alignment),
            _ => None,
        })
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        let object = std::mem::replace(&mut self.modifier_object, 0);
        if object != 0 {
            // SAFETY: this node held a retained share of the `Modifier` object.
            unsafe { prism_runtime::prism_rt_word_release(object) };
        }
        for function in self.owned_callbacks.drain(..) {
            // SAFETY: owned directly by this node.
            unsafe { function.release() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_decode_from_their_codes() {
        let names: Vec<_> = (1..=7)
            .map(|code| NodeKind::from_code(code).unwrap().name())
            .collect();
        assert_eq!(
            names,
            [
                "column",
                "row",
                "box",
                "text",
                "spacer",
                "textfield",
                "layout"
            ]
        );
        assert_eq!(
            NodeKind::from_code(0),
            None,
            "the window is no composable's"
        );
        assert_eq!(NodeKind::from_code(8), None);
        assert_eq!(NodeKind::from_code(-1), None);
    }

    #[test]
    fn defaults_follow_the_kind() {
        let row = Node::new(NodeKind::Row, 1);
        assert_eq!(row.arrangement, Arrangement::Start);
        assert_eq!(row.alignment, Alignment::TOP);
        let column = Node::new(NodeKind::Column, 2);
        assert_eq!(column.arrangement, Arrangement::Top);
        assert_eq!(column.alignment, Alignment::START);
        assert!(column.needs_measure);
        assert_eq!(column.text.as_str(), "");
    }

    #[test]
    fn parent_data_is_the_first_in_the_chain() {
        let mut node = Node::new(NodeKind::Text, 1);
        for element in [
            Element::Weight {
                weight: 2.0,
                fill: false,
            },
            Element::Align(Alignment::END),
            Element::Weight {
                weight: 1.0,
                fill: true,
            },
            Element::Align(Alignment::CENTER),
        ] {
            node.chain.push(ChainEntry::new(element));
        }
        assert_eq!(node.weight(), Some((2.0, false)));
        assert_eq!(node.own_alignment(), Some(Alignment::END));
    }
}

#[cfg(test)]
mod measurable_tests {
    use super::*;

    /// D14 of `kotlin-collections`: a node lacks a measurable at 0 and after each step, and a
    /// measurable it holds stays its own whatever chain it is given.
    #[test]
    fn a_node_lacks_a_measurable_at_zero_and_after_each_step() {
        let word = |n: u32| prism_runtime::word_layout::narrow(prism_runtime::word_layout::INT, n);
        let entry = |element: Element| ChainEntry::new(element);
        let chain = [
            entry(Element::Padding {
                start: 1,
                top: 1,
                end: 1,
                bottom: 1,
            }),
            entry(Element::Weight {
                weight: 1.0,
                fill: true,
            }),
            entry(Element::Offset { x: 1, y: 1 }),
        ];
        let mut measurables = Measurables::default();
        assert_eq!(measurables.missing(&chain), Some(0));
        measurables.set(0, word(1));
        assert_eq!(measurables.missing(&chain), Some(1));
        measurables.set(1, word(2));
        assert_eq!(measurables.missing(&chain), Some(3));
        measurables.set(3, word(3));
        assert_eq!(measurables.missing(&chain), None);
        assert_eq!(measurables.missing(&chain[..1]), None);
        assert_eq!(measurables.word(2), ABSENT_MEASURABLE);
        assert_eq!(measurables.word(3), word(3));
    }
}
