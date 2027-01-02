//! The record of what agents did in a repository that has graphs, on the machine they did it on. An [`Act`] has two
//! ends, one in the repository and one in a graph, and its [`Evidence`] is what it rests on; a [`Reading`] is that a
//! session was given a clause. The CLI writes them and the desktop editor reads them, both through this crate.
//!
//! The record is two files in the person's own state folder ([`state_folder`]), outside the repository and readable by
//! their account alone; nothing here is ever sent (D:act-record-stays-home). It keeps names, places, digests and the
//! words given as a job, a reason or evidence, and never a file's content, a diff, a command or a conversation
//! (D:act-keeps-no-content).
//!
//! - `acts.jsonl` ([`Record`]): one JSON line for each thing that happened to an act, only ever added to. An act as it
//!   is now is its lines put together ([`Reader`]).
//! - `readings.jsonl` ([`Readings`]): one JSON line a reading, as delurio 0.30.0 began it.
//!
//! Whether an act's evidence holds is kept in neither: it is told from the graphs as they are now ([`Answerer`]).
//!
//! What was written longer ago than [`KEPT_DAYS`] is erased as the record is next written.

mod act;
mod answers;
mod file;
mod fold;
mod program;
mod readings;
mod record;
mod repository;
mod time;

use std::path::PathBuf;

pub use act::{
    Act, Clause, Ended, EndedBy, Evidence, Found, GivenBy, How, Judge, Judgement, Kind, Link, NewAct, NewEvidence,
    Place, Rests, Touch, Who, Word,
};
pub use answers::{Answer, Answerer, Answers, Known, Verdict};
pub use fold::{Acts, Reader};
pub use program::Program;
pub use readings::{Read, ReadHow, Reading, Readings};
pub use record::{Erase, NotKept, Record};
pub use repository::{Checkout, written};
pub use time::{KEPT_DAYS, Time};

/// The variables by which the agent programs delurio knows name their session, in the order they are looked at after
/// `DELURIO_SESSION` (README.md lists them).
const SESSIONS: [&str; 3] = ["DELURIO_SESSION", "CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID"];

/// The session that asks: the one given, or else the environment's; `None` in a person's own terminal.
#[must_use]
pub fn session(given: Option<&str>) -> Option<String> {
    let named = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
    given.and_then(named).or_else(|| SESSIONS.iter().find_map(|name| named(&std::env::var(name).ok()?)))
}

/// The person's state folder for delurio, as the desktop's: `$XDG_STATE_HOME/delurio` (`~/.local/state/delurio`),
/// `~/Library/Application Support/delurio` on macOS, `%LOCALAPPDATA%\delurio` on Windows.
#[must_use]
pub fn state_folder() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let home = |folder: &str| std::env::home_dir().map(|h| h.join(folder));
    let base = if cfg!(windows) {
        set("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        home("Library/Application Support")
    } else {
        set("XDG_STATE_HOME").or_else(|| home(".local/state"))
    };
    base.map(|b| b.join("delurio"))
}

fn state_folder_or_why() -> std::io::Result<PathBuf> {
    state_folder().ok_or_else(|| std::io::Error::other("this account has no home folder"))
}
