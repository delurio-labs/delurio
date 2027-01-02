//! The lines of the record, and the acts they tell when they are put together.

use std::collections::HashMap;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::act::{Act, Ended, EndedBy, Evidence, Judgement, Touch};
use crate::repository::Checkout;
use crate::time::Time;

/// The version of the lines this release writes. A field that is added keeps it: a reader leaves out what it does not
/// know. It rises when an older reader would tell an act wrongly.
pub(crate) const VERSION: u32 = 1;

/// How long a session whose program cannot be looked for may be silent before it is taken for over.
const SILENCE_MILLIS: u64 = 24 * 60 * 60 * 1000;

/// What happened. An event's name, `act` and `at`, and an act's `repository` and `gitCommonDir`, are where they are in
/// every version, so that an older release erases what a newer one wrote ([`Envelope`]).
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub(crate) enum Event {
    /// the first line of the file: `id` is new each time the file is written anew, and nothing is to be erased before
    /// `due`
    Record {
        id: String,
        due: Time,
    },
    Act(Box<Act>),
    /// steps told after the act began
    Step {
        act: String,
        touches: Vec<Touch>,
    },
    /// evidence, and the steps it leads to where the act's were unknown
    Evidence {
        act: String,
        evidence: Box<Evidence>,
        touches: Vec<Touch>,
    },
    Judgement {
        act: String,
        evidence: String,
        #[serde(flatten)]
        judgement: Judgement,
    },
    End {
        act: String,
        by: EndedBy,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Line {
    v: u32,
    pub(crate) at: Time,
    #[serde(flatten)]
    pub(crate) event: Event,
}

impl Line {
    pub(crate) fn new(at: Time, event: Event) -> Self {
        Self { v: VERSION, at, event }
    }

    pub(crate) fn written(&self) -> io::Result<String> {
        Ok(serde_json::to_string(self)? + "\n")
    }
}

/// What every version's lines say alike.
#[derive(Debug, Deserialize)]
pub(crate) struct Envelope {
    pub(crate) event: String,
    #[serde(default)]
    pub(crate) act: Option<String>,
    #[serde(default)]
    repository: Option<String>,
    #[serde(default, rename = "gitCommonDir")]
    git_common_dir: Option<String>,
}

impl Envelope {
    /// `None` for a line that is broken
    pub(crate) fn of(line: &[u8]) -> Option<Self> {
        serde_json::from_slice(line).ok()
    }

    /// the worktree of an act's line
    pub(crate) fn checkout(&self) -> Option<Checkout> {
        let folder = self.repository.clone()?;
        Some(Checkout { folder, git_common_dir: self.git_common_dir.clone(), commit: None })
    }
}

/// What the record holds.
#[derive(Debug, Default)]
pub struct Acts {
    acts: Vec<Act>,
    by_id: HashMap<String, usize>,
    last_seen: HashMap<String, Time>,
    newer: usize,
    broken: usize,
}

impl Acts {
    /// Every act, in the order they began.
    #[must_use]
    pub fn all(&self) -> &[Act] {
        &self.acts
    }

    /// The acts of a repository in every worktree of it, newest first.
    pub fn of<'a>(&'a self, repository: &'a Checkout) -> impl Iterator<Item = &'a Act> {
        self.acts.iter().rev().filter(|act| act.checkout.is_of(repository))
    }

    /// One act.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Act> {
        self.by_id.get(id).and_then(|&at| self.acts.get(at))
    }

    /// How many lines a newer delurio wrote that this one cannot read. Whoever shows the acts says so: an act may have
    /// more to it than is shown.
    #[must_use]
    pub fn newer(&self) -> usize {
        self.newer
    }

    /// How many lines are broken, as one is whose writer died in the middle of it.
    #[must_use]
    pub fn broken(&self) -> usize {
        self.broken
    }

    /// Whether an act was left without an end by a session that is over: its program is gone or, where that cannot be
    /// told, nothing was heard of it for a day. [`crate::Record::end_abandoned`] ends such an act; who only reads the
    /// record writes nothing, and says it so.
    #[must_use]
    pub fn is_left(&self, act: &Act, now: Time) -> bool {
        let silent =
            || self.last_seen(&act.who.session).is_none_or(|last| last.0.saturating_add(SILENCE_MILLIS) < now.0);
        let runs = act.who.program.as_ref().and_then(crate::Program::runs);
        act.ended.is_none() && runs.map_or_else(silent, |runs| !runs)
    }

    /// when the session last did or told anything
    pub(crate) fn last_seen(&self, session: &str) -> Option<Time> {
        self.last_seen.get(session).copied()
    }

    /// Takes in whole lines, in their order.
    pub(crate) fn take(&mut self, lines: &[u8]) {
        for line in lines.split(|b| *b == b'\n').filter(|line| !line.is_empty()) {
            match serde_json::from_slice::<Line>(line) {
                Ok(line) if line.v <= VERSION => self.apply(line),
                _ => match Envelope::of(line) {
                    // an event or a word of it that this release has not heard of
                    Some(_) => self.newer += 1,
                    None => self.broken += 1,
                },
            }
        }
    }

    fn apply(&mut self, line: Line) {
        let at = line.at;
        match line.event {
            Event::Record { .. } => {}
            Event::Act(mut act) => {
                act.started_at = at;
                for evidence in &mut act.evidence {
                    evidence.given_at = at;
                }
                self.saw(&act.who.session.clone(), at);
                self.by_id.insert(act.id.clone(), self.acts.len());
                self.acts.push(*act);
            }
            Event::Step { act, touches } => self.change(&act, at, |act| act.add(touches)),
            Event::Evidence { act, mut evidence, touches } => self.change(&act, at, |act| {
                evidence.given_at = at;
                act.evidence.push(*evidence);
                act.add(touches);
            }),
            // told by another session as a rule: no sign that the act's own is there
            Event::Judgement { act, evidence, mut judgement } => {
                judgement.at = at;
                if let Some(evidence) =
                    self.get_mut(&act).and_then(|act| act.evidence.iter_mut().find(|e| e.id == evidence))
                {
                    evidence.judgement = Some(judgement);
                }
            }
            // the first end is the end
            Event::End { act, by } => {
                if let Some(act) = self.get_mut(&act) {
                    act.ended.get_or_insert(Ended { at, by });
                }
            }
        }
    }

    fn get_mut(&mut self, id: &str) -> Option<&mut Act> {
        self.by_id.get(id).and_then(|&at| self.acts.get_mut(at))
    }

    fn change(&mut self, id: &str, at: Time, change: impl FnOnce(&mut Act)) {
        let Some(act) = self.get_mut(id) else { return };
        change(act);
        let session = act.who.session.clone();
        self.saw(&session, at);
    }

    fn saw(&mut self, session: &str, at: Time) {
        let last = self.last_seen.entry(session.to_string()).or_default();
        *last = at.max(*last);
    }
}

/// Reads the record, and follows it as it grows. It takes no lock, so it never holds up a writer, and it takes in only
/// whole lines.
#[derive(Debug)]
pub struct Reader {
    file: PathBuf,
    acts: Acts,
    first: Vec<u8>,
    read: u64,
}

impl Reader {
    pub(crate) fn new(file: PathBuf) -> Self {
        Self { file, acts: Acts::default(), first: Vec::new(), read: 0 }
    }

    /// What was read so far.
    #[must_use]
    pub fn acts(&self) -> &Acts {
        &self.acts
    }

    /// Takes in what was written since; whether there was anything. A record that is not there holds no acts.
    ///
    /// # Errors
    /// When the record is there and cannot be read (`D:readActs.RECORD_UNREADABLE)`: that is not the same as no acts, and
    /// what was read before stays.
    pub fn refresh(&mut self) -> io::Result<bool> {
        let mut file = match std::fs::File::open(&self.file) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let had = self.read > 0;
                self.start_over();
                return Ok(had);
            }
            Err(e) => return Err(e),
        };
        // the file was written anew, by an erasing, when its first line is another
        let mut first = vec![0; self.first.len()];
        let is_same = self.read > 0 && file.metadata()?.len() >= self.read && {
            file.read_exact(&mut first)?;
            first == self.first
        };
        let from = if is_same { self.read } else { 0 };
        file.seek(SeekFrom::Start(from))?;
        let mut new = Vec::new();
        file.read_to_end(&mut new)?;
        // what comes after the last line's end is still being written
        new.truncate(new.iter().rposition(|b| *b == b'\n').map_or(0, |end| end + 1));
        if !is_same {
            self.start_over();
            self.first = new.split_inclusive(|b| *b == b'\n').next().unwrap_or_default().to_vec();
        }
        self.acts.take(&new);
        self.read = from + new.len() as u64;
        Ok(!is_same || !new.is_empty())
    }

    fn start_over(&mut self) {
        (self.acts, self.first, self.read) = (Acts::default(), Vec::new(), 0);
    }
}
