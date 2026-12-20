//! The language engine of delurio-graph/0 (the desktop editor's plan, §5.1): what an editor asks of a folder of
//! graphs, answered through the buffers it has not saved. It has no GUI and does no I/O of its own: it is given a
//! `Workspace` (a folder, read through delurio-core's `Sources`, with the open buffers over it) and answers with plain
//! data, in the positions the editor speaks (`pos`). `delurio lsp` serves it over stdio; the desktop app calls it in
//! its own process.
//!
//! - `pos`: delurio-core's places (1-based line, UTF-16 column), byte offsets and LSP positions, converted at one place.
//! - `workspace`: the folder, its open buffers, and the `Send` snapshot a background task reads.
//! - `t0`: the tier that runs on every key: what a file says of itself, read again only where it changed.
//! - `diag`: findings placed on ranges, with the tier that gave them and their age.
//! - `index`: the symbol index, every id a graph gives or names, read with T0.
//! - `find`: where a name is given, and every place that names it, across the workspace's files.
//! - `hover`: what a name is, read where it is given.
//! - `outline`: a file's names, each inside the one it is written in.
//! - `complete`: what may be written at the caret: ids in scope, the keys and values the schema allows there, catalog
//!   keys, WAI-ARIA roles; `schema` reads what a file's schema allows at a place.
//! - `rename`: every place that names an id alone, given the new name, or why not (an expression or a read-only file
//!   names it).
//! - `views`: what the graph and design views draw, `delurio/model` (the flow at the caret) and `delurio/screens` (its
//!   screens), each with the version of its shape.

// delurio-core's error, which carries its place, is returned as it is there, not boxed
#![allow(clippy::result_large_err)]

pub mod complete;
pub mod diag;
pub mod find;
pub mod hover;
pub mod index;
pub mod outline;
pub mod pos;
pub mod rename;
pub mod schema;
pub mod t0;
pub mod views;
pub mod workspace;

pub use complete::{Completion, Item, What};
pub use diag::{Age, Diagnostic, Tier, Tokens};
pub use find::Location;
pub use hover::Hover;
pub use index::{Index, Kind, Role, Scope, Symbol};
pub use outline::Outline;
pub use pos::{Encoding, LineIndex, Place, Position, Range};
pub use rename::{Refusal, Rename};
pub use t0::T0;
pub use views::{FlowModel, MODEL_VERSION, Screens};
pub use workspace::{Change, Document, Snapshot, Workspace};
