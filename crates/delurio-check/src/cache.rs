//! A check's result kept by what it read, so the same texts are not checked twice (the plan's M1, "the cache"): a
//! part's check (T1) and the folder's (T2) are each a function of the texts they read and the settings they are given,
//! so where both are as they were, the result is the one a child gave then, without a child. A person who types and
//! takes it back, saves what a pause has checked already, or switches between two files of one unit, gets it at once.
//!
//! The key is the request's check and settings, and every file under the folder its reads hold (`plan::Reads::holds`,
//! in the folders the check looks into) with the text it reads there: the editor's buffer over the disk for a part,
//! the saved file for the folder; a file not there is part of it too. The reads are complete (tests/plan.rs: every part
//! of delurio's graphs checked through its reads alone finds what it finds on the whole folder), so two equal keys
//! are two equal checks. Each text is kept by its length and a 64-bit hash.
//!
//! What lies outside the folder on the disk (the project's file, the application's code under `--app`, a kit named
//! outside it, or in a folder that a link leads to) is not in the key: an editor that sees it change clears the cache (`clear`). Only what the texts decide
//! is kept: a check that ran (`Found`) or panicked; never one that ran out of memory (its limit decides that), was
//! killed, or ended otherwise.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hasher};
use std::sync::Arc;

use delurio_core::sources::{self, Sources};

use crate::child::Outcome;
use crate::plan::{Reads, files_under};
use crate::request::{Request, Run};

/// how many results a cache keeps, the least recently used given up first: one a part for a folder of 46 units, with
/// room for a few texts of the one being edited
pub const KEPT: usize = 64;

/// what a check read, as a result is kept by
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    run: Run,
    app: Option<String>,
    strict: bool,
    baseline: Option<(String, Text)>,
    /// the files under the folder its reads hold, in path order, and the editor's buffers outside it
    texts: Vec<(String, Text)>,
}

/// a file's text, as a key holds it
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Text {
    /// not there, or not a file
    Missing,
    Bytes {
        len: usize,
        hash: u64,
    },
}

impl Text {
    fn of(bytes: &[u8]) -> Text {
        let mut hasher = DefaultHasher::new();
        hasher.write(bytes);
        Text::Bytes { len: bytes.len(), hash: hasher.finish() }
    }

    fn read(path: &str) -> Text {
        sources::read(path).map_or(Text::Missing, |bytes| Text::of(&bytes))
    }
}

impl Key {
    /// the key of `request`, a check whose reads are `reads`, as `sources` hold the folder: the snapshot's buffers
    /// over the disk for a part's check (`Request::part`), the disk for the folder's (`Request::folder`)
    pub fn of(request: &Request, reads: &Reads, sources: &Arc<dyn Sources>) -> Key {
        sources::reading(sources.clone(), || {
            let mut files = Vec::new();
            files_under(reads.root(), &mut files);
            let mut texts: Vec<(String, Text)> =
                files.into_iter().filter(|f| reads.holds(f)).map(|f| (f.clone(), Text::read(&f))).collect();
            let root = reads.root();
            for b in &request.buffers {
                if !crate::plan::is_in(&b.path, root) {
                    let text = b.text.as_deref().map_or(Text::Missing, |t| Text::of(t.as_bytes()));
                    texts.push((b.path.clone(), text));
                }
            }
            texts.sort_by(|a, b| a.0.cmp(&b.0));
            Key {
                run: request.run.clone(),
                app: request.app.clone(),
                strict: request.strict,
                baseline: request.baseline.as_ref().map(|b| (b.clone(), Text::read(b))),
                texts,
            }
        })
    }

    /// how many files it holds
    pub fn files(&self) -> usize {
        self.texts.len()
    }
}

/// the results of the checks that ran, by what they read
#[derive(Debug)]
pub struct Cache {
    kept: VecDeque<(Key, Outcome)>,
    cap: usize,
}

impl Default for Cache {
    fn default() -> Self {
        Cache::new(KEPT)
    }
}

impl Cache {
    pub fn new(cap: usize) -> Cache {
        Cache { kept: VecDeque::new(), cap: cap.max(1) }
    }

    /// the result of a check that read what `key` holds, if one is kept
    pub fn get(&mut self, key: &Key) -> Option<Outcome> {
        let at = self.kept.iter().position(|(k, _)| k == key)?;
        let entry = self.kept.remove(at)?;
        let outcome = entry.1.clone();
        self.kept.push_back(entry);
        Some(outcome)
    }

    /// keeps the result of a check that read what `key` holds, where the texts alone decide it; whether it was kept
    pub fn put(&mut self, key: Key, outcome: &Outcome) -> bool {
        if !matches!(outcome, Outcome::Found { .. } | Outcome::Panicked { .. }) {
            return false;
        }
        self.kept.retain(|(k, _)| *k != key);
        if self.kept.len() == self.cap {
            self.kept.pop_front();
        }
        self.kept.push_back((key, outcome.clone()));
        true
    }

    /// forgets every result: something outside the folder that a check reads changed
    pub fn clear(&mut self) {
        self.kept.clear();
    }

    pub fn len(&self) -> usize {
        self.kept.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }
}
