//! Whether what an act rests on holds, told from the graphs as they are now, at each reading, and written nowhere
//! (D:evidence-goes-stale). Who asks again and again hands over what was [`Known`] the last time, which holds only while
//! the graphs' files are the same. `delurio acts` and the desktop editor both ask here, so the two say the same of an act.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::time::{Duration, SystemTime};

use delurio_core::check::graph_files;
use delurio_core::cite::clause::digest;
use delurio_core::cite::graphs::{Graphs, Named};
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

/// What clauses were when they were last asked about, by the worktree. A file of its graphs that is another, is gone or
/// is new makes all of a worktree's forgotten.
#[derive(Debug, Default)]
pub struct Known(HashMap<String, InWorktree>);

#[derive(Debug, Default)]
struct InWorktree {
    /// The graphs' files, as they were before they were read.
    files: BTreeMap<String, Stamp>,
    digests: HashMap<Clause, String>,
}

type Stamp = Option<(SystemTime, u64)>;

/// A file written this lately may be written once more with nothing to tell the two apart.
const SETTLED: Duration = Duration::from_secs(2);

impl InWorktree {
    fn files_under(folders: &[String]) -> BTreeMap<String, Stamp> {
        let mut files = Vec::new();
        for folder in folders {
            graph_files(folder, &mut files);
        }
        let stamp = |file: &str| {
            let is = fs::metadata(file).ok()?;
            Some((is.modified().ok()?, is.len()))
        };
        files.into_iter().map(|file| (stamp(&file), file)).map(|(stamp, file)| (file, stamp)).collect()
    }

    fn is_settled(&self, now: SystemTime) -> bool {
        let is_old = |at: SystemTime| now.duration_since(at).is_ok_and(|age| age > SETTLED);
        self.files.values().all(|stamp| stamp.is_some_and(|(at, _)| is_old(at)))
    }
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
    known: Known,
    /// The worktrees whose files were looked at by this one.
    looked: HashSet<String>,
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
            known: Known::default(),
            looked: HashSet::new(),
        }
    }

    /// The same, with what another one knew.
    #[must_use]
    pub fn knowing(self, known: Known) -> Self {
        Self { known, ..self }
    }

    /// What the next one may be told.
    #[must_use]
    pub fn into_known(self) -> Known {
        self.known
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
        if self.looked.insert(key.0.clone()) {
            let folders: Vec<String> = self.folders.iter().map(|f| join2(worktree, f)).collect();
            let now = InWorktree { files: InWorktree::files_under(&folders), digests: HashMap::new() };
            let is_kept = now.is_settled(SystemTime::now());
            match self.known.0.get(worktree) {
                Some(before) if is_kept && before.files == now.files => {}
                _ if is_kept => drop(self.known.0.insert(key.0.clone(), now)),
                _ => drop(self.known.0.remove(worktree)),
            }
        }
        if let Some(digest) = self.known.0.get(worktree).and_then(|known| known.digests.get(clause)) {
            return Ok(Some(digest.clone()));
        }
        let named = self.graphs_in(worktree).clause(&clause.graph, &clause.kind, &clause.name);
        // one that is read from elsewhere too may become another with none of the files above
        let is_of = |known: &InWorktree, named: &Named| {
            let mut parts = [Some(&named.graph.doc), named.graph.ui.as_ref(), named.graph.needs.as_ref()]
                .into_iter()
                .flatten()
                .flat_map(|doc| &doc.parts);
            parts.all(|part| known.files.contains_key(&part.file))
        };
        let found = named.map(|named| named.map(|named| (digest(&named), named))).map_err(|_| ());
        if let Ok(Some((digest, named))) = &found
            && let Some(known) = self.known.0.get_mut(worktree)
            && is_of(known, named)
        {
            known.digests.insert(clause.clone(), digest.clone());
        }
        let found = found.map(|found| found.map(|(digest, _)| digest));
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

    const FLOW: &str = "schema: delurio-graph/0\nkind: flow\nid: shop.till\ninitial: asked\nstates:\n  asked:\n    type: final\n    title: Ask\n";

    fn in_an_hour_past(file: &std::path::Path) {
        let file = fs::File::options().write(true).open(file).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap();
    }

    /// What is known of the one clause, and what an asking with it finds.
    fn asked(here: &str, known: Known) -> (Option<String>, Known) {
        let readings = crate::Record::in_folder(std::path::Path::new(here).join("record")).readings();
        let mut answerer = Answerer::new(here, &[here.to_owned()], &readings).knowing(known);
        let clause = Clause { graph: "shop.till".into(), kind: "step".into(), name: "asked".into() };
        let found = answerer.digest_in(here, &clause).unwrap();
        (found, answerer.into_known())
    }

    #[test]
    fn what_was_known_is_told_again_only_while_the_files_are_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().to_str().unwrap().replace('\\', "/");
        let flow = dir.path().join("till/flow.yaml");
        fs::create_dir_all(flow.parent().unwrap()).unwrap();
        fs::write(&flow, FLOW).unwrap();
        // one just written is not kept
        let (first, known) = asked(&here, Known::default());
        assert!(first.is_some() && known.0.is_empty());

        in_an_hour_past(&flow);
        let (_, mut known) = asked(&here, known);
        let kept = known.0.values_mut().next().unwrap().digests.values_mut().next().unwrap();
        assert_eq!(Some(&*kept), first.as_ref());
        "kept".clone_into(kept);
        let (again, known) = asked(&here, known);
        assert_eq!(again.as_deref(), Some("kept"), "it is not read again");

        fs::write(&flow, FLOW.replace("Ask", "Ask for it")).unwrap();
        in_an_hour_past(&flow);
        let (other, known) = asked(&here, known);
        assert!(other.is_some() && other != first && other.as_deref() != Some("kept"));
        fs::remove_file(&flow).unwrap();
        assert_eq!(asked(&here, known).0, None);
    }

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
