//! Who works in a repository and who has, told from the record of their acts (D:AgentAct). An agent here is one
//! session: what it did is its acts, in whichever worktree. Nothing is told that the record does not hold: a job, a
//! person or a reason nobody gave stays unsaid, and whom it works for is what it declared (D:on-behalf-is-declared).

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use delurio_record::{Act, Acts, Checkout, Ended, EndedBy, Kind, Program, Reader, Record, Time};
use gpui_kit::{App, BorrowAppContext as _, Global, SharedString};
use jiff::Timestamp;

/// The person's record, once the app was told where it is.
#[derive(Default)]
struct Kept(Option<Record>);

impl Global for Kept {}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Kept::default());
}

/// Shows the agents of this record from now on. Without one, it cannot be read.
pub fn read_from(record: Record, cx: &mut App) {
    cx.update_global::<Kept, _>(|kept, _| kept.0 = Some(record));
}

pub(crate) fn record(cx: &App) -> Option<Record> {
    cx.global::<Kept>().0.clone()
}

/// Whether an agent is at work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    /// What it does now, and since when.
    Working(Kind, SystemTime),
    /// When it said that it was done.
    Finished(SystemTime),
    /// Its session went without a word, some time after this.
    Gone(SystemTime),
}

/// Something an agent did about a graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Deed {
    /// The act's id.
    pub(crate) act: SharedString,
    pub(crate) kind: Kind,
    pub(crate) at: SystemTime,
    /// The file it was done in, from the worktree's folder; none for a test of the running app.
    pub(crate) path: Option<SharedString>,
    /// The steps of the graph it is about, by their ids. None when only the graph is known (D:act-step-never-invented).
    pub(crate) steps: Vec<SharedString>,
    /// It is not ended: the agent is at it still.
    pub(crate) is_open: bool,
}

/// What an agent did about one graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Work {
    /// The flow's id.
    pub(crate) flow: SharedString,
    /// The worktree it was last done in, and how that is called.
    pub(crate) folder: PathBuf,
    pub(crate) worktree: SharedString,
    /// The newest first.
    pub(crate) deeds: Vec<Deed>,
}

impl Work {
    /// The steps it is about, each once, the one worked at last first.
    pub(crate) fn steps(&self) -> Vec<SharedString> {
        let mut seen = BTreeSet::new();
        self.deeds.iter().flat_map(|deed| &deed.steps).filter(|step| seen.insert(*step)).cloned().collect()
    }

    /// What was done about a step, the newest first.
    pub(crate) fn about(&self, step: &str) -> impl Iterator<Item = &Deed> {
        self.deeds.iter().filter(move |deed| deed.steps.iter().any(|of| of == step))
    }

    /// The kinds of work on a step, always in one order.
    pub(crate) fn kinds_at(&self, step: &str) -> Vec<Kind> {
        let all = [Kind::EditsGraph, Kind::ChangesCode, Kind::Reviews, Kind::Tests];
        all.into_iter().filter(|kind| self.about(step).any(|deed| deed.kind == *kind)).collect()
    }
}

/// One session of an agent program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Agent {
    pub(crate) session: SharedString,
    /// The program, by the name it gives itself.
    pub(crate) name: SharedString,
    /// The session that started it, for a subagent.
    parent: Option<SharedString>,
    pub(crate) job: Option<SharedString>,
    pub(crate) person: Option<SharedString>,
    pub(crate) why: Option<SharedString>,
    /// The worktree it was last in.
    pub(crate) worktree: SharedString,
    pub(crate) status: Status,
    /// How many acts it has.
    pub(crate) acts: usize,
    /// Whether one of them rests on nothing.
    pub(crate) lacks_evidence: bool,
    /// What it did about each graph, in the order it came to them: one it comes to later moves none of the others.
    pub(crate) works: Arc<Vec<Work>>,
}

impl Agent {
    /// What it did about the graph it was at last.
    pub(crate) fn last_work(&self) -> Option<&Work> {
        // of equals, the one it came to last
        self.works.iter().max_by_key(|work| work.deeds.first().map(|deed| deed.at))
    }

    pub(crate) fn work_on(&self, flow: &str) -> Option<&Work> {
        self.works.iter().find(|work| work.flow == flow)
    }

    pub(crate) fn is_subagent(&self) -> bool {
        self.parent.is_some()
    }
}

/// The agents of a repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Agents {
    /// Those at work, the newest first. Their order stays as they work.
    pub(crate) at_work: Vec<Agent>,
    /// Those that are done, the last to finish first.
    pub(crate) finished: Vec<Agent>,
    /// What all of them did, the newest first.
    pub(crate) acts: Arc<Vec<Act>>,
}

impl Agents {
    /// Tells them from the acts of the repository, in every worktree of it.
    fn of(acts: &Acts, repository: &Checkout, now: Time) -> Self {
        // each session's, newest first
        let mut sessions: BTreeMap<&str, Vec<&Act>> = BTreeMap::new();
        for act in acts.of(repository) {
            sessions.entry(&act.who.session).or_default().push(act);
        }
        let (mut at_work, mut finished) = (Vec::new(), Vec::new());
        for its in sessions.values() {
            let Some(agent) = agent(its, |act| acts.is_left(act, now)) else { continue };
            match agent.status {
                Status::Working(..) => {
                    let began = its.last().map(|act| act.started_at);
                    at_work.push((began, agent));
                }
                Status::Finished(at) | Status::Gone(at) => finished.push((at, agent)),
            }
        }
        // both sorts are stable, so sessions of one moment stay in the order of their names
        at_work.sort_by_key(|(began, _)| std::cmp::Reverse(*began));
        finished.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        Self {
            at_work: under_their_parents(at_work.into_iter().map(|(_, agent)| agent).collect()),
            finished: under_their_parents(finished.into_iter().map(|(_, agent)| agent).collect()),
            acts: Arc::default(),
        }
    }

    pub(crate) fn get(&self, session: &str) -> Option<&Agent> {
        self.at_work.iter().chain(&self.finished).find(|agent| agent.session == session)
    }

    pub(crate) fn first(&self) -> Option<&Agent> {
        self.at_work.first().or(self.finished.first())
    }
}

/// A session, told from its acts, newest first.
fn agent(acts: &[&Act], is_left: impl Fn(&Act) -> bool) -> Option<Agent> {
    let newest = *acts.first()?;
    let said = |of: fn(&Act) -> &Option<String>| acts.iter().find_map(|act| of(act).as_deref());
    let job = said(|act| &act.who.job);
    // a reason given for another job is not this one's
    let of_this_job = |act: &&&Act| act.who.job.as_deref() == job;
    let why = acts.iter().filter(of_this_job).find_map(|act| act.who.why.as_deref());
    Some(Agent {
        session: newest.who.session.clone().into(),
        name: plain(&newest.who.agent),
        parent: said(|act| &act.who.parent_session).filter(|parent| *parent != newest.who.session).map(plain),
        job: job.map(plain),
        person: said(|act| &act.who.on_behalf_of).map(plain),
        why: why.map(plain),
        worktree: name_of(&newest.checkout),
        status: status(acts, is_left),
        acts: acts.len(),
        lacks_evidence: acts.iter().any(|act| act.evidence.is_empty()),
        works: Arc::new(works(acts)),
    })
}

/// What a session did about each graph, from its acts, newest first.
fn works(acts: &[&Act]) -> Vec<Work> {
    let mut works: Vec<Work> = Vec::new();
    let mut places: BTreeMap<&str, usize> = BTreeMap::new();
    for act in acts.iter().rev() {
        let flows: BTreeSet<_> = act.touches.iter().map(|touch| touch.flow.as_str()).collect();
        for flow in flows {
            let of_it = act.touches.iter().filter(|touch| touch.flow == flow);
            let deed = Deed {
                act: act.id.clone().into(),
                kind: act.kind,
                at: moment(act.started_at),
                path: act.places.first().map(|place| plain(&place.path)),
                steps: of_it.filter_map(|touch| touch.step.clone()).map(Into::into).collect(),
                is_open: act.ended.is_none(),
            };
            let at = *places.entry(flow).or_insert(works.len());
            let (folder, worktree) = (PathBuf::from(&act.checkout.folder), name_of(&act.checkout));
            if let Some(work) = works.get_mut(at) {
                (work.folder, work.worktree) = (folder, worktree);
                work.deeds.push(deed);
            } else {
                works.push(Work { flow: flow.to_owned().into(), folder, worktree, deeds: vec![deed] });
            }
        }
    }
    for work in &mut works {
        work.deeds.reverse();
    }
    works
}

/// What a session does now, or when it ended, from its acts, newest first.
fn status(acts: &[&Act], is_left: impl Fn(&Act) -> bool) -> Status {
    // whether a program runs is asked of the system once, and not for each act
    let mut programs: Vec<(&Option<Program>, bool)> = Vec::new();
    let mut open = Vec::new();
    for act in acts.iter().filter(|act| act.ended.is_none()) {
        let program = &act.who.program;
        let known = programs.iter().find(|(of, _)| *of == program).map(|(_, runs)| *runs);
        let runs = known.unwrap_or_else(|| !is_left(act));
        if known.is_none() {
            programs.push((program, runs));
        }
        if runs {
            open.push(act);
        }
    }
    if let Some(newest) = open.first() {
        // an agent leaves its acts open while it works, so it has been at this since the first of those alike
        let alike = open.iter().take_while(|act| act.kind == newest.kind);
        let since = alike.last().map_or(newest.started_at, |act| act.started_at);
        return Status::Working(newest.kind, moment(since));
    }
    let last_end = acts.iter().filter_map(|act| act.ended).max_by_key(|ended| ended.at);
    if let Some(Ended { at, by: EndedBy::Session }) = last_end
        && acts.iter().all(|act| act.ended.is_some())
    {
        return Status::Finished(moment(at));
    }
    // what delurio ended was over before that, and nobody knows when: only what the session itself told is a sign of it
    let heard = |act: &&Act| {
        let given = act.evidence.iter().map(|evidence| evidence.given_at).max();
        let ended = act.ended.filter(|ended| ended.by == EndedBy::Session).map(|ended| ended.at);
        given.max(ended).max(Some(act.started_at))
    };
    Status::Gone(moment(acts.iter().filter_map(heard).max().unwrap_or_default()))
}

/// Puts each subagent after the one that started it, when that is among them too.
fn under_their_parents(agents: Vec<Agent>) -> Vec<Agent> {
    let there: BTreeSet<_> = agents.iter().map(|agent| agent.session.clone()).collect();
    let mut under: BTreeMap<SharedString, Vec<Agent>> = BTreeMap::new();
    let mut waiting = Vec::new();
    for agent in agents {
        match agent.parent.clone().filter(|parent| there.contains(parent)) {
            Some(parent) => under.entry(parent).or_default().push(agent),
            None => waiting.push(agent),
        }
    }
    waiting.reverse();
    let mut ordered = Vec::new();
    while let Some(agent) = waiting.pop() {
        waiting.extend(under.remove(&agent.session).into_iter().flatten().rev());
        ordered.push(agent);
    }
    // sessions that say they started each other are under nobody
    ordered.extend(under.into_values().flatten());
    ordered
}

/// A worktree by its folder's name. One beside the repository's own has the folder it is in before it.
pub(crate) fn name_of(checkout: &Checkout) -> SharedString {
    let folder = Path::new(&checkout.folder);
    let name = |path: &Path| path.file_name().map(|name| name.to_string_lossy().into_owned());
    let own = name(folder).unwrap_or_else(|| checkout.folder.clone());
    let is_linked = checkout.git_common_dir.as_ref().is_some_and(|git| Path::new(git).parent() != Some(folder));
    match folder.parent().and_then(name).filter(|_| is_linked) {
        Some(above) => plain(&format!("{above}/{own}")),
        None => plain(&own),
    }
}

/// What an agent wrote, in one line.
pub(crate) fn plain(text: &str) -> SharedString {
    text.chars().map(|letter| if letter.is_control() { ' ' } else { letter }).collect::<String>().into()
}

/// A time of the record. Anyone may have written it: one later than any calendar has is the last that one has.
pub(crate) fn moment(at: Time) -> SystemTime {
    let last = u64::try_from(Timestamp::MAX.as_millisecond()).unwrap_or_default();
    UNIX_EPOCH + Duration::from_millis(at.0.min(last))
}

/// After how many looks the agents are told anew when nothing was written: one may have gone without a word.
const QUIET_LOOKS: u32 = 10;

/// The record of a folder's repository, followed as it grows. It takes no lock, so no agent waits for it. Each call
/// reads files and may run a program: none is for the thread that draws.
pub(crate) struct Following {
    reader: Reader,
    repository: Checkout,
    /// The acts of the repository as they were copied at the last look.
    acts: Arc<Vec<Act>>,
    quiet: Option<u32>,
}

impl Following {
    /// # Errors
    ///
    /// When the record cannot be read (`D:readActs.RECORD_UNREADABLE`).
    pub(crate) fn start(record: &Record, folder: &Path) -> io::Result<Self> {
        Ok(Self { reader: record.read()?, repository: Checkout::of(folder), acts: Arc::default(), quiet: None })
    }

    /// The agents, when they may be others than at the last look.
    ///
    /// # Errors
    ///
    /// As [`Self::start`]'s. A record with lines that cannot be read and no agent of this repository is one: that
    /// nobody worked here is said only when it is known (F(desktop.agents.watch) `nobody-only-when-nobody`).
    pub(crate) fn look(&mut self) -> io::Result<Option<Agents>> {
        let has_grown = self.reader.refresh()?;
        match &mut self.quiet {
            Some(looks) if !has_grown && *looks < QUIET_LOOKS => {
                *looks += 1;
                return Ok(None);
            }
            quiet => *quiet = Some(1),
        }
        let acts = self.reader.acts();
        let mut agents = Agents::of(acts, &self.repository, Time::now());
        if has_grown || self.acts.is_empty() {
            self.acts = Arc::new(acts.of(&self.repository).cloned().collect());
        }
        agents.acts = self.acts.clone();
        if agents.first().is_none() && acts.newer() + acts.broken() > 0 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Some(agents))
    }
}
