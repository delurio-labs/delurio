//! The boxes and lines a flow is drawn as, and how large each is. The numbers are the panel's, and so is what a label
//! says: another number here, and the same flow looks different in the two.

use std::collections::HashSet;

use serde_json::{Value, json};

use crate::model::{Flow, State, Transition};

/// The most states a flow is drawn with.
pub const MAX_STATES: usize = 300;
/// The most transitions a flow is drawn with.
pub const MAX_TRANSITIONS: usize = 1500;

const START: &str = "__start__";
const START_SIZE: u32 = 14;
const NODE_HEIGHT: u32 = 58;
const NODE_LEAST: f64 = 150.0;
const NODE_PADDING: f64 = 36.0;
const TITLE_CHAR: f64 = 8.0;
const ID_CHAR: f64 = 7.2;
const LABEL_HEIGHT: u32 = 20;
const LABEL_MOST: usize = 160;
const LABEL_CHAR: usize = 7;
const LABEL_PADDING: usize = 14;
/// Room for the mark of a transition a person takes.
const LABEL_MARK: usize = 16;

/// What is laid out. Two that are equal have the same places, so it is also what a layout is kept by.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Graph {
    /// The start, the states, and what stands for a state that is not there.
    pub nodes: Vec<Node>,
    /// The line from the start, and the transitions that say where they go.
    pub edges: Vec<Edge>,
}

/// A box.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Node {
    /// The engine's name for it.
    pub id: String,
    /// What it stands for.
    pub kind: Kind,
    /// In the drawing's units, as each size and place here.
    pub width: u32,
    /// Its height.
    pub height: u32,
    /// It is drawn in the last row: the flow ends there.
    pub last: bool,
}

/// What a box stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Where the flow begins.
    Start,
    /// A state, by its index in the flow's.
    State(usize),
    /// A state that transitions go to and the flow has not, by the index of the first of them.
    Missing(usize),
}

/// A line from a box to another.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Edge {
    /// The engine's name for it.
    pub id: String,
    /// The transition it stands for, by its index in the flow's; none for the line from the start.
    pub transition: Option<usize>,
    /// The box it leaves, by its index.
    pub from: usize,
    /// The box it goes to, by its index.
    pub to: usize,
    /// What it says.
    pub label: Option<Label>,
}

/// What a line says: its event.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Label {
    /// Cut with an ellipsis where it is long.
    pub text: String,
    /// Its width.
    pub width: u32,
    /// Its height.
    pub height: u32,
}

impl Graph {
    /// The graph of a flow. `always` is the word for a transition with no event. None when the flow is too large to
    /// draw.
    #[must_use]
    pub fn of(flow: &Flow, always: &str) -> Option<Self> {
        let targeted = flow.transitions.iter().filter(|transition| transition.target.is_some()).count();
        if flow.states.len() > MAX_STATES || targeted > MAX_TRANSITIONS {
            return None;
        }
        let (mut nodes, mut edges) = (Vec::new(), Vec::new());
        let index = |id: &str| flow.states.iter().position(|state| state.id == id);
        let initial = flow.initial.as_deref().and_then(index);
        // the start stands before the states
        let first = usize::from(initial.is_some());
        if let Some(initial) = initial {
            nodes.push(Node {
                id: START.to_owned(),
                kind: Kind::Start,
                width: START_SIZE,
                height: START_SIZE,
                last: false,
            });
            edges.push(Edge {
                id: format!("{START}|initial"),
                transition: None,
                from: 0,
                to: first + initial,
                label: None,
            });
        }
        nodes.extend(flow.states.iter().enumerate().map(|(at, state)| Node {
            id: state.id.clone(),
            kind: Kind::State(at),
            width: node_width(&state.title, &state.id),
            height: NODE_HEIGHT,
            last: state.ends,
        }));

        let gated: HashSet<&str> = flow.states.iter().filter(|state| is_a_person_s(state)).map(|s| &*s.id).collect();
        let mut alternatives = Alternatives::default();
        for (at, transition) in flow.transitions.iter().enumerate() {
            let alternative = alternatives.next(transition);
            let (Some(target), Some(from)) = (&transition.target, index(&transition.from)) else { continue };
            let to = if let Some(to) = index(target) {
                first + to
            } else {
                let id = format!("missing:{target}");
                nodes.iter().position(|node| node.id == id).unwrap_or_else(|| {
                    let width = node_width(target, target);
                    nodes.push(Node { id, kind: Kind::Missing(at), width, height: NODE_HEIGHT, last: false });
                    nodes.len() - 1
                })
            };
            let event = transition.event.as_deref();
            edges.push(Edge {
                id: format!("{}|{}|{alternative}", transition.from, event.unwrap_or("always")),
                transition: Some(at),
                from: first + from,
                to,
                label: Some(Label::of(event.unwrap_or(always), gated.contains(&*transition.from))),
            });
        }
        Some(Self { nodes, edges })
    }

    /// The same with no box held to the last row.
    pub(crate) fn with_no_last_row(&self) -> Self {
        let mut graph = self.clone();
        graph.nodes.iter_mut().for_each(|node| node.last = false);
        graph
    }

    /// What the engine is given, in the form elkjs takes too: the panel's own input for the same flow.
    #[must_use]
    pub fn elk(&self) -> Value {
        let nodes = self.nodes.iter().map(|node| {
            let mut elk = json!({ "id": node.id, "width": node.width, "height": node.height });
            if node.last {
                elk["layoutOptions"] = json!({ "elk.layered.layering.layerConstraint": "LAST" });
            }
            elk
        });
        let edges = self.edges.iter().map(|edge| {
            let (from, to) = (&self.nodes[edge.from].id, &self.nodes[edge.to].id);
            let mut elk = json!({ "id": edge.id, "sources": [from], "targets": [to] });
            if let Some(label) = &edge.label {
                elk["labels"] = json!([{ "text": label.text, "width": label.width, "height": label.height }]);
            }
            elk
        });
        json!({
            "id": "root",
            "layoutOptions": {
                "elk.algorithm": "layered",
                "elk.direction": "DOWN",
                "elk.edgeRouting": "ORTHOGONAL",
                "elk.padding": "[top=24,left=24,bottom=24,right=24]",
                "elk.spacing.nodeNode": "36",
                "elk.spacing.edgeNode": "22",
                "elk.spacing.edgeEdge": "16",
                "elk.spacing.edgeLabel": "6",
                "elk.layered.spacing.nodeNodeBetweenLayers": "56",
                "elk.layered.spacing.edgeNodeBetweenLayers": "22",
                "elk.layered.considerModelOrder.strategy": "NODES_AND_EDGES",
            },
            "children": nodes.collect::<Vec<_>>(),
            "edges": edges.collect::<Vec<_>>(),
        })
    }
}

/// Which of its event's alternatives each transition is, as they come one after another.
#[derive(Default)]
struct Alternatives<'a> {
    of: Option<(&'a str, Option<&'a str>)>,
    next: usize,
}

impl<'a> Alternatives<'a> {
    fn next(&mut self, transition: &'a Transition) -> usize {
        let of = Some((&*transition.from, transition.event.as_deref()));
        if self.of != of {
            *self = Self { of, next: 0 };
        }
        self.next += 1;
        self.next - 1
    }
}

fn is_a_person_s(state: &State) -> bool {
    state.by.as_deref() == Some("human")
}

/// How many characters JavaScript counts in a text: the panel's sizes are by them.
fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

#[expect(clippy::cast_precision_loss, reason = "no text is that long")]
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a width is small and above zero")]
fn node_width(title: &str, id: &str) -> u32 {
    let text = (length(title) as f64 * TITLE_CHAR).max(length(id) as f64 * ID_CHAR);
    (text.max(NODE_LEAST) + NODE_PADDING).ceil() as u32
}

impl Label {
    fn of(event: &str, gated: bool) -> Self {
        let around = LABEL_PADDING + if gated { LABEL_MARK } else { 0 };
        let room = (LABEL_MOST - around) / LABEL_CHAR;
        let drawn = length(event).min(room);
        let text = if length(event) <= room { event.to_owned() } else { cut(event, room - 1) };
        let width = u32::try_from(drawn * LABEL_CHAR + around).unwrap_or(u32::MAX);
        Self { text, width, height: LABEL_HEIGHT }
    }
}

/// The start of a text, and an ellipsis. A character that would be cut in two is left out.
fn cut(text: &str, room: usize) -> String {
    let mut left = room;
    let fits = |c: &char| left.checked_sub(c.len_utf16()).map(|rest| left = rest).is_some();
    let mut start: String = text.chars().take_while(fits).collect();
    start.push('…');
    start
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(id: &str) -> State {
        let title = id.to_owned();
        State {
            id: id.to_owned(),
            title,
            by: None,
            description: None,
            ends: false,
            goal: false,
            invokes: None,
            place: None,
        }
    }

    fn flow(states: usize, transitions: &[(usize, Option<&str>)]) -> Flow {
        let of = |&(from, target): &(usize, Option<&str>)| Transition {
            from: format!("s{from}"),
            event: Some("GO".to_owned()),
            target: target.map(str::to_owned),
            guard: None,
            effects: vec![],
            say: None,
            place: None,
        };
        Flow {
            id: None,
            title: None,
            initial: None,
            states: (0..states).map(|n| state(&format!("s{n}"))).collect(),
            transitions: transitions.iter().map(of).collect(),
            at: None,
        }
    }

    #[test]
    fn a_label_is_cut_where_the_panel_cuts_it() {
        let of = |event: &str, gated| {
            let label = Label::of(event, gated);
            (label.text, label.width)
        };
        assert_eq!(of("PAY", false), ("PAY".to_owned(), 35));
        assert_eq!(of("PAY", true), ("PAY".to_owned(), 51));
        assert_eq!(of("ABCDEFGHIJKLMNOPQRST", false), ("ABCDEFGHIJKLMNOPQRST".to_owned(), 154));
        assert_eq!(of("ABCDEFGHIJKLMNOPQRSTU", false), ("ABCDEFGHIJKLMNOPQRS…".to_owned(), 154));
        // one that JavaScript counts as two is never halved
        assert_eq!(of(&"😀".repeat(11), false), (format!("{}…", "😀".repeat(9)), 154));
    }

    #[test]
    fn each_line_knows_its_transition_past_those_that_go_nowhere() {
        let graph = Graph::of(&flow(2, &[(0, None), (0, Some("s1")), (1, Some("gone")), (0, Some("gone"))]), "always");
        let graph = graph.expect("it is small");
        let lines: Vec<_> = graph.edges.iter().map(|edge| (&*edge.id, edge.transition, edge.from, edge.to)).collect();
        assert_eq!(lines, [("s0|GO|1", Some(1), 0, 1), ("s1|GO|0", Some(2), 1, 2), ("s0|GO|0", Some(3), 0, 2)]);
        assert_eq!(graph.nodes[2].kind, Kind::Missing(2));
    }

    #[test]
    fn a_flow_over_the_panel_s_bounds_is_not_drawn() {
        assert!(Graph::of(&flow(MAX_STATES, &[]), "always").is_some());
        assert!(Graph::of(&flow(MAX_STATES + 1, &[]), "always").is_none());
        assert!(Graph::of(&flow(1, &vec![(0, Some("s0")); MAX_TRANSITIONS]), "always").is_some());
        assert!(Graph::of(&flow(1, &vec![(0, Some("s0")); MAX_TRANSITIONS + 1]), "always").is_none());
    }
}
