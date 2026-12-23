//! The folder an editor has open, and the buffers it has not saved. The engine does no I/O of its own: it reads the
//! folder through delurio-core's `Sources`, the disk (or what the editor gives in its place) with the open buffers
//! laid over it, so a check sees a buffer as if it were saved.
//!
//! A `Snapshot` is what a background task takes (the plan, §4.1): the buffers as they are at one moment, as shared
//! strings, `Send` and `Sync`, and cheap to take on every key. delurio-core keeps `Rc` and `RefCell` inside its YAML
//! reader, so its values are built inside the task, from the snapshot, and never cross threads; the task gives back
//! plain data.

use std::collections::{BTreeMap, VecDeque};
use std::ops::Range as Span;
use std::sync::Arc;

use delurio_core::nodepath;
use delurio_core::sources::{self, Disk, Overlay, Sources};

use crate::pos::{Encoding, LineIndex, Range};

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

/// one change of a file's text: the bytes `start..old_end` of the text before it became `start..new_end`, at the
/// workspace's generation `generation`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Edit {
    generation: u64,
    start: usize,
    old_end: usize,
    new_end: usize,
}

impl Edit {
    /// the change that makes `old` into `new`: what lies between their common start and their common end; None when
    /// they are equal
    fn between(generation: u64, old: &str, new: &str) -> Option<Edit> {
        if old == new {
            return None;
        }
        let (a, b) = (old.as_bytes(), new.as_bytes());
        let mut start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        while !old.is_char_boundary(start) {
            start -= 1;
        }
        let most = a.len().min(b.len()) - start;
        let mut tail = a.iter().rev().zip(b.iter().rev()).take(most).take_while(|(x, y)| x == y).count();
        while !old.is_char_boundary(a.len() - tail) || !new.is_char_boundary(b.len() - tail) {
            tail -= 1;
        }
        Some(Edit { generation, start, old_end: a.len() - tail, new_end: b.len() - tail })
    }

    /// where a range's start goes: on, past what was put in its place when it was in what changed
    fn start(&self, at: usize) -> usize {
        if at < self.start {
            at
        } else if at >= self.old_end {
            at - self.old_end + self.new_end
        } else {
            self.start
        }
    }

    /// where a range's end goes: what is typed right after it is not taken into it
    fn end(&self, at: usize) -> usize {
        if at <= self.start {
            at
        } else if at >= self.old_end {
            at - self.old_end + self.new_end
        } else {
            self.new_end
        }
    }
}

/// how a file's text changed while the workspace held it: its changes from the generation `from` on (an older one
/// was let go, or the file changed where the workspace did not see how)
#[derive(Clone, Debug, Default)]
struct History {
    from: u64,
    edits: VecDeque<Edit>,
}

/// how many changes of one file are kept to move an older finding's range through: about an hour of typing
const KEPT_EDITS: usize = 4096;

impl History {
    fn push(&mut self, edit: Edit) {
        if self.edits.len() == KEPT_EDITS
            && let Some(old) = self.edits.pop_front()
        {
            self.from = old.generation;
        }
        self.edits.push_back(edit);
    }

    /// whether the text changed after the generation `since`
    fn changed_since(&self, since: u64) -> bool {
        self.from > since || self.edits.back().is_some_and(|e| e.generation > since)
    }
}

/// a folder, and the buffers open over it
pub struct Workspace {
    root: Arc<str>,
    under: Arc<dyn Sources>,
    docs: Arc<BTreeMap<String, Arc<Document>>>,
    /// how each file's text changed, by path
    history: Arc<BTreeMap<String, Arc<History>>>,
    /// how many times the buffers changed: a snapshot's age
    generation: u64,
}

impl Workspace {
    /// the folder `root`, read from `under` wherever no buffer is open
    pub fn new(root: &str, under: Arc<dyn Sources>) -> Workspace {
        Workspace { root: key(root).into(), under, docs: Arc::default(), history: Arc::default(), generation: 0 }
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
        let text: Arc<str> = text.into();
        self.generation += 1;
        let before = self.text_now(&path);
        self.record(&path, before.as_deref(), &text);
        let doc = Arc::new(Document::new(path.clone(), text, version));
        Arc::make_mut(&mut self.docs).insert(path, doc);
    }

    /// a buffer changed (`didChange`), its changes applied in order, each to the text the one before left; false,
    /// with nothing changed, when no buffer of that path is open
    pub fn change(&mut self, path: &str, changes: &[Change], version: i32, enc: Encoding) -> bool {
        let path = key(path);
        let Some(doc) = self.docs.get(&path) else { return false };
        self.generation += 1;
        let generation = self.generation;
        let mut text: String = doc.text.to_string();
        let mut lines = doc.lines.clone();
        let mut edits = Vec::with_capacity(changes.len());
        for c in changes {
            text = match c.range {
                Some(range) => {
                    let bytes = lines.bytes(&text, range, enc);
                    let new_end = bytes.start + c.text.len();
                    edits.push(Edit { generation, start: bytes.start, old_end: bytes.end, new_end });
                    text.replace_range(bytes.clone(), &c.text);
                    lines.change(&text, bytes, new_end);
                    text
                }
                None => {
                    edits.extend(Edit::between(generation, &text, &c.text));
                    lines = LineIndex::new(&c.text);
                    c.text.clone()
                }
            };
        }
        let history = self.history_of(&path);
        edits.into_iter().filter(|e| e.old_end > e.start || e.new_end > e.start).for_each(|e| history.push(e));
        let doc = Arc::new(Document { path: path.clone(), text: text.into(), version, lines });
        Arc::make_mut(&mut self.docs).insert(path, doc);
        true
    }

    /// a buffer closed or saved (`didClose`): its file reads from the disk again
    pub fn close(&mut self, path: &str) {
        let path = key(path);
        let Some(doc) = Arc::make_mut(&mut self.docs).remove(&path) else { return };
        self.generation += 1;
        let disk = self.text_now(&path);
        match disk {
            Some(disk) => self.record(&path, Some(&doc.text), &disk),
            None => self.history_of(&path).from = self.generation,
        }
    }

    /// a file changed on the disk where no buffer of it is open (an editor's `didChangeWatchedFiles`: a pull, a
    /// branch switch, another program): the workspace did not see how, so a finding older than this is placed
    /// again, not moved
    pub fn changed_on_disk(&mut self, path: &str) {
        let path = key(path);
        if self.docs.contains_key(&path) {
            return;
        }
        self.generation += 1;
        self.history_of(&path).from = self.generation;
    }

    /// the file's text as the workspace reads it now: its buffer's, else the disk's
    fn text_now(&self, path: &str) -> Option<Arc<str>> {
        if let Some(doc) = self.docs.get(path) {
            return Some(doc.text.clone());
        }
        let bytes = self.under.read(path).ok()?;
        String::from_utf8(bytes).ok().map(Into::into)
    }

    fn history_of(&mut self, path: &str) -> &mut History {
        let history = Arc::make_mut(&mut self.history).entry(path.to_string()).or_default();
        Arc::make_mut(history)
    }

    /// the change from `before` to `after` of a file, at the current generation; with no text before (a file not
    /// on the disk), nothing to move a finding through
    fn record(&mut self, path: &str, before: Option<&str>, after: &str) {
        let generation = self.generation;
        match before {
            Some(before) => {
                if let Some(edit) = Edit::between(generation, before, after) {
                    self.history_of(path).push(edit);
                }
            }
            None => self.history_of(path).from = generation,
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
            history: self.history.clone(),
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
    history: Arc<BTreeMap<String, Arc<History>>>,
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

    /// whether the file's text changed after the generation `since` (an older snapshot's): as the workspace saw it
    /// change, through its buffers and `changed_on_disk`
    pub fn changed_since(&self, since: u64, path: &str) -> bool {
        self.history.get(&key(path)).is_some_and(|h| h.changed_since(since))
    }

    /// whether any file's text changed after the generation `since`
    pub fn any_changed_since(&self, since: u64) -> bool {
        since < self.generation && self.history.values().any(|h| h.changed_since(since))
    }

    /// a byte range of the file's text at the generation `since` (an older snapshot's), moved through every change
    /// of the file after it to where it is in this snapshot's text: a range in what changed shrinks to what was put
    /// there, and what is typed right after it is not taken into it. None when a change after `since` was not kept
    /// or not seen (`changed_on_disk`)
    pub fn moved(&self, path: &str, since: u64, bytes: Span<usize>) -> Option<Span<usize>> {
        let Some(history) = self.history.get(&key(path)) else { return Some(bytes) };
        if history.from > since {
            return None;
        }
        let first = history.edits.partition_point(|e| e.generation <= since);
        let (mut start, mut end) = (bytes.start, bytes.end);
        for edit in history.edits.range(first..) {
            start = edit.start(start);
            end = edit.end(end).max(start);
        }
        Some(start..end)
    }

    /// `run`, with every read delurio-core makes on this thread (and on the threads it starts) from this snapshot
    pub fn reading<T>(&self, run: impl FnOnce() -> T) -> T {
        sources::reading(self.sources(), run)
    }
}
