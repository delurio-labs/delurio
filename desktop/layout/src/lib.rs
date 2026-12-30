//! Where the graph view draws a flow. [`Flow`] is the flow as the server that judges it reads it (`delurio/model`),
//! [`Graph`] the boxes and lines it comes to, with their sizes, and [`Layout`] the place of each. [`Layouts`] lays a
//! graph out and keeps what it laid out.
//!
//! The places are those delurio's panel gives the same flow: the same sizes and options, and an engine that gives what
//! the panel's elkjs gives. The cases in `tests/editor-corpus` hold both to it. Nothing here draws.
//!
//! [`Screens`] is what the flow's steps show, as the same server reads it (`delurio/screens`), for the design view. Its
//! wireframes have an arrangement and no places: the window gives them those.

mod graph;
mod layout;
mod model;
mod screens;

pub use graph::{Edge, Graph, Kind, Label, MAX_STATES, MAX_TRANSITIONS, Node};
pub use layout::{Layout, Layouts, NotLaid, Point, Rect, Route};
pub use model::{Flow, MODEL_VERSION, NotRead, State, Transition};
pub use screens::{Block, Element, Fact, Look, Row, Screen, Screens};
