//! Whether what an act rests on holds, told from the graphs as they are now, at each reading, and kept nowhere
//! (D:evidence-goes-stale). `delurio acts` and the desktop editor both ask here, so the two say the same of an act.

use std::collections::HashMap;

use delurio_core::cite::clause::digest;
use delurio_core::cite::graphs::Graphs;
use delurio_core::config::under;
use delurio_core::nodepath::join2;
use serde::Serialize;

use crate::act::{Act, Clause, Found, Rests};
use crate::readings::{ReadHow, Reading, Readings};
use crate::time::Time;

/// An answer to a question about a clause.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Answer {
    /// It is so.
    Yes,
    /// It is not.
    No,
    /// Nothing tells.
    Unknown,
}

/// What is told of a clause an act rests on. Whether the repository does what it says is the fourth question, whose
/// answer is kept with the evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answers {
    /// Whether the graph still has it.
    pub exists: Answer,
    /// Whether its session read this very text before the act: yes, or nothing shows it (D:read-before-only-when-kept).
    pub read_before: Answer,
    /// When it did, while the reading is kept.
    pub read_at: Option<Time>,
    /// How it came to it.
    pub read_how: Option<ReadHow>,
    /// Whether its text is the one the act met (D:evidence-goes-stale).
    pub same: Answer,
    /// What was found of it last.
    pub result: Option<Found>,
}

/// Tells the answers, each act's from the graphs of its own worktree, and where that is gone from the asking one's. It
/// reads each graph once: one made later tells of the graphs as they are then.
pub struct Answerer<'a> {
    here: &'a str,
    /// The graphs' folders from a worktree's root: the same in each.
    folders: Vec<String>,
    graphs: HashMap<String, Graphs>,
    /// A clause's digest in a worktree, as many acts rest on one: none when it is not there, and an error when its
    /// graph cannot be read.
    digests: HashMap<(String, Clause), Result<Option<String>, ()>>,
    readings: HashMap<(String, String), Reading>,
}

impl<'a> Answerer<'a> {
    /// `here` is the folder of the worktree that asks, and `folders` are those of its graphs, absolute.
    #[must_use]
    pub fn new(here: &'a str, folders: &[String], readings: &Readings) -> Self {
        // readings that cannot be read take no answer away: that there was one is kept with the evidence
        let all = readings.all().unwrap_or_default();
        Self {
            here,
            folders: folders.iter().map(|f| under(here, f)).collect(),
            graphs: HashMap::new(),
            digests: HashMap::new(),
            readings: all.into_iter().map(|r| ((r.session.clone(), r.id.clone()), r)).collect(),
        }
    }

    /// The worktree whose graphs tell of an act.
    #[must_use]
    pub fn worktree_of<'b>(&'b self, act: &'b Act) -> &'b str {
        if act.checkout.is_there() { &act.checkout.folder } else { self.here }
    }

    /// The graphs of a worktree of the repository.
    pub fn graphs_in(&mut self, worktree: &str) -> &Graphs {
        let folders = &self.folders;
        self.graphs
            .entry(worktree.to_string())
            .or_insert_with(|| Graphs::under(&folders.iter().map(|f| join2(worktree, f)).collect::<Vec<_>>(), false))
    }

    /// One for each piece of evidence that is a clause, in their order, and the worktree whose graphs told them.
    pub fn answers(&mut self, act: &Act) -> (Vec<Answers>, String) {
        let from = self.worktree_of(act).to_string();
        // where no graphs are asked of, whether they have a clause is not known, and it is not said to be gone
        let is_asked = !self.folders.is_empty();
        let mut out = Vec::new();
        for evidence in &act.evidence {
            let Rests::Clause { clause, clause_digest, .. } = &evidence.rests else { continue };
            let yes = |is: bool| if is { Answer::Yes } else { Answer::No };
            let (exists, same) = match self.digest_in(&from, clause) {
                Ok(Some(now)) => (Answer::Yes, yes(now == *clause_digest)),
                Ok(None) if is_asked => (Answer::No, Answer::Unknown),
                Ok(None) | Err(()) => (Answer::Unknown, Answer::Unknown),
            };
            let reading =
                evidence.read_id.as_ref().and_then(|id| self.readings.get(&(act.who.session.clone(), id.clone())));
            out.push(Answers {
                exists,
                read_before: if evidence.read_id.is_some() { Answer::Yes } else { Answer::Unknown },
                read_at: reading.map(|r| r.at),
                read_how: reading.map(|r| r.how),
                same,
                result: evidence.judgement.as_ref().map(|j| j.result),
            });
        }
        (out, from)
    }

    fn digest_in(&mut self, worktree: &str, clause: &Clause) -> Result<Option<String>, ()> {
        let key = (worktree.to_string(), clause.clone());
        if let Some(known) = self.digests.get(&key) {
            return known.clone();
        }
        let named = self.graphs_in(worktree).clause(&clause.graph, &clause.kind, &clause.name);
        let found = named.map(|named| named.as_ref().map(digest)).map_err(|_| ());
        self.digests.insert(key, found.clone());
        found
    }
}

/// Whether an act's evidence holds, in one word: every clause it rests on is there, is the text the act met, and was
/// found to be what the repository does. The worst of its clauses says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    /// It does.
    Holds,
    /// The graph says nothing of what was done.
    GraphSilent,
    /// Nobody has checked yet.
    NotJudged,
    /// The graph cannot be read.
    NotKnown,
    /// A clause changed since, or is gone.
    Stale,
    /// The repository does not do what the graph says.
    Differs,
    /// A graph's edit that rests on a word or on the app, of which these questions are not asked.
    OutsideTheGraph,
    /// It rests on nothing.
    NoEvidence,
}

impl Verdict {
    /// The verdict of an act, by the answers of its clauses.
    #[must_use]
    pub fn of(act: &Act, answers: &[Answers]) -> Self {
        if act.evidence.is_empty() {
            return Verdict::NoEvidence;
        }
        answers.iter().map(Self::of_clause).max().unwrap_or(Verdict::OutsideTheGraph)
    }

    fn of_clause(answers: &Answers) -> Self {
        match (answers.exists, answers.same, answers.result) {
            (Answer::No, ..) | (_, Answer::No, _) => Verdict::Stale,
            (_, _, Some(Found::Differs)) => Verdict::Differs,
            (Answer::Unknown, ..) | (_, Answer::Unknown, _) => Verdict::NotKnown,
            (_, _, None) => Verdict::NotJudged,
            (_, _, Some(Found::GraphSilent)) => Verdict::GraphSilent,
            (_, _, Some(Found::Agrees)) => Verdict::Holds,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_holds_only_when_nothing_speaks_against_it() {
        use Answer::{No, Unknown, Yes};
        let of = |exists, same, result| {
            Verdict::of_clause(&Answers { exists, read_before: Unknown, read_at: None, read_how: None, same, result })
        };
        assert_eq!(of(Yes, Yes, Some(Found::Agrees)), Verdict::Holds);
        assert_eq!(of(Yes, Yes, None), Verdict::NotJudged);
        assert_eq!(of(Yes, Yes, Some(Found::Differs)), Verdict::Differs);
        assert_eq!(of(Yes, Yes, Some(Found::GraphSilent)), Verdict::GraphSilent);
        // a judgement of a text that is no longer the graph's says nothing of the one that is
        assert_eq!(of(Yes, No, Some(Found::Agrees)), Verdict::Stale);
        assert_eq!(of(No, Unknown, Some(Found::Agrees)), Verdict::Stale);
        assert_eq!(of(Unknown, Unknown, Some(Found::Agrees)), Verdict::NotKnown);
        // the worst of several clauses says it
        assert!(Verdict::Differs > Verdict::Stale && Verdict::Stale > Verdict::NotJudged);
        assert!(Verdict::NotJudged > Verdict::Holds);
    }
}
