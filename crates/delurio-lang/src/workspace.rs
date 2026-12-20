//! The folder an editor has open, and the buffers it has not saved. The engine does no I/O of its own: it reads the
//! folder through delurio-core's `Sources`, the disk (or what the editor gives in its place) with the open buffers
//! laid over it, so a check sees a buffer as if it were saved.
//!
//! A `Snapshot` is what a background task takes (the plan, §4.1): the buffers as they are at one moment, as shared
//! strings, `Send` and `Sync`, and cheap to take on every key. delurio-core keeps `Rc` and `RefCell` inside its YAML
//! reader, so its values are built inside the task, from the snapshot, and never cross threads; the task gives back
//! plain data.

use std::collections::BTreeMap;
use std::sync::Arc;

use delurio_core::nodepath;
use delurio_core::sources::{self, Disk, Overlay, Sources};

use crate::pos::{Encoding, LineIndex, Range, apply_change};

/// an open buffer: its text, the editor's version of it, and where its lines start
#[derive(Debug)]
pub struct Document {
    /// absolute and normal, as delurio-core names a buffer (`path.resolve`)
    pub path: String,
    pub text: Arc<str>,
    /// the editor's version (LSP's `version`), which only grows
    pub version: i32,
    pub lines: LineIndex,
}

impl Document {
    fn new(path: String, text: Arc<str>, version: i32) -> Document {
        let lines = LineIndex::new(&text);
        Document { path, text, version, lines }
    }
}

/// one change of a buffer, as LSP sends it (`TextDocumentContentChangeEvent`): a range and its new text, or the whole
/// text when there is no range
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub range: Option<Range>,
    pub text: String,
}

/// a buffer's name: the path made absolute and normal, as delurio-core's `Overlay` keys it
pub fn key(path: &str) -> String {
    if std::path::Path::new(path).is_absolute() {
        let n = nodepath::normalize(path);
        match n.strip_suffix('/') {
            Some(s) if !s.is_empty() => s.to_string(),
            _ => n,
        }
    } else {
        nodepath::resolve1(path)
    }
}

/// a folder, and the buffers open over it
pub struct Workspace {
    root: Arc<str>,
    under: Arc<dyn Sources>,
    docs: Arc<BTreeMap<String, Arc<Document>>>,
    /// how many times the buffers changed: a snapshot's age
    generation: u64,
}

impl Workspace {
    /// the folder `root`, read from `under` wherever no buffer is open
    pub fn new(root: &str, under: Arc<dyn Sources>) -> Workspace {
        Workspace { root: key(root).into(), under, docs: Arc::default(), generation: 0 }
    }

    /// the folder `root` on the disk
    pub fn on_disk(root: &str) -> Workspace {
        Workspace::new(root, Arc::new(Disk))
    }

    /// the folder, absolute and normal
    pub fn root(&self) -> &str {
        &self.root
    }

    /// a buffer opened (`didOpen`), or its whole text replaced
    pub fn open(&mut self, path: &str, text: impl Into<Arc<str>>, version: i32) {
        let path = key(path);
        let doc = Arc::new(Document::new(path.clone(), text.into(), version));
        Arc::make_mut(&mut self.docs).insert(path, doc);
        self.generation += 1;
    }

    /// a buffer changed (`didChange`), its changes applied in order, each to the text the one before left; false,
    /// with nothing changed, when no buffer of that path is open
    pub fn change(&mut self, path: &str, changes: &[Change], version: i32, enc: Encoding) -> bool {
        let path = key(path);
        let Some(doc) = self.docs.get(&path) else { return false };
        let mut text: String = doc.text.to_string();
        for c in changes {
            text = match c.range {
                Some(range) => apply_change(&text, range, &c.text, enc),
                None => c.text.clone(),
            };
        }
        let doc = Arc::new(Document::new(path.clone(), text.into(), version));
        Arc::make_mut(&mut self.docs).insert(path, doc);
        self.generation += 1;
        true
    }

    /// a buffer closed or saved (`didClose`): its file reads from the disk again
    pub fn close(&mut self, path: &str) {
        if Arc::make_mut(&mut self.docs).remove(&key(path)).is_some() {
            self.generation += 1;
        }
    }

    /// the open buffer of a path
    pub fn document(&self, path: &str) -> Option<&Arc<Document>> {
        self.docs.get(&key(path))
    }

    /// the buffers as they are now, for a task on another thread
    pub fn snapshot(&self) -> Snapshot {
        let mut overlay = Overlay::new(self.under.clone());
        for (path, doc) in self.docs.iter() {
            overlay.put(path, doc.text.clone());
        }
        Snapshot {
            root: self.root.clone(),
            docs: self.docs.clone(),
            sources: Arc::new(overlay),
            generation: self.generation,
        }
    }
}

/// the folder with its buffers at one moment: `Send` and `Sync`; later changes to the workspace do not reach it
#[derive(Clone)]
pub struct Snapshot {
    root: Arc<str>,
    docs: Arc<BTreeMap<String, Arc<Document>>>,
    sources: Arc<Overlay>,
    generation: u64,
}

impl Snapshot {
    pub fn root(&self) -> &str {
        &self.root
    }

    /// how many times the workspace's buffers had changed when it was taken: of two snapshots, the later has the
    /// larger
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// the open buffer of a path
    pub fn document(&self, path: &str) -> Option<&Arc<Document>> {
        self.docs.get(&key(path))
    }

    /// the open buffers, by path
    pub fn documents(&self) -> impl Iterator<Item = &Arc<Document>> {
        self.docs.values()
    }

    /// the file's text: its buffer's, else what the sources under it hold; None when it cannot be read as text
    pub fn text(&self, path: &str) -> Option<Arc<str>> {
        if let Some(doc) = self.document(path) {
            return Some(doc.text.clone());
        }
        let bytes = self.sources.read(path).ok()?;
        String::from_utf8(bytes).ok().map(Into::into)
    }

    /// the folder's files as delurio-core reads them: the buffers over the sources under them
    pub fn sources(&self) -> Arc<dyn Sources> {
        self.sources.clone()
    }

    /// `run`, with every read delurio-core makes on this thread (and on the threads it starts) from this snapshot
    pub fn reading<T>(&self, run: impl FnOnce() -> T) -> T {
        sources::reading(self.sources(), run)
    }
}
