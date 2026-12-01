//! The UI tree (D10 and D11 of `ui-toolkit`): a generational arena of linked nodes under a
//! window root, with the property updates that compare and invalidate, and the release of a
//! node's values.
//!
//! - **Placement.** Children are linked lists, so placing a node after a sibling is O(1) and
//!   traversal is in order; a placement that changes nothing does nothing.
//! - **Dirty flags.** A change that affects layout marks its node `needs_measure` and its
//!   ancestors `child_needs_measure`, stopping at the first ancestor already marked; a change
//!   that affects only drawing sets the tree's `redraw` flag, as layout does when it measures.
//! - **Ownership.** A node owns its text, which is freed when replaced or released. It names
//!   the handlers its chain, text field and measure policy use without owning them: the groups
//!   that made them do (D11 of `shareable-handlers`), so releasing a node runs no program code.

use crate::error::{unknown_kind, UiResult};
use crate::geometry::Size;
use crate::handle::{Arena, HandlerId, NodeId};
use crate::modifier::{compare_elements, ChainChange, Element};
use crate::node::{ChainEntry, Node, NodeKind, NodeText};
use crate::properties::{Alignment, Arrangement, Color, TextStyle};

/// What a property update changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Update {
    pub layout: bool,
    pub drawing: bool,
}

/// The nodes of one app.
#[derive(Debug)]
pub struct UiTree {
    nodes: Arena<Node>,
    root: NodeId,
    numbers: u64,
    /// Whether the display list is stale.
    pub redraw: bool,
    /// Scratch for releasing subtrees.
    release_stack: Vec<NodeId>,
    /// The nodes marked `needs_measure` since the last layout, from which a relayout climbs.
    pub(crate) dirty: Vec<NodeId>,
}

impl UiTree {
    /// A tree whose window root is `width` × `height`.
    pub fn new(width: i64, height: i64) -> UiTree {
        let mut nodes = Arena::new();
        let mut root = Node::new(NodeKind::Window, 0);
        root.size = Size::new(width.max(0), height.max(0));
        let root = NodeId(nodes.insert(root));
        UiTree {
            nodes,
            root,
            numbers: 0,
            redraw: true,
            release_stack: Vec::new(),
            // Room for the first relayouts, so that one after the first frame (a resize marks
            // the root) allocates nothing.
            dirty: Vec::with_capacity(16),
        }
    }

    pub fn root(&self) -> NodeId {
        self.root
    }

    /// How many nodes are live, the root not counted.
    pub fn len(&self) -> usize {
        self.nodes.len() - 1
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.0)
    }

    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.get_mut(id.0)
    }

    /// The window's size.
    pub fn window_size(&self) -> Size {
        self.node(self.root).unwrap().size
    }

    /// Resizes the window, marking the root for measuring.
    pub fn resize(&mut self, width: i64, height: i64) {
        let size = Size::new(width.max(0), height.max(0));
        let root = self.root;
        if self.node(root).unwrap().size != size {
            self.node_mut(root).unwrap().size = size;
            self.mark_needs_measure(root);
        }
    }

    /// Whether layout has anything to do.
    pub fn needs_layout(&self) -> bool {
        let root = self.node(self.root).unwrap();
        root.needs_measure || root.child_needs_measure
    }

    /// Creates a node of the kind of `code`, not yet placed.
    pub fn create(&mut self, code: i64) -> UiResult<NodeId> {
        let kind = NodeKind::from_code(code).ok_or_else(|| unknown_kind(code))?;
        Ok(self.create_kind(kind))
    }

    pub fn create_kind(&mut self, kind: NodeKind) -> NodeId {
        self.numbers += 1;
        NodeId(self.nodes.insert(Node::new(kind, self.numbers)))
    }

    /// The children of `id`, in order.
    pub fn children(&self, id: NodeId) -> Children<'_> {
        Children {
            tree: self,
            next: self.node(id).and_then(|node| node.first_child),
        }
    }

    /// Marks `id` for measuring and its ancestors as having a child to measure, stopping at
    /// the first ancestor already marked either way, and records it for the next relayout.
    pub fn mark_needs_measure(&mut self, id: NodeId) {
        let Some(node) = self.node_mut(id) else {
            return;
        };
        if !node.needs_measure {
            node.needs_measure = true;
            let parent = node.parent;
            self.dirty.push(id);
            self.mark_ancestors(parent);
        }
    }

    /// Marks the ancestors from `parent` up as having a child to measure, stopping at the
    /// first one already marked either way.
    fn mark_ancestors(&mut self, mut parent: Option<NodeId>) {
        while let Some(ancestor) = parent {
            let node = self.node_mut(ancestor).unwrap();
            if node.needs_measure || node.child_needs_measure {
                break;
            }
            node.child_needs_measure = true;
            parent = node.parent;
        }
    }

    /// Takes `id` out of its parent's children, if it is among them.
    fn unlink(&mut self, id: NodeId) {
        let Some(node) = self.node(id) else {
            return;
        };
        let (parent, previous, next) = (node.parent, node.previous, node.next);
        let Some(parent) = parent else {
            return;
        };
        match previous {
            Some(previous) => self.node_mut(previous).unwrap().next = next,
            None => self.node_mut(parent).unwrap().first_child = next,
        }
        match next {
            Some(next) => self.node_mut(next).unwrap().previous = previous,
            None => self.node_mut(parent).unwrap().last_child = previous,
        }
        self.node_mut(parent)
            .unwrap()
            .measurables
            .mark_children_dirty();
        let node = self.node_mut(id).unwrap();
        node.parent = None;
        node.previous = None;
        node.next = None;
    }

    /// Puts `id` among `parent`'s children right after `previous` (first when `None`),
    /// inserting it or moving it there. Does nothing when it is already there, or when a
    /// handle is stale or `previous` is not a child of `parent`.
    pub fn place_after(&mut self, parent: NodeId, previous: Option<NodeId>, id: NodeId) {
        let Some(node) = self.node(id) else {
            return;
        };
        if !self.nodes.contains(parent.0) || previous == Some(id) || id == self.root {
            return;
        }
        if let Some(previous) = previous {
            if self.node(previous).and_then(|p| p.parent) != Some(parent) {
                return;
            }
        }
        if node.parent == Some(parent) && node.previous == previous {
            return;
        }
        let old_parent = node.parent;
        self.unlink(id);
        let next = match previous {
            Some(previous) => self.node(previous).unwrap().next,
            None => self.node(parent).unwrap().first_child,
        };
        {
            let node = self.node_mut(id).unwrap();
            node.parent = Some(parent);
            node.previous = previous;
            node.next = next;
        }
        match previous {
            Some(previous) => self.node_mut(previous).unwrap().next = Some(id),
            None => self.node_mut(parent).unwrap().first_child = Some(id),
        }
        match next {
            Some(next) => self.node_mut(next).unwrap().previous = Some(id),
            None => self.node_mut(parent).unwrap().last_child = Some(id),
        }
        self.node_mut(parent)
            .unwrap()
            .measurables
            .mark_children_dirty();
        if let Some(old_parent) = old_parent.filter(|old| *old != parent) {
            self.mark_needs_measure(old_parent);
        }
        self.mark_needs_measure(parent);
    }

    /// Takes `id` out of `parent`'s children and marks the parent for measuring.
    pub fn remove(&mut self, parent: NodeId, id: NodeId) {
        if self.node(id).and_then(|node| node.parent) == Some(parent) {
            self.unlink(id);
            self.mark_needs_measure(parent);
        }
    }

    /// Releases `id` and every node still linked under it, children first and the last child
    /// first, moving their retained `Modifier` objects and direct callback shares into
    /// `dropped_objects` / `drops` so no user drop hook runs while the tree is borrowed.
    pub fn release_into(
        &mut self,
        id: NodeId,
        dropped_objects: &mut Vec<*mut u8>,
        drops: &mut Vec<prism_runtime::FunctionValue>,
    ) {
        if id == self.root || !self.nodes.contains(id.0) {
            return;
        }
        if let Some(parent) = self.node(id).unwrap().parent {
            self.remove(parent, id);
        }
        // A post-order walk without recursion: a node is released once it has no children.
        let mut stack = std::mem::take(&mut self.release_stack);
        stack.push(id);
        while let Some(&top) = stack.last() {
            match self.node(top).unwrap().last_child {
                Some(child) => {
                    self.unlink(child);
                    stack.push(child);
                }
                None => {
                    stack.pop();
                    if let Some(node) = self.node_mut(top) {
                        node.detach_owned(dropped_objects, drops);
                    }
                    self.nodes.remove(top.0);
                }
            }
        }
        self.release_stack = stack;
    }

    /// Releases `id` and every node still linked under it directly (for standalone trees not
    /// held behind `with_state`).
    pub fn release(&mut self, id: NodeId) {
        if id == self.root || !self.nodes.contains(id.0) {
            return;
        }
        if let Some(parent) = self.node(id).unwrap().parent {
            self.remove(parent, id);
        }
        let mut stack = std::mem::take(&mut self.release_stack);
        stack.push(id);
        while let Some(&top) = stack.last() {
            match self.node(top).unwrap().last_child {
                Some(child) => {
                    self.unlink(child);
                    stack.push(child);
                }
                None => {
                    stack.pop();
                    self.nodes.remove(top.0);
                }
            }
        }
        self.release_stack = stack;
    }

    /// Releases every node into `dropped_objects` / `drops`: what the end of an app does after
    /// disposing of its composition, for nodes a misbehaving composition left.
    pub fn release_all_into(
        &mut self,
        dropped_objects: &mut Vec<*mut u8>,
        drops: &mut Vec<prism_runtime::FunctionValue>,
    ) {
        while let Some(child) = self.node(self.root).unwrap().first_child {
            self.release_into(child, dropped_objects, drops);
        }
        // The root stays, and so would the list its policy was lent (D14 of
        // `kotlin-collections`).
        self.node_mut(self.root)
            .unwrap()
            .measurables
            .release_children();
    }

    /// Releases every node directly (for standalone trees).
    pub fn release_all(&mut self) {
        while let Some(child) = self.node(self.root).unwrap().first_child {
            self.release(child);
        }
        self.node_mut(self.root)
            .unwrap()
            .measurables
            .release_children();
    }

    fn apply(&mut self, id: NodeId, update: Update) {
        if update.layout {
            self.mark_needs_measure(id);
        }
        if update.drawing {
            self.redraw = true;
        }
    }

    /// Sets a text's text or a text field's value, making a string only when it differs.
    pub fn set_text(&mut self, id: NodeId, text: &str) -> Option<Update> {
        if self.node_mut(id)?.text.as_str() == text {
            return Some(Update::default());
        }
        self.set_shared_text(id, prism_runtime::SharedString::new(text))
    }

    /// Sets a text's text or a text field's value to the string `text` (D18 of
    /// `strings-as-objects`): the same object or an equal string changes nothing and the node
    /// keeps its own; another one is held, the old one released, and layout marked.
    pub fn set_shared_text(
        &mut self,
        id: NodeId,
        text: prism_runtime::SharedString,
    ) -> Option<Update> {
        let node = self.node_mut(id)?;
        if *node.text.string() == text {
            return Some(Update::default());
        }
        node.text = NodeText::shared(text);
        let update = Update {
            layout: true,
            drawing: true,
        };
        self.apply(id, update);
        Some(update)
    }

    pub fn set_text_style(&mut self, id: NodeId, style: TextStyle) -> Option<Update> {
        let node = self.node_mut(id)?;
        let mut update = Update::default();
        if node.style != style {
            update.drawing = true;
            update.layout = node.style.resolved_font_size() != style.resolved_font_size();
            node.style = style;
        }
        self.apply(id, update);
        Some(update)
    }

    pub fn set_arrangement(&mut self, id: NodeId, arrangement: Arrangement) -> Option<Update> {
        let node = self.node_mut(id)?;
        let changed = node.arrangement != arrangement;
        node.arrangement = arrangement;
        let update = Update {
            layout: changed,
            drawing: changed,
        };
        self.apply(id, update);
        Some(update)
    }

    pub fn set_alignment(&mut self, id: NodeId, alignment: Alignment) -> Option<Update> {
        let node = self.node_mut(id)?;
        let changed = node.alignment != alignment;
        node.alignment = alignment;
        let update = Update {
            layout: changed,
            drawing: changed,
        };
        self.apply(id, update);
        Some(update)
    }

    pub fn set_content_color(&mut self, id: NodeId, color: Color) -> Option<Update> {
        let node = self.node_mut(id)?;
        let changed = node.content_color != color;
        node.content_color = color;
        let update = Update {
            layout: false,
            drawing: changed,
        };
        self.apply(id, update);
        Some(update)
    }

    pub fn set_enabled(&mut self, id: NodeId, enabled: bool) -> Option<Update> {
        let node = self.node_mut(id)?;
        let changed = node.enabled != enabled;
        node.enabled = enabled;
        let update = Update {
            layout: false,
            drawing: changed,
        };
        self.apply(id, update);
        Some(update)
    }

    /// Sets a node's chain (D6, D23 of `ui-toolkit`, updated by `shared-function-values`).
    /// Callback elements carry their closure object word, compared by pointer equality (`a == b`):
    /// a memoized callback whose word is unchanged changes nothing.
    pub fn set_chain(&mut self, id: NodeId, new: &[Element]) -> UiResult<Option<ChainChange>> {
        let Some(node) = self.node_mut(id) else {
            return Ok(None);
        };
        let old_parent_data = node.parent_data;
        let mut change = ChainChange::default();
        if new.len() != node.chain.len() {
            change.layout = true;
            change.drawing = true;
            node.chain.clear();
            for element in new {
                node.chain.push(ChainEntry::new(*element));
            }
        } else {
            for (entry, element) in node.chain.iter_mut().zip(new) {
                let callbacks_equal = entry.element.callback() == element.callback();
                compare_elements(&entry.element, element, callbacks_equal, &mut change);
                entry.element = *element;
            }
        }
        node.parent_data = node.chain_parent_data();
        // A weight or alignment is read by the parent, whose policy must run again.
        if node.parent_data != old_parent_data {
            if let Some(parent) = node.parent {
                self.mark_needs_measure(parent);
            }
        }
        self.apply(
            id,
            Update {
                layout: change.layout,
                drawing: change.drawing,
            },
        );
        Ok(Some(change))
    }

    /// Updates `id`'s modifier chain from a retained Prism `Modifier` object (`object` already
    /// retained by the caller), pushing any replaced `Modifier` object / direct callback shares
    /// into `dropped_objects` / `drops`.
    pub fn set_modifier_object(
        &mut self,
        id: NodeId,
        object: u64,
        new: &[Element],
        dropped_objects: &mut Vec<*mut u8>,
        drops: &mut Vec<prism_runtime::FunctionValue>,
    ) -> UiResult<Option<ChainChange>> {
        let change = self.set_chain(id, new)?;
        if let Some(node) = self.node_mut(id) {
            let old = std::mem::replace(&mut node.modifier_object, object);
            if old != 0 {
                dropped_objects.push(old as *mut u8);
            }
            drops.append(&mut node.owned_callbacks);
        }
        Ok(change)
    }

    /// Updates `id`'s modifier chain from Rust test elements, retaining a share of each
    /// callback word in `new` directly on the node unless the chain is already identical
    /// (zero allocations on steady-state passes).
    pub fn set_owned_chain(
        &mut self,
        id: NodeId,
        new: &[Element],
        dropped_objects: &mut Vec<*mut u8>,
        drops: &mut Vec<prism_runtime::FunctionValue>,
    ) -> UiResult<Option<ChainChange>> {
        if let Some(node) = self.node(id) {
            if node.modifier_object == 0
                && node.chain.len() == new.len()
                && node
                    .chain
                    .iter()
                    .zip(new)
                    .all(|(entry, element)| entry.element == *element)
            {
                return Ok(Some(ChainChange::default()));
            }
        }
        let change = self.set_chain(id, new)?;
        if let Some(node) = self.node_mut(id) {
            let old_object = std::mem::replace(&mut node.modifier_object, 0);
            if old_object != 0 {
                dropped_objects.push(old_object as *mut u8);
            }
            let mut old_callbacks = std::mem::take(&mut node.owned_callbacks);
            for element in new {
                if let Some(word) = element.callback() {
                    if word != 0 {
                        // SAFETY: `word` is a live non-borrowing closure object in tests.
                        let lent = prism_runtime::FunctionValue::from_reference(word as *mut u8);
                        let owned = unsafe {
                            let owned = lent.share();
                            owned.assert_not_in_frame();
                            owned
                        };
                        node.owned_callbacks.push(owned);
                    }
                }
            }
            drops.append(&mut old_callbacks);
        }
        Ok(change)
    }

    /// Gives a text field its value-change handler.
    pub fn set_on_value_change(&mut self, id: NodeId, named: HandlerId) -> Option<()> {
        let node = self.node_mut(id)?;
        node.value_change = Some(named);
        Some(())
    }

    /// Gives a node its measure policy (D8 of `layout-primitive`): one other than the policy
    /// it names marks the node for measuring; the same one keeps its measurement.
    pub fn set_measure_policy(
        &mut self,
        id: NodeId,
        named: HandlerId,
        lends_nodes: bool,
    ) -> Option<()> {
        let node = self.node_mut(id)?;
        if node.policy == Some(named) {
            return Some(());
        }
        node.policy = Some(named);
        node.policy_lends_nodes = lends_nodes;
        self.mark_needs_measure(id);
        Some(())
    }

    /// Marks every node measured by a measure policy for measuring, and the root, so that the
    /// next layout runs every policy again from the root: what a reload does, since it may
    /// have changed the code of any policy (D12 of `layout-primitive`).
    pub fn mark_policies_for_measure(&mut self) {
        let root = self.root;
        let mut stack = std::mem::take(&mut self.release_stack);
        stack.push(root);
        while let Some(id) = stack.pop() {
            let node = self.node_mut(id).unwrap();
            // A `Modifier.layout`'s step is program code too (D8 of `layout-in-prism`).
            let steps = || {
                node.chain
                    .iter()
                    .any(|entry| matches!(entry.element, Element::Layout { .. }))
            };
            if node.kind.has_policy() || steps() {
                node.needs_measure = true;
            }
            let mut child = node.first_child;
            while let Some(current) = child {
                stack.push(current);
                child = self.node(current).unwrap().next;
            }
        }
        self.release_stack = stack;
        self.node_mut(root).unwrap().needs_measure = true;
    }
}

/// The children of a node, in order.
pub struct Children<'a> {
    tree: &'a UiTree,
    next: Option<NodeId>,
}

impl Iterator for Children<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<NodeId> {
        let current = self.next?;
        self.next = self.tree.node(current).and_then(|node| node.next);
        Some(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handlers::{self, HandlerKind};
    use crate::properties::Role;
    use crate::test_support::{drops, handler, inline_handler, reset_drops};

    fn numbers(tree: &UiTree, parent: NodeId) -> Vec<u64> {
        tree.children(parent)
            .map(|child| tree.node(child).unwrap().number)
            .collect()
    }

    fn clean(tree: &mut UiTree) {
        let mut stack = vec![tree.root()];
        while let Some(id) = stack.pop() {
            stack.extend(tree.children(id));
            let node = tree.node_mut(id).unwrap();
            node.needs_measure = false;
            node.child_needs_measure = false;
        }
    }

    #[test]
    fn insert_move_and_unchanged_placement() {
        let mut tree = UiTree::new(400, 300);
        let root = tree.root();
        let a = tree.create(4).unwrap();
        let b = tree.create(4).unwrap();
        let c = tree.create(1).unwrap();
        tree.place_after(root, None, a);
        tree.place_after(root, Some(a), b);
        tree.place_after(root, Some(b), c);
        assert_eq!(numbers(&tree, root), [1, 2, 3]);
        clean(&mut tree);
        // A placement that changes nothing marks nothing.
        tree.place_after(root, Some(a), b);
        assert!(!tree.needs_layout());
        tree.place_after(root, None, c);
        assert_eq!(numbers(&tree, root), [3, 1, 2]);
        assert!(tree.node(root).unwrap().needs_measure);
        // Into another parent.
        tree.place_after(c, None, b);
        assert_eq!(numbers(&tree, root), [3, 1]);
        assert_eq!(numbers(&tree, c), [2]);
        assert_eq!(tree.len(), 3);
    }

    #[test]
    fn unknown_kinds_are_rejected() {
        let mut tree = UiTree::new(1, 1);
        assert_eq!(tree.create(9), Err(unknown_kind(9)));
        assert_eq!(tree.create(0), Err(unknown_kind(0)));
    }

    #[test]
    fn marking_stops_at_a_marked_ancestor() {
        let mut tree = UiTree::new(400, 300);
        let root = tree.root();
        let column = tree.create_kind(NodeKind::Column);
        let row = tree.create_kind(NodeKind::Row);
        let text = tree.create_kind(NodeKind::Text);
        tree.place_after(root, None, column);
        tree.place_after(column, None, row);
        tree.place_after(row, None, text);
        clean(&mut tree);
        tree.mark_needs_measure(text);
        assert!(tree.node(text).unwrap().needs_measure);
        assert!(tree.node(row).unwrap().child_needs_measure);
        assert!(tree.node(column).unwrap().child_needs_measure);
        assert!(tree.node(root).unwrap().child_needs_measure);
        assert!(!tree.node(row).unwrap().needs_measure);
        // The column's flag stops the walk: the root is not visited again.
        tree.node_mut(root).unwrap().child_needs_measure = false;
        tree.mark_needs_measure(row);
        assert!(!tree.node(root).unwrap().child_needs_measure);
    }

    #[test]
    fn removal_marks_the_parent_and_release_goes_children_first() {
        reset_drops();
        let mut tree = UiTree::new(400, 300);
        let root = tree.root();
        let column = tree.create_kind(NodeKind::Column);
        let first = tree.create_kind(NodeKind::Box);
        let second = tree.create_kind(NodeKind::Box);
        tree.place_after(root, None, column);
        tree.place_after(column, None, first);
        tree.place_after(column, Some(first), second);
        let mut dropped_objects = Vec::new();
        let mut dropped_fns = Vec::new();
        for (node, name) in [(column, "column"), (first, "first"), (second, "second")] {
            let cb = handler(name, || {});
            let chain = [Element::Clickable {
                callback: cb.reference as u64,
                enabled: true,
                role: None,
            }];
            tree.set_owned_chain(node, &chain, &mut dropped_objects, &mut dropped_fns)
                .unwrap();
            unsafe { cb.release() };
        }
        tree.set_text(first, "owned text");
        clean(&mut tree);
        tree.remove(root, column);
        assert!(tree.node(root).unwrap().needs_measure);
        assert!(tree.children(root).next().is_none());
        tree.release(column);
        assert!(tree.is_empty());
        // Post-order release (last child first) drops each node's owned callback share.
        assert_eq!(drops(), ["drop second", "drop first", "drop column"]);
        // Numbers are never reused.
        let next = tree.create_kind(NodeKind::Text);
        assert_eq!(tree.node(next).unwrap().number, 4);
        assert!(tree.node(first).is_none(), "a released handle is stale");
    }

    #[test]
    fn setters_compare_before_invalidating() {
        let mut tree = UiTree::new(400, 300);
        let root = tree.root();
        let text = tree.create_kind(NodeKind::Text);
        tree.place_after(root, None, text);
        clean(&mut tree);
        tree.redraw = false;
        assert_eq!(tree.set_text(text, ""), Some(Update::default()));
        assert!(!tree.needs_layout());
        assert_eq!(
            tree.set_text(text, "a"),
            Some(Update {
                layout: true,
                drawing: true
            })
        );
        clean(&mut tree);
        tree.redraw = false;
        let update = tree.set_content_color(text, Color::WHITE).unwrap();
        assert!(update.drawing && !update.layout && tree.redraw && !tree.needs_layout());
        let style = TextStyle {
            color: Color::BLACK,
            font_size: -1,
        };
        let update = tree.set_text_style(text, style).unwrap();
        assert!(
            update.drawing && !update.layout,
            "the same resolved font size"
        );
        let update = tree
            .set_text_style(
                text,
                TextStyle {
                    font_size: 24,
                    ..style
                },
            )
            .unwrap();
        assert!(update.layout);
        assert_eq!(tree.set_text(NodeId(12345), "x"), None);
    }

    /// D10 of `shareable-handlers`: a chain's handlers compare by their words, so an equal
    /// handler made again at the same position, which keeps its handle, changes nothing.
    #[test]
    fn chains_compare_handlers_by_their_words() {
        reset_drops();
        let mut tree = UiTree::new(400, 300);
        let node = tree.create_kind(NodeKind::Box);
        let clickable = |callback| Element::Clickable {
            callback,
            enabled: true,
            role: Some(Role::Button),
        };
        let first = handler("first", || {});
        let first_word = first.reference as u64;
        let mut dropped_objects = Vec::new();
        let mut dropped_fns = Vec::new();
        let change = tree
            .set_owned_chain(
                node,
                &[clickable(first_word)],
                &mut dropped_objects,
                &mut dropped_fns,
            )
            .unwrap()
            .unwrap();
        assert!(change.layout, "a new chain");
        // The same callback word again changes nothing.
        let change = tree
            .set_owned_chain(
                node,
                &[clickable(first_word)],
                &mut dropped_objects,
                &mut dropped_fns,
            )
            .unwrap()
            .unwrap();
        assert!(!change.any());
        // Another callback word changes the node's input and queues the old share for drop.
        let second = handler("second", || {});
        let second_word = second.reference as u64;
        let change = tree
            .set_owned_chain(
                node,
                &[clickable(second_word)],
                &mut dropped_objects,
                &mut dropped_fns,
            )
            .unwrap()
            .unwrap();
        assert!(change.input && !change.layout);
        // Clearing the chain drops the node's remaining share.
        tree.set_owned_chain(node, &[], &mut dropped_objects, &mut dropped_fns)
            .unwrap();
        handlers::release_functions(&mut dropped_fns);
        assert!(drops().is_empty(), "callers still hold their own shares");
        unsafe { first.release() };
        unsafe { second.release() };
        assert_eq!(drops(), ["drop first", "drop second"]);
    }

    /// Any number of nodes may share one callback word; each node owns a counted share that is
    /// released when the node goes.
    #[test]
    fn a_handler_is_named_by_any_number_of_nodes() {
        reset_drops();
        let mut tree = UiTree::new(400, 300);
        let a = tree.create_kind(NodeKind::Box);
        let b = tree.create_kind(NodeKind::Box);
        let clickable = |callback| Element::Clickable {
            callback,
            enabled: true,
            role: None,
        };
        let copy = inline_handler(1);
        let owning = handler("owning", || {});
        let mut dropped_objects = Vec::new();
        let mut dropped_fns = Vec::new();
        for node in [a, b] {
            tree.set_owned_chain(
                node,
                &[
                    clickable(copy.reference as u64),
                    clickable(owning.reference as u64),
                ],
                &mut dropped_objects,
                &mut dropped_fns,
            )
            .unwrap();
        }
        assert_eq!(
            tree.node(b).unwrap().chain[1].element.callback(),
            Some(owning.reference as u64)
        );
        // Release the caller's share while nodes `a` and `b` still hold theirs.
        unsafe { owning.release() };
        assert!(drops().is_empty());
        tree.release(a);
        assert!(drops().is_empty());
        tree.release(b);
        assert_eq!(drops(), ["drop owning"]);
        unsafe { copy.release() };
    }

    #[test]
    fn a_text_field_names_its_value_change_handler() {
        reset_drops();
        let mut tree = UiTree::new(400, 300);
        let field = tree.create_kind(NodeKind::TextField);
        let first = handlers::register(HandlerKind::Text, handler("first", || {}));
        tree.set_on_value_change(field, first).unwrap();
        let second = handlers::register(HandlerKind::Text, handler("second", || {}));
        tree.set_on_value_change(field, second).unwrap();
        assert_eq!(tree.node(field).unwrap().value_change, Some(second));
        tree.release(field);
        assert!(drops().is_empty());
        handlers::release(first);
        handlers::release(second);
        assert_eq!(drops(), ["drop first", "drop second"]);
    }

    /// D8 of `layout-primitive`: the policy a node names is kept with its measurement, and
    /// another one marks the node.
    #[test]
    fn a_node_names_its_measure_policy() {
        use crate::test_support::{counting_policy, policy};
        let mut tree = UiTree::new(400, 300);
        let root = tree.root();
        let column = tree.create_kind(NodeKind::Column);
        tree.place_after(root, None, column);
        let first = handlers::register(HandlerKind::Measure, policy(NodeKind::Column).unwrap());
        tree.set_measure_policy(column, first, false).unwrap();
        assert_eq!(tree.node(column).unwrap().policy, Some(first));
        clean(&mut tree);
        // The same policy, as a group that makes an equal one again keeps its handle, changes
        // nothing.
        tree.set_measure_policy(column, first, false).unwrap();
        assert!(!tree.needs_layout(), "the same policy changes nothing");
        // Another policy marks the node.
        let other = handlers::register(HandlerKind::Measure, counting_policy());
        tree.set_measure_policy(column, other, false).unwrap();
        assert_eq!(tree.node(column).unwrap().policy, Some(other));
        assert!(tree.node(column).unwrap().needs_measure);
        tree.release(column);
        assert!(handlers::is_live(first) && handlers::is_live(other));
        handlers::release(first);
        handlers::release(other);
    }
}
