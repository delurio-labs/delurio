//! Every graph of a folder, and who is at work on each (F(desktop.graphs.overview)). The graphs are the folder's own; the
//! agents are those at work in any worktree of its repository, each on the graphs and the steps its acts say and on no
//! other (D:act-step-never-invented). What is ended lights nothing here: the Agents screen has it.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, mem,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use delurio_desktop_source::Place;
use delurio_record::{Checkout, Kind, Record};
use gpui_kit::SharedString;

use crate::agents::{self, Agent};

/// The kinds of work, in the order they are told. One that edits a graph comes first.
pub(crate) const KINDS: [Kind; 4] = [Kind::EditsGraph, Kind::ChangesCode, Kind::Reviews, Kind::Tests];

/// After how many looks the folder is searched anew when its graphs are as they were: one may have been added.
const QUIET_LOOKS: u32 = 10;

/// When a file was written and how large it is: another one says that its text may be another.
pub(crate) type Stamp = Option<(SystemTime, u64)>;

/// A flow's steps in its file's order, each by its id with what it is called.
type Steps = Arc<Vec<(SharedString, SharedString)>>;

/// An agent at work on a graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct On {
    pub(crate) session: SharedString,
    /// The program, by the name it gives itself.
    pub(crate) name: SharedString,
    pub(crate) is_subagent: bool,
    pub(crate) job: Option<SharedString>,
    pub(crate) worktree: SharedString,
    /// What it does, and at which step. At none when only the graph is known.
    work: BTreeSet<(usize, Option<SharedString>)>,
}

impl On {
    /// The kinds of its work.
    pub(crate) fn kinds(&self) -> impl Iterator<Item = Kind> {
        KINDS
            .into_iter()
            .enumerate()
            .filter(|(at, _)| self.work.iter().any(|(kind, _)| kind == at))
            .map(|(_, kind)| kind)
    }

    fn does(&self, kind: Kind, step: &str) -> bool {
        self.work.iter().any(|(at, of)| KINDS[*at] == kind && of.as_deref() == Some(step))
    }

    /// The kinds of its work at a step.
    pub(crate) fn kinds_at(&self, step: &str) -> impl Iterator<Item = Kind> {
        KINDS.into_iter().filter(move |kind| self.does(*kind, step))
    }
}

/// An agent edits a step that another works from, whose evidence may go stale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Clash<'a> {
    pub(crate) step: SharedString,
    pub(crate) editor: &'a On,
    pub(crate) other: &'a On,
    /// What the other does there.
    pub(crate) kind: Kind,
}

/// A graph of the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Graph {
    /// Its flow's id.
    pub(crate) flow: SharedString,
    pub(crate) title: Option<SharedString>,
    /// Its flow.yaml, by its path from the folder.
    pub(crate) file: SharedString,
    pub(crate) stamp: Stamp,
    /// None while its file does not read.
    steps: Option<Steps>,
    /// Those at work on it, in the Agents screen's order.
    pub(crate) on: Vec<On>,
    /// The steps that they are at and this copy has not, with what their own worktree calls them.
    elsewhere: BTreeMap<SharedString, SharedString>,
}

impl Graph {
    pub(crate) fn name(&self) -> &SharedString {
        self.title.as_ref().unwrap_or(&self.flow)
    }

    /// How many steps it has.
    pub(crate) fn count(&self) -> Option<usize> {
        self.steps.as_ref().map(|steps| steps.len())
    }

    /// Whether an agent at work edits it.
    fn is_edited(&self) -> bool {
        self.on.iter().any(|on| on.kinds().any(|kind| kind == Kind::EditsGraph))
    }

    /// The steps that agents are at, in the flow's own order, and then those this copy has not.
    pub(crate) fn lit(&self) -> Vec<SharedString> {
        let mut at: BTreeSet<_> =
            self.on.iter().flat_map(|on| on.work.iter().filter_map(|(_, step)| step.clone())).collect();
        let own = self.steps.iter().flat_map(|steps| steps.iter());
        let mut lit: Vec<_> = own.filter_map(|(step, _)| at.take(step)).collect();
        lit.extend(at);
        lit
    }

    /// What a step is called, and its id where nothing calls it otherwise.
    pub(crate) fn step<'a>(&'a self, step: &'a SharedString) -> &'a SharedString {
        let own = self.steps.iter().flat_map(|steps| steps.iter()).find(|(id, _)| id == step);
        own.map(|(_, title)| title).or_else(|| self.elsewhere.get(step)).unwrap_or(step)
    }

    /// What the steps are called that agents are at and this copy has not.
    pub(crate) fn elsewhere(&self) -> impl Iterator<Item = &SharedString> {
        self.elsewhere.values()
    }

    /// Where one edits what another works from: of each two at a step one, whatever else the other does there.
    pub(crate) fn clashes(&self) -> Vec<Clash<'_>> {
        let mut clashes = Vec::new();
        for step in self.lit() {
            for editor in self.on.iter().filter(|on| on.does(Kind::EditsGraph, &step)) {
                for other in self.on.iter().filter(|on| on.session != editor.session) {
                    if let Some(kind) = other.kinds_at(&step).find(|kind| *kind != Kind::EditsGraph) {
                        clashes.push(Clash { step: step.clone(), editor, other, kind });
                    }
                }
            }
        }
        clashes
    }
}

/// The folder's graphs, and who is at work.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Overview {
    /// In the order of their ids: a part's are together.
    pub(crate) graphs: Vec<Graph>,
    /// Whether the record was read: if not, nobody is on any graph because nobody knows.
    pub(crate) is_read: bool,
    /// How many agents at work are on no graph of the folder.
    pub(crate) unplaced: usize,
}

impl Overview {
    pub(crate) fn get(&self, flow: &str) -> Option<&Graph> {
        self.graphs.binary_search_by(|graph| (*graph.flow).cmp(flow)).ok().map(|at| &self.graphs[at])
    }

    /// The graphs that agents are at work on: those with the most of them first, and of equals those being edited.
    pub(crate) fn worked(&self) -> Vec<&Graph> {
        let mut worked: Vec<_> = self.graphs.iter().filter(|graph| !graph.on.is_empty()).collect();
        // the sort is stable: of equals in that too, the order of their ids stays
        worked.sort_by_key(|graph| std::cmp::Reverse((graph.on.len(), graph.is_edited())));
        worked
    }
}

/// A flow's file as it was last read.
#[derive(Clone)]
struct Read {
    file: String,
    title: Option<SharedString>,
    stamp: Stamp,
    steps: Option<Steps>,
    /// Its file said no flow at the last look.
    is_left: bool,
}

impl Read {
    fn of(place: &Place, file: String, title: Option<&str>) -> Self {
        // the stamp first: what is written in between is read again
        let stamp = stamp_of(place.path(), &file);
        let steps = place.steps(&file).map(|steps| {
            Arc::new(steps.into_iter().map(|(id, title)| (id.into(), agents::plain(&title))).collect::<Vec<_>>())
        });
        Self { file, title: title.map(agents::plain), stamp, steps, is_left: false }
    }
}

fn stamp_of(folder: &Path, file: &str) -> Stamp {
    let is = fs::metadata(folder.join(file)).ok()?;
    Some((is.modified().ok()?, is.len()))
}

/// The flows of a folder, followed as their files change.
struct Flows {
    place: Place,
    read: BTreeMap<String, Read>,
    looks: u32,
}

impl Flows {
    fn of(place: Place) -> Self {
        Self { place, read: BTreeMap::new(), looks: 0 }
    }

    /// Reads what is another than at the last look.
    fn look(&mut self) {
        let is_as_it_was = |read: &Read| stamp_of(self.place.path(), &read.file) == read.stamp;
        let is_quiet = !self.looks.is_multiple_of(QUIET_LOOKS) && self.read.values().all(is_as_it_was);
        self.looks = if is_quiet { self.looks + 1 } else { 1 };
        if is_quiet {
            return;
        }
        let mut before = mem::take(&mut self.read);
        for (id, flow) in self.place.flows() {
            let same = before.remove(&id).filter(|read| {
                !read.is_left && read.file == flow.path && stamp_of(self.place.path(), &read.file) == read.stamp
            });
            let read = same.unwrap_or_else(|| Read::of(&self.place, flow.path, flow.title.as_deref()));
            self.read.insert(id, read);
        }
        // a file that says no flow may be half written: it is as it was until the next look
        let is_passing = |read: &Read| {
            let is_another_s = self.read.values().any(|other| other.file == read.file);
            !read.is_left && !is_another_s && stamp_of(self.place.path(), &read.file).is_some()
        };
        let left: Vec<_> = before.into_iter().filter(|(_, read)| is_passing(read)).collect();
        if !left.is_empty() {
            self.looks = 0;
            self.read.extend(left.into_iter().map(|(id, read)| (id, Read { is_left: true, ..read })));
        }
    }
}

/// The folder's graphs and its repository's record, followed together. Each look reads files: none is for the thread
/// that draws.
pub(crate) struct Following {
    /// None once it cannot be read.
    record: Option<agents::Following>,
    at_work: Vec<Agent>,
    flows: Flows,
    /// Those of the worktrees that have a step this folder's copy has not.
    others: BTreeMap<PathBuf, Option<Flows>>,
    seen: Option<Overview>,
}

impl Following {
    pub(crate) fn start(record: Option<&Record>, place: Place) -> Self {
        let record = record.and_then(|record| agents::Following::start(record, place.path()).ok());
        Self { record, at_work: Vec::new(), flows: Flows::of(place), others: BTreeMap::new(), seen: None }
    }

    /// The graphs and who is on them, when that is another than at the last look.
    pub(crate) fn look(&mut self) -> Option<Overview> {
        self.flows.look();
        match self.record.as_mut().map(agents::Following::look) {
            Some(Ok(Some(agents))) => self.at_work = agents.at_work,
            Some(Ok(None)) => {}
            Some(Err(_)) | None => (self.record, self.at_work) = (None, Vec::new()),
        }
        let now = self.tell();
        if self.seen.as_ref() == Some(&now) {
            return None;
        }
        self.seen = Some(now.clone());
        Some(now)
    }

    fn tell(&mut self) -> Overview {
        let graph = |(id, read): (&String, &Read)| Graph {
            flow: id.clone().into(),
            title: read.title.clone(),
            file: read.file.clone().into(),
            stamp: read.stamp,
            steps: read.steps.clone(),
            on: Vec::new(),
            elsewhere: BTreeMap::new(),
        };
        let graphs = self.flows.read.iter().map(graph).collect();
        let mut overview = Overview { graphs, is_read: self.record.is_some(), unplaced: 0 };
        let mut looked = BTreeSet::new();
        for agent in &self.at_work {
            let mut is_placed = false;
            for work in agent.works.iter() {
                let open = work.deeds.iter().filter(|deed| deed.is_open);
                let does = open.flat_map(|deed| {
                    let kind = KINDS.iter().position(|kind| *kind == deed.kind).unwrap_or_default();
                    let unknown = deed.steps.is_empty().then_some(None);
                    deed.steps.iter().cloned().map(Some).chain(unknown).map(move |step| (kind, step))
                });
                let does: BTreeSet<_> = does.collect();
                let at = overview.graphs.binary_search_by(|graph| graph.flow.cmp(&work.flow));
                let (false, Ok(at)) = (does.is_empty(), at) else { continue };
                is_placed = true;
                let graph = &mut overview.graphs[at];
                if let Some(own) = &graph.steps {
                    let steps = does.iter().filter_map(|(_, step)| step.as_ref());
                    for step in steps.filter(|step| !own.iter().any(|(id, _)| id == *step)) {
                        if looked.insert(work.folder.clone()) {
                            look_in(&mut self.others, &work.folder);
                        }
                        let theirs = self.others.get(&work.folder).and_then(Option::as_ref);
                        let theirs = theirs.and_then(|flows| flows.read.get(&*work.flow)?.steps.as_ref());
                        let title = theirs.and_then(|steps| steps.iter().find(|(id, _)| id == step));
                        let title = title.map_or_else(|| step.clone(), |(_, title)| title.clone());
                        // one that several are at may have a name in one of their worktrees alone
                        let said = graph.elsewhere.entry(step.clone()).or_insert_with(|| title.clone());
                        if said == step {
                            *said = title;
                        }
                    }
                }
                graph.on.push(On {
                    session: agent.session.clone(),
                    name: agent.name.clone(),
                    is_subagent: agent.is_subagent(),
                    job: agent.job.clone(),
                    worktree: work.worktree.clone(),
                    work: does,
                });
            }
            overview.unplaced += usize::from(!is_placed);
        }
        self.others.retain(|folder, _| looked.contains(folder));
        overview
    }
}

/// Reads the flows of an agent's worktree as they are now.
fn look_in(others: &mut BTreeMap<PathBuf, Option<Flows>>, folder: &Path) {
    let flows = others.entry(folder.to_owned()).or_default();
    if flows.is_none() {
        // the folder that is gone may come back
        *flows = Place::of(Path::new(&Checkout::of(folder).folder)).ok().map(Flows::of);
    }
    if let Some(flows) = flows {
        flows.look();
    }
}
