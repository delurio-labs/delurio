//! The checks an editor runs while a folder is edited, coalesced (S1 §6.3 and §6.6):
//!
//! - **T1, a part's check** (F(lsp.serve) `checkingUnit`), on a pause in typing or on save. At most one runs a part:
//!   a newer one kills the one running, and an edit of a file it reads kills it (`changed`), since what it would find
//!   is already stale. A part whose last check took longer than `Limits::save_only_after` (2 s) runs on save only, and
//!   says so: on delurio's own graphs 39 units answer in under 0.6 s and eight take 1.8 s to 2.5 minutes. A check
//!   killed after running longer than that counts as one that took it, so a slow part killed by every keystroke still
//!   learns it is slow. A part whose last check ran out of its memory runs on save only too (`FAIL.tooLarge`; the need
//!   `a-check-never-takes-the-server-down`).
//! - **T2, the folder's check** (`checkingFolder`), on save. One at a time: a save while one runs marks its result
//!   stale rather than starting another, and once it ends one more runs for all the saves made meanwhile
//!   (`Finished::Folder::again`): "saves close together are checked once".
//!
//! A child ends on a thread of its own and is told to the editor through `done`; the editor hands it back to
//! `finished`, which says what it comes to (nothing, for a check killed or taken over). Dropping `Checks` kills every
//! child it runs.

use std::collections::HashMap;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use crate::child::{Child, Limits, Outcome, Program, Release, spawn, spawn_release};
use crate::plan::{Part, Reads};
use crate::request::Request;

/// why a part's check is asked for
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// a pause in typing
    Paused,
    /// a save
    Saved,
}

/// what asking for a check did
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    /// a child runs it
    Running(u64),
    /// the part's check runs on save only
    SaveOnly(SaveOnly),
    /// a folder's check runs: its result will be stale, and one more runs once it ends
    Queued,
}

/// why a part's check runs on save only
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveOnly {
    /// its last check took this long, longer than `Limits::save_only_after`
    Slow(Duration),
    /// its last check ran out of its memory (CHECK_TOO_LARGE)
    TooLarge,
}

/// which check a child ran
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Tier {
    /// a part's (T1)
    Part(Part),
    /// the folder's (T2)
    Folder,
}

/// a child that ended, as `done` hands it to the editor
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub id: u64,
    pub tier: Tier,
    pub outcome: Outcome,
    pub took: Duration,
}

/// what a check that ended comes to
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finished {
    /// a part's check (T1)
    Part { part: Part, outcome: Outcome, took: Duration },
    /// the folder's check (T2): `stale` when a save came while it ran, and then `again`: a new one is to run, with the
    /// buffers as they are now
    Folder { outcome: Outcome, took: Duration, stale: bool, again: bool },
}

struct Running {
    id: u64,
    child: Child,
    reads: Reads,
}

#[derive(Default)]
struct PartState {
    running: Option<Running>,
    /// how long its last check took
    took: Option<Duration>,
    /// its last check ran out of its memory
    too_large: bool,
}

#[derive(Default)]
struct FolderState {
    running: Option<(u64, Child)>,
    /// a save came while it ran
    again: bool,
}

/// what a check runs in
enum Runs {
    Program(Program),
    Release(Release),
}

/// the check children of one folder
pub struct Checks {
    runs: Runs,
    limits: Limits,
    done: Arc<dyn Fn(Done) + Send + Sync>,
    next: u64,
    parts: HashMap<Part, PartState>,
    folder: FolderState,
}

impl Checks {
    /// each child runs `program`, held to `limits`; `done` is called once for each, on a thread of its own
    pub fn new(program: Program, limits: Limits, done: impl Fn(Done) + Send + Sync + 'static) -> Checks {
        Checks::running(Runs::Program(program), limits, done)
    }

    /// The same, each child another release's own `delurio check`: the folder's check (T2) alone, as that release reads
    /// no buffer.
    pub fn of_release(release: Release, limits: Limits, done: impl Fn(Done) + Send + Sync + 'static) -> Checks {
        Checks::running(Runs::Release(release), limits, done)
    }

    fn running(runs: Runs, limits: Limits, done: impl Fn(Done) + Send + Sync + 'static) -> Checks {
        Checks { runs, limits, done: Arc::new(done), next: 0, parts: HashMap::new(), folder: FolderState::default() }
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// T1: the check of `part`, whose reads are `reads`, as `request` asks it (`Request::part`)
    pub fn part(&mut self, part: &Part, reads: Reads, request: &Request, why: Why) -> io::Result<Started> {
        let bound = self.limits.save_only_after;
        let state = self.parts.entry(part.clone()).or_default();
        if why == Why::Paused {
            if state.too_large {
                return Ok(Started::SaveOnly(SaveOnly::TooLarge));
            }
            if let Some(took) = state.took.filter(|took| *took > bound) {
                return Ok(Started::SaveOnly(SaveOnly::Slow(took)));
            }
        }
        if let Some(running) = state.running.take() {
            running.child.kill();
        }
        // a folder checked whole: its part's check is the folder's, held as the folder's is
        let limit = if *part == Part::Whole { self.limits.folder() } else { self.limits.unit() };
        let id = self.next_id();
        let tier = Tier::Part(part.clone());
        let child = self.spawn(request, &limit, id, tier)?;
        if let Some(state) = self.parts.get_mut(part) {
            state.running = Some(Running { id, child, reads });
        }
        Ok(Started::Running(id))
    }

    /// T2: the folder's check on its saved files, as `request` asks it (`Request::folder`)
    pub fn folder(&mut self, request: &Request) -> io::Result<Started> {
        if self.folder.running.is_some() {
            self.folder.again = true;
            return Ok(Started::Queued);
        }
        let id = self.next_id();
        let child = self.spawn(request, &self.limits.folder(), id, Tier::Folder)?;
        self.folder = FolderState { running: Some((id, child)), again: false };
        Ok(Started::Running(id))
    }

    /// the editor's text of `path` changed: every part's check running that reads it is killed, its findings already
    /// stale; the parts so stopped
    pub fn changed(&mut self, path: &str) -> Vec<Part> {
        let bound = self.limits.save_only_after;
        let mut stopped = Vec::new();
        for (part, state) in &mut self.parts {
            if state.running.as_ref().is_some_and(|r| r.reads.holds(path))
                && let Some(running) = state.running.take()
            {
                running.child.kill();
                let ran = running.child.running_for();
                if ran > bound {
                    state.took = Some(ran);
                }
                stopped.push(part.clone());
            }
        }
        stopped.sort();
        stopped
    }

    /// whether a check of `part` runs now
    pub fn is_running(&self, part: &Part) -> bool {
        self.parts.get(part).is_some_and(|s| s.running.is_some())
    }

    /// whether the folder's check runs now
    pub fn folder_running(&self) -> bool {
        self.folder.running.is_some()
    }

    /// how long the last check of `part` took, if one ended
    pub fn took(&self, part: &Part) -> Option<Duration> {
        self.parts.get(part).and_then(|s| s.took)
    }

    /// what a child that ended comes to; None for one killed here or taken over by a newer one
    pub fn finished(&mut self, done: Done) -> Option<Finished> {
        match done.tier {
            Tier::Part(part) => {
                let state = self.parts.get_mut(&part)?;
                if state.running.as_ref().is_none_or(|r| r.id != done.id) {
                    return None;
                }
                state.running = None;
                if done.outcome == Outcome::Killed {
                    return None;
                }
                state.took = Some(done.took);
                state.too_large = matches!(done.outcome, Outcome::TooLarge { .. });
                Some(Finished::Part { part, outcome: done.outcome, took: done.took })
            }
            Tier::Folder => {
                if self.folder.running.as_ref().is_none_or(|(id, _)| *id != done.id) {
                    return None;
                }
                let again = self.folder.again;
                self.folder = FolderState::default();
                Some(Finished::Folder { outcome: done.outcome, took: done.took, stale: again, again })
            }
        }
    }

    fn next_id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn spawn(&self, request: &Request, limit: &crate::child::Limit, id: u64, tier: Tier) -> io::Result<Child> {
        let done = self.done.clone();
        let done = move |outcome, took| done(Done { id, tier, outcome, took });
        match &self.runs {
            Runs::Program(program) => spawn(program, request, limit, done),
            Runs::Release(release) => spawn_release(release, request, limit, done),
        }
    }
}

impl Drop for Checks {
    fn drop(&mut self) {
        for state in self.parts.values() {
            if let Some(running) = &state.running {
                running.child.kill();
            }
        }
        if let Some((_, child)) = &self.folder.running {
            child.kill();
        }
    }
}
