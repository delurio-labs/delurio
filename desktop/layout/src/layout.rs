//! The engine, and what it laid out. ELK's layered layout is taken from ferrigura-elk, a port of it to Rust that gives
//! elkjs's places; elkjs itself, in a JavaScript engine, takes seconds for a flow this lays out in milliseconds.

use std::{
    collections::HashMap,
    io,
    sync::{Arc, Mutex, PoisonError},
    thread,
};

use ferrigura_elk::{
    elkjs_0_12,
    json::{JsonEdge, JsonNode, JsonPoint},
};

use crate::graph::Graph;

/// How many layouts are kept: every flow of a large folder, small as they are.
const KEPT: usize = 512;

/// The engine follows a flow's steps by calling itself, so its stack is made for the longest way of the largest flow.
const STACK: usize = 64 << 20;

/// The place of each box and line of a [`Graph`], in the graph's order.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// The boxes.
    pub nodes: Vec<Rect>,
    /// The lines.
    pub edges: Vec<Route>,
    /// How wide the whole drawing is.
    pub width: f64,
    /// How high it is.
    pub height: f64,
}

/// A place in the drawing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    /// From the left.
    pub x: f64,
    /// From the top.
    pub y: f64,
}

/// The place and the size of a box or a label.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// From the left.
    pub x: f64,
    /// From the top.
    pub y: f64,
    /// Its width.
    pub width: f64,
    /// Its height.
    pub height: f64,
}

/// The way of a line.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    /// Its start, its bends and its end.
    pub points: Vec<Point>,
    /// Where its label stands.
    pub label: Option<Rect>,
}

/// Why a graph has no places.
#[derive(Clone, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum NotLaid {
    /// The engine cannot lay it out.
    #[error("the flow cannot be laid out: {0}")]
    Failed(String),
    /// The engine did not start.
    #[error("the layout could not be started")]
    NotStarted(#[source] Arc<io::Error>),
}

/// Lays graphs out, and keeps each layout by its graph: a flow that changed in nothing that is drawn has its places at
/// once. The least lately used go first.
#[derive(Debug, Default)]
pub struct Layouts {
    kept: Mutex<Kept>,
}

#[derive(Debug, Default)]
struct Kept {
    layouts: HashMap<Arc<Graph>, (Arc<Layout>, u64)>,
    /// How often any was asked for.
    asked: u64,
}

impl Layouts {
    /// The layout of a graph that was laid out before.
    pub fn kept(&self, graph: &Graph) -> Option<Arc<Layout>> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.asked += 1;
        let now = kept.asked;
        let (layout, used) = kept.layouts.get_mut(graph)?;
        *used = now;
        Some(Arc::clone(layout))
    }

    /// The layout of a graph. It takes milliseconds, and for the largest graphs a second or more: call it off the
    /// thread that draws.
    ///
    /// # Errors
    ///
    /// When the engine cannot lay the graph out.
    pub fn lay(&self, graph: &Arc<Graph>) -> Result<Arc<Layout>, NotLaid> {
        if let Some(layout) = self.kept(graph) {
            return Ok(layout);
        }
        let layout = Arc::new(lay_whole(graph)?);
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.layouts.len() >= KEPT {
            let oldest = kept.layouts.iter().min_by_key(|(_, (_, used))| *used).map(|(graph, _)| Arc::clone(graph));
            oldest.map(|graph| kept.layouts.remove(&graph));
        }
        let now = kept.asked;
        kept.layouts.insert(Arc::clone(graph), (Arc::clone(&layout), now));
        Ok(layout)
    }
}

/// ELK fails on some graphs where the flow goes on from a state it ends in, a mistake that is there while it is
/// written. Such a flow is laid out with its ends wherever they fall.
fn lay_whole(graph: &Graph) -> Result<Layout, NotLaid> {
    match run(graph) {
        Err(NotLaid::Failed(_)) if graph.nodes.iter().any(|node| node.last) => run(&graph.with_no_last_row()),
        laid => laid,
    }
}

/// Runs the engine on a thread of its own, which has the stack it needs and ends alone when the engine panics.
fn run(graph: &Graph) -> Result<Layout, NotLaid> {
    let mut elk = graph.elk();
    // the engine knows the algorithm by its whole name
    elk["layoutOptions"]["elk.algorithm"] = "org.eclipse.elk.layered".into();
    let elk: JsonNode = serde_json::from_value(elk).map_err(|error| NotLaid::Failed(error.to_string()))?;
    let engine = move || elkjs_0_12::layout_graph_owned(elk);
    let engine = thread::Builder::new().name("layout".to_owned()).stack_size(STACK).spawn(engine);
    let laid = engine.map_err(|error| NotLaid::NotStarted(Arc::new(error)))?.join();
    let laid = laid.map_err(|_| NotLaid::Failed("the engine panicked".to_owned()))?;
    Ok(read(&laid.map_err(|error| NotLaid::Failed(error.to_string()))?))
}

fn read(laid: &JsonNode) -> Layout {
    let rect = |x: Option<f64>, y: Option<f64>, width: Option<f64>, height: Option<f64>| {
        let [x, y, width, height] = [x, y, width, height].map(Option::unwrap_or_default);
        Rect { x, y, width, height }
    };
    let route = |edge: &JsonEdge| {
        let ends = edge.sections.first().map(|section| {
            let bends = section.bend_points.iter().copied();
            section.start_point.into_iter().chain(bends).chain(section.end_point)
        });
        Route {
            points: ends.into_iter().flatten().map(|JsonPoint { x, y }| Point { x, y }).collect(),
            label: edge.labels.first().map(|label| rect(label.x, label.y, label.width, label.height)),
        }
    };
    Layout {
        nodes: laid.children.iter().map(|node| rect(node.x, node.y, node.width, node.height)).collect(),
        edges: laid.edges.iter().map(route).collect(),
        width: laid.width.unwrap_or_default(),
        height: laid.height.unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Edge, Kind, Node};

    /// A graph of so many boxes with these lines; the boxes of `last` are held to the last row.
    fn graph(nodes: usize, lines: &[(usize, usize)], last: &[usize]) -> Arc<Graph> {
        let node =
            |at| Node { id: format!("s{at}"), kind: Kind::State(at), width: 186, height: 58, last: last.contains(&at) };
        let edge = |(at, &(from, to))| Edge { id: format!("e{at}"), transition: Some(at), from, to, label: None };
        Arc::new(Graph { nodes: (0..nodes).map(node).collect(), edges: lines.iter().enumerate().map(edge).collect() })
    }

    #[test]
    fn what_was_laid_out_is_given_again_and_the_least_used_goes() {
        let layouts = Layouts::default();
        let first = graph(1, &[], &[]);
        assert!(layouts.kept(&first).is_none());
        let laid = layouts.lay(&first).expect("it can be laid out");
        // by what it holds, not by which it is
        assert!(Arc::ptr_eq(&laid, &layouts.lay(&graph(1, &[], &[])).expect("it is kept")));

        let other = |n: usize| {
            let mut other = Graph::clone(&first);
            other.nodes[0].width += u32::try_from(n).expect("it is small");
            Arc::new(other)
        };
        for n in 1..KEPT {
            layouts.lay(&other(n)).expect("it can be laid out");
        }
        assert!(layouts.kept(&first).is_some());
        layouts.lay(&other(KEPT)).expect("it can be laid out");
        assert!(layouts.kept(&first).is_some() && layouts.kept(&other(1)).is_none());
        assert_eq!(layouts.kept.lock().expect("no test failed in it").layouts.len(), KEPT);
    }

    #[test]
    fn a_flow_that_goes_on_from_its_end_is_laid_out_all_the_same() {
        // elkjs fails on it
        let lines = [(0, 1), (1, 2), (2, 0), (2, 3), (3, 2), (1, 3)];
        let ends = (0..4).flat_map(|a| (0..4).map(move |b| [a, b]));
        let failing: Vec<_> = ends.map(|ends| graph(4, &lines, &ends)).filter(|graph| run(graph).is_err()).collect();
        assert!(!failing.is_empty(), "there is one the engine fails on");
        for graph in failing {
            let laid = Layouts::default().lay(&graph).expect("it is laid out with no last row");
            assert!(laid.edges.iter().all(|route| route.points.len() >= 2));
        }
    }

    #[test]
    fn the_longest_way_of_the_largest_flow_is_laid_out() {
        let lines: Vec<_> = (1..300).map(|at| (at - 1, at)).collect();
        let laid = Layouts::default().lay(&graph(300, &lines, &[299])).expect("it can be laid out");
        assert!(laid.nodes.windows(2).all(|pair| pair[0].y < pair[1].y));
    }

    #[test]
    fn a_flow_with_no_state_is_an_empty_drawing() {
        let laid = Layouts::default().lay(&graph(0, &[], &[])).expect("it can be laid out");
        assert!(laid.nodes.is_empty() && laid.edges.is_empty());
    }
}
