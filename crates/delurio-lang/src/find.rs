//! Where a name is given, and every place that names it (the desktop editor's plan, §5.1: "definition and references
//! for every id a graph names"), across a workspace's files: a ui's state to its flow's, a flow's action to its
//! domain's, a page's frame to its nav's, a flow named by id to its flow.yaml, a catalog key to each locale's. Read
//! from the symbol index (`index`), which T0 keeps as the person types, and answered as places in each file's text
//! (`Location`), which the client's positions convert to and from (`pos`).
//!
//! On a name that is given, its definition is where it is given, itself among them: an event is given by each state
//! that handles it, a catalog key by each locale, an action of a split domain by each file that writes of it, so the
//! person sees the others. Its references are every place `Index::same_thing` says names it; a name given nowhere
//! (a state misspelt) has no definition and still has its references.

use std::ops::Range as Span;

use serde::Serialize;

use crate::index::{Index, Located};
use crate::pos::{Encoding, LineIndex, Position, Range};
use crate::workspace::{Snapshot, key};

/// a place in a file: its path (absolute and normal, as `workspace::key` gives it) and the bytes of the name there
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Location {
    pub path: String,
    pub bytes: Span<usize>,
}

impl Location {
    fn of((path, s): Located) -> Location {
        Location { path: path.to_string(), bytes: s.bytes.clone() }
    }

    /// its range in the file's text in the snapshot, in the client's positions; None when the snapshot has no text
    /// there (the file is gone)
    pub fn range_in(&self, snap: &Snapshot, enc: Encoding) -> Option<Range> {
        with_lines(snap, &self.path, |text, lines| {
            let end = self.bytes.end.min(text.len());
            lines.range(text, self.bytes.start.min(end)..end, enc)
        })
    }
}

/// the file's text in the snapshot with its lines: the open buffer's, else counted once here
fn with_lines<T>(snap: &Snapshot, path: &str, run: impl FnOnce(&str, &LineIndex) -> T) -> Option<T> {
    let text = snap.text(path)?;
    match snap.document(path) {
        Some(doc) if std::sync::Arc::ptr_eq(&doc.text, &text) => Some(run(&text, &doc.lines)),
        _ => Some(run(&text, &LineIndex::new(&text))),
    }
}

/// the byte offset in a file's text in the snapshot of a client's position; None when the snapshot has no text there
pub fn offset_in(snap: &Snapshot, path: &str, pos: Position, enc: Encoding) -> Option<usize> {
    with_lines(snap, path, |text, lines| lines.offset(text, pos, enc))
}

/// where the name at a byte offset of a file is given (`Index::resolve`), in the order of their files and places;
/// none where no name is, or where it is given nowhere
pub fn definition(index: &Index, path: &str, offset: usize) -> Vec<Location> {
    let path = key(path);
    let Some(at) = index.at(&path, offset) else { return Vec::new() };
    index.resolve(at).into_iter().map(Location::of).collect()
}

/// every place that names what the name at a byte offset of a file names (`Index::references`): where it is named
/// alone and where an expression reads it; with `given` (LSP's `includeDeclaration`), where it is given too
pub fn references(index: &Index, path: &str, offset: usize, given: bool) -> Vec<Location> {
    let path = key(path);
    let Some(at) = index.at(&path, offset) else { return Vec::new() };
    index.references(at, given).into_iter().map(Location::of).collect()
}
