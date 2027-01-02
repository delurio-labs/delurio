//! What an agent did, each act with its two ends (F(desktop.agents.watch) `actsTab`): the piece of the repository, and
//! the clause, the word or the app it rests on. The record holds no content (D:act-keeps-no-content), so both are read
//! from the worktree as they are now, and what can no longer be read is said to be so. Whether the evidence holds is
//! asked where `delurio acts` asks it ([`Answerer`]). All of it reads files: none is for the thread that draws.

use std::{
    collections::BTreeSet,
    fs,
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

use delurio_core::{
    cite::{
        at::written,
        blocks::blocks,
        clause::{digest, index, places},
        graphs::{Graphs, Named},
    },
    config::graph_folders,
    schemas::schema_kind_of,
    sources::{self, Overlay, Sources},
    yaml::parsing_once,
};
use delurio_desktop_source::{Place as Folder, git::Repository};
use delurio_record::{
    Act, Answer, Answerer, Answers, Checkout, Clause, Evidence, Found, Judge, Kind, Known, Link, Place, Readings,
    Rests, Verdict,
};
use gpui_kit::SharedString;

use crate::agents::{moment, name_of, plain};

/// An act in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) id: SharedString,
    pub(crate) done: Done,
    pub(crate) at: SystemTime,
    pub(crate) verdict: Verdict,
}

/// What was done, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Done {
    pub(crate) kind: Kind,
    /// The file, from the worktree's folder; none for a test of the running app.
    pub(crate) path: Option<SharedString>,
    /// The graph it is about, when one is known.
    pub(crate) flow: Option<SharedString>,
}

impl Done {
    fn of(act: &Act) -> Self {
        let cited = act.evidence.iter().find_map(|evidence| match &evidence.rests {
            Rests::Clause { clause, .. } => Some(&clause.graph),
            Rests::Word { .. } | Rests::App { .. } => None,
        });
        Self {
            kind: act.kind,
            path: act.places.first().map(|place| plain(&place.path)),
            flow: act.touches.first().map(|touch| &touch.flow).or(cited).map(|flow| plain(flow)),
        }
    }
}

/// The act that is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) id: SharedString,
    pub(crate) done: Done,
    pub(crate) worktree: SharedString,
    /// Its end in the repository.
    pub(crate) places: Vec<Spot>,
    /// Its other end.
    pub(crate) rests: Vec<Basis>,
    pub(crate) steps: Vec<Step>,
    /// Of a review, the guards of each flow it compared.
    pub(crate) guards: Vec<Guards>,
    /// Whether the graphs that told all this are another worktree's, its own being gone.
    pub(crate) is_folders: bool,
}

/// A place in the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Spot {
    pub(crate) path: SharedString,
    /// The function, the table or the graph's part it is in.
    pub(crate) name: Option<SharedString>,
    pub(crate) piece: Piece,
}

/// A piece of the repository, as it can be read now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Piece {
    /// Its lines, in a file nobody wrote since.
    There(Text),
    /// The file was written since: the part of this name as it stands now.
    Since(Text),
    /// It cannot be told any more.
    Gone,
}

/// Lines of a file, and how many more there are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Text {
    pub(crate) lines: SharedString,
    pub(crate) more: usize,
}

/// A piece of evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Basis {
    pub(crate) link: Link,
    pub(crate) on: On,
    /// What was found of it last, and by whom.
    pub(crate) found: Option<(Found, Judge)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum On {
    Clause(Box<Cited>),
    Word { text: SharedString, by: SharedString, at: SystemTime, place: Option<SharedString> },
    App(SharedString),
}

/// A clause of a graph, as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Cited {
    pub(crate) graph: SharedString,
    pub(crate) kind: SharedString,
    pub(crate) name: SharedString,
    /// Its text. None when it is not there, or cannot be read: [`Self::exists`] tells which.
    pub(crate) text: Option<Text>,
    pub(crate) exists: Answer,
    pub(crate) read_before: Answer,
    pub(crate) read_at: Option<SystemTime>,
    pub(crate) same: Answer,
    /// When it became another, if the repository's history tells.
    pub(crate) changed_at: Option<SystemTime>,
    /// Every other act that rests on it, the newest first.
    pub(crate) resting: Arc<Vec<Resting>>,
}

/// Another act that rests on a clause.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Resting {
    pub(crate) agent: SharedString,
    pub(crate) done: Done,
}

/// A step an act is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    pub(crate) flow: SharedString,
    pub(crate) id: SharedString,
    /// What the flow calls it, while it has it.
    pub(crate) title: Option<SharedString>,
}

/// The guards of a flow, and those a review did not compare.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Guards {
    pub(crate) flow: SharedString,
    pub(crate) total: usize,
    pub(crate) missed: Vec<SharedString>,
}

/// What is asked: the acts of a session, and one of them whole.
#[derive(Clone)]
pub(crate) struct Ask {
    /// Every act of the repository, the newest first.
    pub(crate) acts: Arc<Vec<Act>>,
    pub(crate) session: SharedString,
    /// The act picked; the newest when none is, or it is gone.
    pub(crate) picked: Option<SharedString>,
    /// The folder that is open.
    pub(crate) folder: PathBuf,
    pub(crate) readings: Readings,
}

/// What a session did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Told {
    /// Its acts, the newest first.
    pub(crate) lines: Vec<Line>,
    pub(crate) shown: Option<Shown>,
    /// The files that what is shown was read from, as they were then.
    seen: Vec<(PathBuf, Stamp)>,
}

type Stamp = Option<(SystemTime, u64)>;

fn stamp(file: &Path) -> Stamp {
    let is = fs::metadata(file).ok()?;
    Some((is.modified().ok()?, is.len()))
}

impl Told {
    /// Whether a file that the act shown was read from is another by now.
    pub(crate) fn is_old(&self) -> bool {
        self.seen.iter().any(|(file, was)| stamp(file) != *was)
    }
}

/// Reads what a session did. What was known of the clauses the last time is taken, and given back for the next.
pub(crate) fn tell(ask: &Ask, known: Known) -> (Told, Known) {
    parsing_once(|| {
        let own: Vec<&Act> = ask.acts.iter().filter(|act| act.who.session == *ask.session).collect();
        let here = Checkout::of(&ask.folder).folder;
        let folders = folders_of(&ask.folder, &here);
        let mut answerer = Answerer::new(&here, &folders, &ask.readings).knowing(known);
        let line = |act: &&Act| {
            let (answers, _) = answerer.answers(act);
            let verdict = Verdict::of(act, &answers);
            Line { id: act.id.clone().into(), done: Done::of(act), at: moment(act.started_at), verdict }
        };
        let lines = own.iter().map(line).collect();
        let picked = ask.picked.as_ref().and_then(|id| own.iter().find(|act| act.id == **id));
        let mut seen = BTreeSet::new();
        let shown = picked.or(own.first()).map(|act| shown(act, ask, &mut answerer, &mut seen));
        let seen = seen.into_iter().map(|file| (stamp(&file), file)).map(|(stamp, file)| (file, stamp)).collect();
        (Told { lines, shown, seen }, answerer.into_known())
    })
}

/// The folders of the repository's graphs: what the folder that is open names, else what its worktree does. With
/// neither the folder itself is looked through, as it is for the files it shows.
fn folders_of(folder: &Path, worktree: &str) -> Vec<String> {
    let open = folder.to_string_lossy().into_owned();
    let named = [&*open, worktree].into_iter().map(graph_folders).find(|folders| !folders.is_empty());
    named.unwrap_or_else(|| vec![open])
}

fn shown(act: &Act, ask: &Ask, answerer: &mut Answerer<'_>, seen: &mut BTreeSet<PathBuf>) -> Shown {
    let (answers, from) = answerer.answers(act);
    let graphs = answerer.graphs_in(&from);
    let mut answers = answers.into_iter();
    let rests = act.evidence.iter().map(|evidence| {
        let on = match &evidence.rests {
            Rests::Clause { clause, clause_digest, .. } => {
                let answers = answers.next();
                On::Clause(Box::new(cited(
                    act,
                    (clause, clause_digest),
                    answers.as_ref(),
                    graphs,
                    &from,
                    &ask.acts,
                    seen,
                )))
            }
            Rests::Word { word } => On::Word {
                // a person's words keep their lines
                text: word.text.clone().into(),
                by: plain(&word.by),
                at: moment(word.at),
                place: word.place.as_deref().map(plain),
            },
            Rests::App { app } => On::App(app.clone().into()),
        };
        Basis { link: evidence.link, on, found: evidence.judgement.as_ref().map(|is| (is.result, is.judged_by)) }
    });
    let rests = rests.collect();
    let steps = act.touches.iter().filter_map(|touch| {
        let id = touch.step.as_deref()?;
        let named = graphs.clause(&touch.flow, "step", id).ok().flatten();
        let title = named.and_then(|named| named.hit.value.get_str("title").map(plain));
        Some(Step { flow: touch.flow.clone().into(), id: id.to_owned().into(), title })
    });
    Shown {
        id: act.id.clone().into(),
        done: Done::of(act),
        worktree: name_of(&act.checkout),
        places: act.places.iter().map(|place| spot(act, place, seen)).collect(),
        rests,
        steps: steps.collect(),
        guards: if act.kind == Kind::Reviews { guards(act, graphs) } else { Vec::new() },
        is_folders: !act.checkout.is_there(),
    }
}

fn cited(
    act: &Act,
    (clause, met): (&Clause, &str),
    answers: Option<&Answers>,
    graphs: &Graphs,
    worktree: &str,
    all: &[Act],
    seen: &mut BTreeSet<PathBuf>,
) -> Cited {
    let named = graphs.clause(&clause.graph, &clause.kind, &clause.name).ok().flatten();
    if let Some(named) = &named {
        seen.extend(named.graph.files().into_iter().map(PathBuf::from));
    }
    let same = answers.map_or(Answer::Unknown, |answers| answers.same);
    let changed = named.as_ref().filter(|_| same == Answer::No);
    Cited {
        graph: plain(&clause.graph),
        kind: plain(&clause.kind),
        name: plain(&clause.name),
        text: named.as_ref().map(text_of),
        exists: answers.map_or(Answer::Unknown, |answers| answers.exists),
        read_before: answers.map_or(Answer::Unknown, |answers| answers.read_before),
        read_at: answers.and_then(|answers| answers.read_at).map(moment),
        same,
        changed_at: changed.and_then(|named| changed_at(named, clause, met, worktree, moment(act.started_at))),
        resting: Arc::new(
            all.iter().filter(|other| other.id != act.id).filter_map(|other| rests_on(other, clause)).collect(),
        ),
    }
}

fn rests_on(act: &Act, clause: &Clause) -> Option<Resting> {
    let is_it = |evidence: &Evidence| matches!(&evidence.rests, Rests::Clause { clause: of, .. } if of == clause);
    act.evidence.iter().any(is_it).then(|| Resting { agent: plain(&act.who.agent), done: Done::of(act) })
}

/// What a clause says: of a need its own words, and of any other its lines.
fn text_of(named: &Named) -> Text {
    if let Some(need) = named.hit.value.get_str("need") {
        return Text { lines: need.to_owned().into(), more: 0 };
    }
    let texts: Vec<_> = places(named).into_iter().map(|place| place.text).collect();
    cut(&texts.join("\n"))
}

/// The most lines of a piece that are shown.
const LINES: usize = 200;

/// The first lines of a text, without what they are all indented by.
fn cut(text: &str) -> Text {
    let all: Vec<&str> = text.lines().collect();
    let first = &all[..all.len().min(LINES)];
    let indent = |line: &&str| line.len() - line.trim_start_matches([' ', '\t']).len();
    // the first line of a clause may stand further in than the rest, after a list's dash
    let by = first.iter().filter(|line| !line.trim().is_empty()).map(indent).min().unwrap_or(0);
    let lines: Vec<&str> = first.iter().map(|line| line.get(by..).unwrap_or_default()).collect();
    Text { lines: lines.join("\n").into(), more: all.len() - first.len() }
}

/// The largest file a piece is read from.
const LARGEST: u64 = 4 << 20;

/// A file of a worktree by the path the record has for it. One that leads out of the worktree is none of it.
fn inside(worktree: &str, path: &str) -> Option<PathBuf> {
    let path = Path::new(path);
    if !path.components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir)) {
        return None;
    }
    let root = fs::canonicalize(worktree).ok()?;
    let file = fs::canonicalize(root.join(path)).ok()?;
    let is = fs::metadata(&file).ok()?;
    (file.starts_with(&root) && is.is_file() && is.len() <= LARGEST).then_some(file)
}

fn spot(act: &Act, place: &Place, seen: &mut BTreeSet<PathBuf>) -> Spot {
    // one that is not there may come back
    seen.insert(Path::new(&act.checkout.folder).join(&place.path));
    let piece = matches!(act.kind, Kind::ChangesCode | Kind::EditsGraph).then(|| piece(act, place)).flatten();
    Spot { path: plain(&place.path), name: place.name.as_deref().map(plain), piece: piece.unwrap_or(Piece::Gone) }
}

/// How much later than its act a file may have been written for its lines to be the act's own: an edit is told once it
/// is done.
const TOLD_AFTER: Duration = Duration::from_secs(1);

fn piece(act: &Act, place: &Place) -> Option<Piece> {
    let file = inside(&act.checkout.folder, &place.path)?;
    let (written_at, _) = stamp(&file)?;
    let text = fs::read_to_string(&file).ok()?;
    let lines: Vec<&str> = text.lines().collect();
    let cut_at = |first: usize, last: usize| {
        let lines = lines.get(first.checked_sub(1)?..last.min(lines.len()))?;
        (!lines.is_empty()).then(|| cut(&lines.join("\n")))
    };
    let from = place.from_line.and_then(|line| usize::try_from(line).ok());
    let to = place.to_line.and_then(|line| usize::try_from(line).ok()).or(from);
    if written_at <= moment(act.started_at) + TOLD_AFTER
        && let (Some(from), Some(to)) = (from, to)
    {
        return cut_at(from, to).map(Piece::There);
    }
    // its lines may be others by now, and what has its name is not
    let name = place.name.as_deref()?;
    let parts: Vec<(String, std::ops::RangeInclusive<usize>)> = match schema_kind_of(&place.path) {
        Some(kind) => written(kind, &text).into_iter().map(|part| (part.name, part.lines)).collect(),
        None => blocks(&place.path, &text).into_iter().filter_map(|block| Some((block.name?, block.lines))).collect(),
    };
    let nearest = parts
        .into_iter()
        .filter(|(of, _)| of == name || last_of(of) == last_of(name))
        .min_by_key(|(of, lines)| (of != name, from.map_or(0, |from| lines.start().abs_diff(from))));
    nearest.and_then(|(_, lines)| cut_at(*lines.start(), *lines.end())).map(Piece::Since)
}

/// A part's own name, without the key it is written under.
fn last_of(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// How many commits are looked through for the one that changed a clause.
const COMMITS: usize = 20;

/// When a clause became another than the text an act met: the time of the first commit without that text after one that
/// has it, of those about the act and since. None when no commit tells, as for a change that is in none yet.
fn changed_at(named: &Named, clause: &Clause, met: &str, worktree: &str, since: SystemTime) -> Option<SystemTime> {
    let folder = Folder::of(Path::new(worktree)).ok()?;
    let repository = Repository::of(&folder).ok()??;
    let file = PathBuf::from(places(named).first()?.file.clone());
    let root = fs::canonicalize(worktree).ok()?;
    let path = fs::canonicalize(&file).ok()?.strip_prefix(&root).ok()?.to_str()?.replace('\\', "/");
    let of_graph = file.parent()?.to_str()?.to_owned();
    let has_it = |commit| {
        let text = repository.file_at(commit, &path).ok()??;
        let mut over = Overlay::on_disk();
        over.put(file.to_str()?, text.text().to_owned());
        sources::reading(Arc::new(over) as Arc<dyn Sources>, || {
            let graphs = Graphs::under(std::slice::from_ref(&of_graph), false);
            let named = graphs.clause(&clause.graph, &clause.kind, &clause.name).ok()?;
            Some(named.is_some_and(|named| digest(&named) == met))
        })
    };
    let commits = repository.commits_of(&path, since, COMMITS).ok()?;
    let mut was_met = commits.before.as_ref().and_then(&has_it).unwrap_or(false);
    for (commit, at) in &commits.after {
        let has = has_it(commit)?;
        if was_met && !has {
            return Some(*at);
        }
        was_met = has;
    }
    None
}

/// The guards of each flow a review compared, and those it did not look at.
fn guards(act: &Act, graphs: &Graphs) -> Vec<Guards> {
    let mut compared: BTreeSet<(&str, &str)> = BTreeSet::new();
    let mut flows: Vec<&str> = act.touches.iter().map(|touch| touch.flow.as_str()).collect();
    for evidence in &act.evidence {
        if let Rests::Clause { clause, .. } = &evidence.rests {
            flows.push(&clause.graph);
            if clause.kind == "guard" {
                compared.insert((&clause.graph, &clause.name));
            }
        }
    }
    let mut told = BTreeSet::new();
    flows.retain(|flow| told.insert(*flow));
    let of = |flow: &str| {
        // a domain or a navigation graph is no flow, and has none
        let named = graphs.clause(flow, "flow", flow).ok().flatten()?;
        let all = index(&named).parts.get("guard").cloned().unwrap_or_default();
        let missed = all.iter().filter(|name| !compared.contains(&(flow, name.as_str())));
        let missed = missed.map(|name| plain(name)).collect();
        (!all.is_empty()).then(|| Guards { flow: plain(flow), total: all.len(), missed })
    };
    flows.into_iter().filter_map(of).collect()
}
