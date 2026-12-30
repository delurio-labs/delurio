//! The readings `delurio cite` keeps (SPEC.md §16, The reading): that a session was given a clause. A line holds the
//! session, the clause's graph, kind, name and digest, and the time: no text, no command, no file. A reading older than
//! 90 days is erased the next time one is kept.

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::act::Clause;
use crate::time::Time;
use crate::{file, state_folder_or_why};

const FILE: &str = "readings.jsonl";
/// delurio 0.30.0 to 0.32.0 hold this one too
const LOCK: &str = "readings.lock";

/// How a session came to have a clause's text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReadHow {
    /// It asked delurio for the clause.
    #[default]
    Asked,
    /// It opened lines of the file that hold it: a weaker sign.
    FileRead,
}

/// A clause that a session was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    /// Which.
    pub clause: Clause,
    /// The digest of the text it was given.
    pub digest: String,
}

/// A line of the file. delurio 0.30.0 to 0.32.0 wrote no `ms` and no `how`, and erase by `at` in seconds what this one
/// writes.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Line {
    session: String,
    #[serde(flatten)]
    clause: Clause,
    digest: String,
    at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ms: Option<u16>,
    #[serde(default, skip_serializing_if = "is_asked")]
    how: ReadHow,
}

fn is_asked(how: &ReadHow) -> bool {
    *how == ReadHow::Asked
}

/// That a session was given a clause.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    /// Its name among its session's readings, made of its time and its text's digest.
    pub id: String,
    /// The session.
    pub session: String,
    /// The clause.
    pub clause: Clause,
    /// The digest of the text it was given.
    pub digest: String,
    /// How it came to it.
    pub how: ReadHow,
    /// When. A reading whose line has whole seconds only counts from the end of its second, so that it never seems
    /// earlier than it was.
    pub at: Time,
}

impl From<Line> for Reading {
    fn from(line: Line) -> Self {
        let at = Time(line.at.saturating_mul(1000).saturating_add(line.ms.unwrap_or(999).into()));
        let digest: String = line.digest.chars().take(12).collect();
        let id = format!("{}-{digest}", at.0);
        Self { id, session: line.session, clause: line.clause, digest: line.digest, how: line.how, at }
    }
}

/// This person's readings on this machine.
#[derive(Clone, Debug)]
pub struct Readings {
    folder: PathBuf,
}

impl Readings {
    /// # Errors
    /// When the environment names no folder for them.
    pub fn of_environment() -> io::Result<Self> {
        Ok(Self::in_folder(state_folder_or_why()?))
    }

    /// The readings kept in this folder.
    #[must_use]
    pub fn in_folder(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// Keeps that a session was given these clauses.
    ///
    /// # Errors
    /// When the record cannot be written.
    pub fn keep(&self, session: &str, how: ReadHow, read: &[Read]) -> io::Result<()> {
        self.keep_at(session, how, read, Time::now())
    }

    pub(crate) fn keep_at(&self, session: &str, how: ReadHow, read: &[Read], at: Time) -> io::Result<()> {
        file::make_folder(&self.folder)?;
        let _held = self.lock()?;
        self.erase_expired(at)?;
        // what a session saw once it need not be said to see again: an agent opens the same file many times
        let seen = if how == ReadHow::FileRead { self.digests_of(session)? } else { HashSet::new() };
        let mut lines = String::new();
        for read in read.iter().filter(|r| !seen.contains(&r.digest)) {
            let line = Line {
                session: session.to_string(),
                clause: read.clause.clone(),
                digest: read.digest.clone(),
                at: at.0 / 1000,
                ms: u16::try_from(at.0 % 1000).ok(),
                how,
            };
            lines += &serde_json::to_string(&line)?;
            lines.push('\n');
        }
        if lines.is_empty() { Ok(()) } else { file::append(&self.file(), &lines) }
    }

    /// the texts the session was given: a digest is of the clause's name and graph too
    fn digests_of(&self, session: &str) -> io::Result<HashSet<String>> {
        let bytes = file::read(&self.file())?;
        let lines = holding(&bytes, session).filter_map(line_of).filter(|line| line.session == session);
        Ok(lines.map(|line| line.digest).collect())
    }

    /// Erases what is older than 90 days, where there is a record: a run that keeps nothing does it too.
    ///
    /// # Errors
    /// When the record cannot be read or written.
    pub fn erase_old(&self) -> io::Result<()> {
        if !self.file().exists() {
            return Ok(());
        }
        let _held = self.lock()?;
        self.erase_expired(Time::now())
    }

    /// Every reading, in the order they were kept. A line that is broken is none.
    ///
    /// # Errors
    /// When the record is there and cannot be read.
    pub fn all(&self) -> io::Result<Vec<Reading>> {
        let bytes = file::read(&self.file())?;
        Ok(bytes.split(|b| *b == b'\n').filter_map(line_of).map(Reading::from).collect())
    }

    /// The session's reading of this very text earlier than `before`: one it asked for sooner than one it only had
    /// before its eyes, and of those the last.
    pub(crate) fn before(&self, session: &str, clause: &Clause, digest: &str, before: Time) -> Option<Reading> {
        let of = |r: &Reading| r.session == session && r.clause == *clause && r.digest == digest && r.at < before;
        // a record that cannot be read tells no reading, and the evidence is then kept as given
        let bytes = file::read(&self.file()).ok()?;
        let readings = holding(&bytes, digest).filter_map(line_of).map(Reading::from);
        readings.filter(of).max_by_key(|r| (r.how == ReadHow::Asked, r.at))
    }

    /// Erases every reading.
    pub(crate) fn erase_all(&self) -> io::Result<()> {
        let _held = self.lock()?;
        file::erase(&self.file())
    }

    /// Erases the readings of these sessions, but for those named by session and id in `rested_on`.
    pub(crate) fn erase_of(&self, sessions: &HashSet<String>, rested_on: &HashSet<(String, String)>) -> io::Result<()> {
        if !self.file().exists() {
            return Ok(());
        }
        let _held = self.lock()?;
        self.keep_only(|line| {
            let reading = Reading::from(line);
            !sessions.contains(&reading.session) || rested_on.contains(&(reading.session, reading.id))
        })
    }

    fn file(&self) -> PathBuf {
        self.folder.join(FILE)
    }

    fn lock(&self) -> io::Result<File> {
        file::lock(&self.folder.join(LOCK))
    }

    fn erase_expired(&self, now: Time) -> io::Result<()> {
        let is_kept = |line: &Line| Time(line.at.saturating_mul(1000)).kept_until() >= now;
        // the lines are in the order of their times: where the first is kept, all are
        let mut first = Vec::new();
        match File::open(self.file()) {
            Ok(file) => BufReader::new(file).read_until(b'\n', &mut first)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        if first.is_empty() || line_of(&first).as_ref().is_some_and(is_kept) {
            return Ok(());
        }
        self.keep_only(|line| is_kept(&line))
    }

    /// a line that cannot be read has no time it can be kept by, and goes too
    fn keep_only(&self, is_kept: impl Fn(Line) -> bool) -> io::Result<()> {
        let bytes = file::read(&self.file())?;
        let kept: Vec<&[u8]> =
            bytes.split(|b| *b == b'\n').filter(|line| line_of(line).is_some_and(&is_kept)).collect();
        let mut content = kept.join(&b'\n');
        if !content.is_empty() {
            content.push(b'\n');
        }
        file::replace(&self.file(), &content)
    }
}

/// the lines with `word` in them: the others are not parsed, as most of a long record is of other sessions
pub(crate) fn holding<'b>(bytes: &'b [u8], word: &'b str) -> impl Iterator<Item = &'b [u8]> {
    let has = move |line: &&[u8]| std::str::from_utf8(line).is_ok_and(|line| line.contains(word));
    bytes.split(|b| *b == b'\n').filter(has)
}

fn line_of(line: &[u8]) -> Option<Line> {
    serde_json::from_slice(line).ok()
}

#[cfg(test)]
mod tests;
