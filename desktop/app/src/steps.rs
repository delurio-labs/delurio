//! A drawing's steps and transitions in the accessibility tree: a node each, all of them, on screen or not
//! (F(desktop.local.edit) `whole-content-in-the-tree`). They are painted, so nothing else is there to stand for them.
//! A node says its place in the drawing, and the one they are under says where the drawing is: to move or zoom it
//! then changes one node, not a thousand.

use std::{collections::BTreeMap, rc::Rc, sync::Arc};

use delurio_desktop_layout::Rect;
use gpui_kit::{
    A11ySubtreeBuilder, SharedString,
    accesskit::{self, Action, Affine, Node, NodeId, Role, Toggled},
};

use crate::{
    scene::{Named, Part, Scene},
    viewport::{Size, Viewport},
};

/// What the tree is to say.
pub(crate) struct Told<'a> {
    pub(crate) scene: &'a Rc<Scene>,
    /// What goes on at a step, by its id.
    pub(crate) marks: &'a BTreeMap<String, SharedString>,
    pub(crate) chosen: Option<Part>,
    /// Where the keyboard is, among the named parts.
    pub(crate) keyboard: usize,
    /// How many of the screen's own pixels one of the window's is.
    pub(crate) scale: f64,
}

/// The nodes, as the last frame gave them.
#[derive(Default)]
pub(crate) struct Steps {
    of: Option<Rc<Scene>>,
    nodes: Vec<(NodeId, Arc<Node>)>,
    /// An id of the node they are under: theirs are made of its.
    under: Option<NodeId>,
}

impl Steps {
    /// Takes the drawing as it is now and puts a node of each part under the view's own. `at` finds the place of the
    /// drawing in a view of a size.
    pub(crate) fn push(
        &mut self,
        told: &Told<'_>,
        at: impl FnOnce(Size) -> Viewport,
        builder: &mut A11ySubtreeBuilder<'_>,
    ) {
        let scene = told.scene;
        let under = Some(builder.synthetic_node_id("steps"));
        if self.under != under {
            *self = Self { under, ..Self::default() };
        }
        if !self.of.as_ref().is_some_and(|of| Rc::ptr_eq(of, scene)) {
            let mut before: BTreeMap<_, _> = std::mem::take(&mut self.nodes).into_iter().collect();
            self.nodes = scene
                .named
                .iter()
                .map(|named| {
                    let id = builder.synthetic_node_id((matches!(named.part, Part::Box(_)), &named.key));
                    let node = node_of(named);
                    // the tree takes the very node it has as no change
                    let kept = before.remove(&id).filter(|was| **was == node);
                    (id, kept.unwrap_or_else(|| Arc::new(node)))
                })
                .collect();
            self.of = Some(scene.clone());
        }
        for (named, (_, node)) in scene.named.iter().zip(&mut self.nodes) {
            let name = match scene.step_of(named.part).and_then(|step| told.marks.get(step)) {
                Some(mark) => format!("{}. {mark}", named.name),
                None => named.name.clone(),
            };
            let is_chosen = Toggled::from(told.chosen == Some(named.part));
            if node.label() != Some(&name) || node.toggled() != Some(is_chosen) {
                let node = Arc::make_mut(node);
                node.set_label(name);
                node.set_toggled(is_chosen);
            }
        }
        for (id, node) in &self.nodes {
            builder.push_shared_child(*id, node.clone());
        }
        if let Some((id, _)) = self.nodes.get(told.keyboard) {
            builder.set_active_child(*id);
        }
        place(builder.parent_node(), told.scale, at);
    }

    /// Which of the drawing's named parts a node is of.
    pub(crate) fn named(&self, node: NodeId) -> Option<usize> {
        self.nodes.iter().position(|(id, _)| *id == node)
    }
}

/// Has the view's node say its own place, and those under it theirs, as places in the drawing.
fn place(view: &mut Node, scale: f64, at: impl FnOnce(Size) -> Viewport) {
    let Some(bounds) = view.bounds() else { return };
    let size = Size { width: bounds.width() / scale, height: bounds.height() / scale };
    let viewport = at(size);
    let corner = (bounds.x0 + viewport.x * scale, bounds.y0 + viewport.y * scale);
    view.set_transform(Affine::translate(corner) * Affine::scale(viewport.scale * scale));
    view.set_bounds(rect(viewport.seen(size)));
}

fn rect(place: Rect) -> accesskit::Rect {
    accesskit::Rect { x0: place.x, y0: place.y, x1: place.x + place.width, y1: place.y + place.height }
}

fn node_of(named: &Named) -> Node {
    let mut node = Node::new(Role::Button);
    node.set_label(named.name.clone());
    if let Some(description) = &named.description {
        node.set_description(description.clone());
    }
    node.set_author_id(named.key.clone());
    node.set_toggled(Toggled::False);
    node.set_bounds(rect(named.place));
    for action in [Action::Click, Action::Focus, Action::ScrollIntoView] {
        node.add_action(action);
    }
    node
}
