//! A panel's rows in the accessibility tree: a node a row, all of them, on screen or not
//! (F(desktop.local.edit) `whole-content-in-the-tree`). Only the rows on screen are drawn, for a frame that draws
//! thousands takes a tenth of a second. A row's node is kept for as long as the row says the same, so a frame that
//! changes nothing in it costs next to nothing.

use std::{ops::Range, rc::Rc, sync::Arc};

use gpui_kit::{
    A11ySubtreeBuilder, Bounds, ListOffset, ListState, Pixels,
    accesskit::{Action, Node, NodeId, Rect, Role},
    point, px, size,
};

use crate::rows::Row;

/// How high a row out of sight is said to be. What it is drawn as is not known.
const ASIDE: Pixels = px(20.);

/// The nodes, as the last frame gave them.
#[derive(Default)]
pub(crate) struct Listed {
    /// What the nodes were made of.
    rows: Rc<Vec<Row>>,
    nodes: Vec<(NodeId, Arc<Node>)>,
    /// The row that is said to be selected.
    selected: Option<usize>,
    /// An id of the node they are under: theirs are made of its.
    under: Option<NodeId>,
}

impl Listed {
    /// Takes the rows as they are now and puts a node of each under the list's. `current` is the one the keyboard is on.
    pub(crate) fn push(
        &mut self,
        rows: &Rc<Vec<Row>>,
        current: usize,
        selected: Option<usize>,
        state: &ListState,
        scale: f32,
        builder: &mut A11ySubtreeBuilder<'_>,
    ) {
        let under = Some(builder.synthetic_node_id("rows"));
        if self.under != under {
            *self = Self { under, ..Self::default() };
        }
        if !Rc::ptr_eq(&self.rows, rows) {
            self.nodes.truncate(rows.len());
            for (at, row) in rows.iter().enumerate() {
                let node = || Arc::new(node_of(at, row));
                match self.nodes.get_mut(at) {
                    Some((_, was)) if self.rows[at] != *row => *was = node(),
                    Some(_) => {}
                    None => self.nodes.push((builder.synthetic_node_id(("row", at)), node())),
                }
            }
            self.rows = rows.clone();
        }

        for at in std::mem::replace(&mut self.selected, selected).into_iter().chain(selected) {
            let is_it = selected == Some(at);
            self.change(at, |node| node.is_selected() != Some(is_it), |node| node.set_selected(is_it));
        }
        // Every row has a place: without one AT-SPI offers no way to have it shown. Of a row out of sight it is only
        // the side it is on, so that scrolling changes the rows that come and go and no other.
        let (on_screen, list) = (on_screen(state), state.viewport_bounds());
        let beside = |top| rect(Bounds::new(point(list.left(), top), size(list.size.width, ASIDE)), scale);
        let (above, below) = (beside(list.top() - ASIDE), beside(list.bottom()));
        for at in 0..self.nodes.len() {
            let place = if at < on_screen.start {
                above
            } else {
                let drawn = on_screen.contains(&at).then(|| state.bounds_for_item(at)).flatten();
                drawn.map_or(below, |bounds| rect(bounds, scale))
            };
            self.change(at, |node| node.bounds() != Some(place), |node| node.set_bounds(place));
        }

        for (id, node) in &self.nodes {
            builder.push_shared_child(*id, node.clone());
        }
        if let Some((id, _)) = self.nodes.get(current) {
            builder.set_active_child(*id);
        }
    }

    /// The row that a node is of.
    pub(crate) fn row_of(&self, node: NodeId) -> Option<usize> {
        self.nodes.iter().position(|(id, _)| *id == node)
    }

    /// Makes a node anew when it is there and differs. The tree has the one before.
    fn change(&mut self, at: usize, differs: impl FnOnce(&Node) -> bool, write: impl FnOnce(&mut Node)) {
        if let Some((_, node)) = self.nodes.get_mut(at)
            && differs(node)
        {
            write(Arc::make_mut(node));
        }
    }
}

fn node_of(at: usize, row: &Row) -> Node {
    let mut node = Node::new(if row.branch.is_some() { Role::TreeItem } else { Role::ListBoxOption });
    node.set_label(row.words.to_string());
    node.set_language(row.tongue.to_string());
    if let Some(branch) = &row.branch {
        node.set_level(row.depth + 1);
        node.set_position_in_set(branch.position);
        node.set_size_of_set(branch.size);
        if let Some(is_open) = branch.is_open {
            node.set_expanded(is_open);
            node.add_action(if is_open { Action::Collapse } else { Action::Expand });
        }
    } else {
        node.set_position_in_set(at);
    }
    node.set_selected(false);
    for action in [Action::Click, Action::Focus, Action::ScrollIntoView] {
        node.add_action(action);
    }
    node
}

/// A place in the window, in the screen's own pixels, as AccessKit counts.
fn rect(bounds: Bounds<Pixels>, scale: f32) -> Rect {
    let at = |length: Pixels| f64::from(f32::from(length) * scale);
    Rect { x0: at(bounds.left()), y0: at(bounds.top()), x1: at(bounds.right()), y1: at(bounds.bottom()) }
}

/// The rows of which a part is on screen, as last drawn.
fn on_screen(state: &ListState) -> Range<usize> {
    let (first, bottom) = (state.logical_scroll_top().item_ix, state.viewport_bounds().bottom());
    let is_in = |at: &usize| state.bounds_for_item(*at).is_some_and(|bounds| bounds.top() < bottom);
    first..first + (first..state.item_count()).take_while(is_in).count()
}

/// Scrolls as little as brings the row into view. One that is further away goes to the top: how high the rows on the
/// way there are is not known.
pub(crate) fn reveal(state: &ListState, at: usize) {
    let on_screen = on_screen(state);
    if (on_screen.start..=on_screen.end).contains(&at) {
        state.scroll_to_reveal_item(at);
    } else {
        state.scroll_to(ListOffset { item_ix: at, offset_in_item: px(0.) });
    }
}

/// Tells the list which rows are others now. What is on screen stays there when rows only say something else.
pub(crate) fn follow(state: &ListState, old: &[Row], new: &[Row]) {
    let top = old.iter().zip(new).take_while(|(old, new)| old == new).count();
    let (old, new) = (&old[top..], &new[top..]);
    let bottom = old.iter().rev().zip(new.iter().rev()).take_while(|(old, new)| old == new).count();
    let (old, new) = (old.len() - bottom, new.len() - bottom);
    let both = old.min(new);
    state.remeasure_items(top..top + both);
    state.splice(top + both..top + old, new - both);
}
