//! What is written to the record of acts, and what is refused. Each write is one line, whole or not there at all.

use std::collections::HashSet;
use std::fs::File;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, BufRead, BufReader};
use std::path::PathBuf;

use crate::act::{
    Act, Clause, EndedBy, Evidence, Found, GivenBy, How, Judge, Judgement, Kind, Link, NewAct, NewEvidence, Rests,
    Touch,
};
use crate::fold::{Acts, Envelope, Event, Line, Reader};
use crate::readings::{Readings, holding};
use crate::repository::{Checkout, written};
use crate::time::Time;
use crate::{file, state_folder_or_why};

const FILE: &str = "acts.jsonl";
const LOCK: &str = "acts.lock";

/// the lengths of D:AgentAct and D:ActEvidence, in characters
const JOB: usize = 200;
const WHY: usize = 500;
const NAME: usize = 200;
const WORD: usize = 2000;
const APP: usize = 500;

/// Why something was not kept. None of them is a reason to stop the agent's work (D:record-stops-nothing).
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum NotKept {
    /// The disk is full, or the record cannot be opened (`RECORD_UNWRITABLE`).
    #[error("the record {} could not be written: {source}", path.display())]
    Unwritable {
        /// The record's file.
        path: PathBuf,
        /// What the system said.
        source: io::Error,
    },
    /// No act has this id: it was erased, or never kept.
    #[error("the record has no act {0}")]
    NoSuchAct(String),
    /// The act has no evidence of this id.
    #[error("the record has no evidence {0}")]
    NoSuchEvidence(String),
    /// The act is another session's (`NOT_ITS_ACT`).
    #[error("the act {0} is another session's")]
    NotItsAct(String),
    /// The act is over, and only a judgement is added to it.
    #[error("the act {0} has ended")]
    HasEnded(String),
    /// A change of a graph rested on a graph's clause that is no need, or another act on no clause (`WRONG_SIDE`).
    #[error("{}", if *.0 == Kind::EditsGraph {
        "a change of a graph rests on a person's word, a need or the app as it is, never on another part of a graph"
    } else {
        "only a change of a graph rests on a word or on the app: this act rests on a graph's clause"
    })]
    WrongSide(Kind),
    /// The session that made the change judges its own evidence (`ITS_OWN_CHANGE`).
    #[error("the session that made the change does not judge it")]
    ItsOwnChange,
    /// A text is longer than is kept, and it is kept as it was said or not at all.
    #[error("the {what} is longer than {most} characters")]
    TooLong {
        /// Which text.
        what: &'static str,
        /// How long it may be.
        most: usize,
    },
    /// The caller told a step in a way the act cannot have it.
    #[error("a step of the flow {} cannot be told so of this act", .0.flow)]
    NotSoTold(Touch),
}

/// Which acts the person erases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Erase {
    /// Every act and every reading.
    All,
    /// Those done in this folder's worktree, there or gone.
    Folder(PathBuf),
    /// Those of this repository, in every worktree of it.
    Repository(Checkout),
}

/// This person's record of acts on this machine.
#[derive(Clone, Debug)]
pub struct Record {
    folder: PathBuf,
}

impl Record {
    /// # Errors
    /// When the environment names no folder for it.
    pub fn of_environment() -> io::Result<Self> {
        Ok(Self::in_folder(state_folder_or_why()?))
    }

    /// The record kept in this folder.
    #[must_use]
    pub fn in_folder(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// The file it is in, to be watched or named to the person.
    #[must_use]
    pub fn file(&self) -> PathBuf {
        self.folder.join(FILE)
    }

    /// The readings kept beside it.
    #[must_use]
    pub fn readings(&self) -> Readings {
        Readings::in_folder(self.folder.clone())
    }

    /// Reads it as it is now; [`Reader::refresh`] then follows it.
    ///
    /// # Errors
    /// When it is there and cannot be read (`D:readActs.RECORD_UNREADABLE`).
    pub fn read(&self) -> io::Result<Reader> {
        let mut reader = Reader::new(self.file());
        reader.refresh()?;
        Ok(reader)
    }

    /// Keeps an act that begins now, with the clauses its piece of code cites (D:recordAct).
    ///
    /// # Errors
    /// When it is not kept.
    pub fn act(&self, new: NewAct) -> Result<Act, NotKept> {
        self.act_at(new, Time::now())
    }

    pub(crate) fn act_at(&self, new: NewAct, at: Time) -> Result<Act, NotKept> {
        let NewAct { mut who, kind, checkout, mut places, touches, citations } = new;
        who.job = who.job.map(|job| cut(&job, JOB));
        who.why = who.why.map(|why| cut(&why, WHY));
        for place in &mut places {
            place.name = place.name.take().map(|name| cut(&name, NAME));
        }
        for touch in &touches {
            let is_told = match touch.how {
                How::EditedLines => kind == Kind::EditsGraph,
                How::Citation => kind == Kind::ChangesCode,
                How::Comparison => kind == Kind::Reviews,
                How::Scenario => kind == Kind::Tests,
                How::Affected => true,
                How::Evidence => false,
            };
            // a cited or compared part that leads to no step still tells its flow
            let is_whole = match touch.step {
                Some(_) => touch.how != How::Affected,
                None => matches!(touch.how, How::Affected | How::Citation | How::Comparison),
            };
            if !is_told || !is_whole {
                return Err(NotKept::NotSoTold(touch.clone()));
            }
        }
        let mut act = Act {
            id: format!("a{:016x}", chance()),
            who,
            kind,
            checkout,
            places,
            touches: Vec::new(),
            evidence: Vec::new(),
            started_at: at,
            ended: None,
        };
        act.add(touches);
        for new in citations {
            let evidence = self.evidence(&act, new, GivenBy::Citation, at)?;
            act.evidence.push(evidence);
        }
        self.write(at, || Ok(Event::Act(Box::new(act.clone()))))?;
        Ok(act)
    }

    /// Adds steps that the act's work told after it began: those a scenario walked, or a review's clauses lead to.
    ///
    /// # Errors
    /// When they are not kept.
    pub fn steps(&self, act: &str, session: &str, touches: Vec<Touch>) -> Result<(), NotKept> {
        self.write(Time::now(), || {
            let act = self.its_own(act, session)?;
            let how = match act.kind {
                Kind::Reviews => How::Comparison,
                Kind::Tests => How::Scenario,
                Kind::EditsGraph | Kind::ChangesCode => How::Affected,
            };
            if let Some(not) = touches.iter().find(|t| t.step.is_none() || t.how != how) {
                return Err(NotKept::NotSoTold(not.clone()));
            }
            Ok(Event::Step { act: act.id, touches })
        })
    }

    /// Adds what a replay walked to its act: the steps, and what was found of each clause it held the app to, as the
    /// replay's own judgement.
    ///
    /// # Errors
    /// When none of it is kept.
    pub fn tested(
        &self,
        act: &str,
        session: &str,
        touches: Vec<Touch>,
        found: Vec<(NewEvidence, Found)>,
    ) -> Result<(), NotKept> {
        let _held = self.hold()?;
        let at = Time::now();
        let mut act = self.its_own(act, session)?;
        if let Some(not) =
            touches.iter().find(|t| act.kind != Kind::Tests || t.step.is_none() || t.how != How::Scenario)
        {
            return Err(NotKept::NotSoTold(not.clone()));
        }
        let mut events = vec![Event::Step { act: act.id.clone(), touches }];
        for (new, result) in found {
            let evidence = self.evidence(&act, new, GivenBy::Agent, at)?;
            act.evidence.push(evidence.clone());
            let judged_in_session = Some(session.to_string());
            let judgement = Judgement { result, judged_by: Judge::Replay, judged_in_session, at };
            let id = evidence.id.clone();
            events.push(Event::Evidence { act: act.id.clone(), evidence: Box::new(evidence), touches: Vec::new() });
            events.push(Event::Judgement { act: act.id.clone(), evidence: id, judgement });
        }
        let lines: io::Result<String> = events.into_iter().map(|event| Line::new(at, event).written()).collect();
        lines.and_then(|lines| self.append(&lines, at)).map_err(|e| self.unwritable(e))
    }

    /// Keeps what the agent says its act rests on (D:giveEvidence). `steps` are those the clause leads to, by flow and
    /// state: a review is about each of them, and another act only when its step was unknown.
    ///
    /// # Errors
    /// When it is not kept.
    pub fn give(
        &self,
        act: &str,
        session: &str,
        new: NewEvidence,
        steps: Vec<(String, String)>,
    ) -> Result<Evidence, NotKept> {
        self.give_at(act, session, new, steps, Time::now())
    }

    pub(crate) fn give_at(
        &self,
        act: &str,
        session: &str,
        new: NewEvidence,
        steps: Vec<(String, String)>,
        at: Time,
    ) -> Result<Evidence, NotKept> {
        let mut given = None;
        self.write(at, || {
            let act = self.its_own(act, session)?;
            let how = match (act.kind, new.link) {
                // only a clause leads to a step
                _ if !matches!(new.rests, Rests::Clause { .. }) => None,
                (Kind::Reviews, Link::ComparedWith) => Some(How::Comparison),
                _ => (!act.step_is_known()).then_some(How::Evidence),
            };
            let touches = how.map_or_else(Vec::new, |how| {
                steps.into_iter().map(|(flow, step)| Touch { flow, step: Some(step), how }).collect()
            });
            let evidence = self.evidence(&act, new, GivenBy::Agent, at)?;
            given = Some(evidence.clone());
            Ok(Event::Evidence { act: act.id, evidence: Box::new(evidence), touches })
        })?;
        given.ok_or_else(|| NotKept::NoSuchAct(act.to_string()))
    }

    /// Keeps whether the repository does what a piece of evidence says (D:judgeEvidence). An agent judges the acts of
    /// other sessions and its own reviews; a check and a replay judge any.
    ///
    /// # Errors
    /// When it is not kept.
    pub fn judge(&self, evidence: &str, result: Found, by: Judge, session: Option<&str>) -> Result<(), NotKept> {
        self.write(Time::now(), || {
            let none = || NotKept::NoSuchEvidence(evidence.to_string());
            let act = self.find(evidence.split_once('.').ok_or_else(none)?.0)?.ok_or_else(none)?;
            if !act.evidence.iter().any(|e| e.id == evidence) {
                return Err(none());
            }
            // an agent that has no session cannot be told from the one that made the change
            let is_own = session.is_none_or(|session| session == act.who.session);
            if by == Judge::Agent && is_own && act.kind != Kind::Reviews {
                return Err(NotKept::ItsOwnChange);
            }
            let judgement = Judgement {
                result,
                judged_by: by,
                judged_in_session: session.map(str::to_string),
                at: Time::default(),
            };
            Ok(Event::Judgement { act: act.id, evidence: evidence.to_string(), judgement })
        })
    }

    /// Ends an act, as its own session says (D:endAct).
    ///
    /// # Errors
    /// When that is not kept.
    pub fn end(&self, act: &str, session: &str) -> Result<(), NotKept> {
        self.end_at(act, session, Time::now())
    }

    pub(crate) fn end_at(&self, act: &str, session: &str, at: Time) -> Result<(), NotKept> {
        self.write(at, || Ok(Event::End { act: self.its_own(act, session)?.id, by: EndedBy::Session }))
    }

    /// Ends every act of the session that goes on, as the session says when it is over. Their ids.
    ///
    /// # Errors
    /// When the record cannot be read or written.
    pub fn end_session(&self, session: &str) -> Result<Vec<String>, NotKept> {
        let is_its = |_: &Acts, act: &Act| act.who.session == session && act.ended.is_none();
        self.end_all(Time::now(), EndedBy::Session, is_its)
    }

    /// Whether the session was told less than `millis` ago how an act of this kind is given its evidence. It is told at
    /// the first act that lacks some, and again at the first one that long after. A record that cannot be read tells
    /// nothing.
    #[must_use]
    pub fn was_told(&self, session: &str, kind: Kind, millis: u64) -> bool {
        self.was_told_at(session, kind, millis, Time::now())
    }

    pub(crate) fn was_told_at(&self, session: &str, kind: Kind, millis: u64, at: Time) -> bool {
        let (Ok(bytes), Ok(own)) = (self.bytes(), serde_json::to_string(session)) else { return false };
        let mut told: Option<Time> = None;
        for line in holding(&bytes, &own).filter_map(|line| serde_json::from_slice::<Line>(line).ok()) {
            let Event::Act(act) = line.event else { continue };
            let lacks = act.evidence.is_empty() || !act.step_is_known();
            let is_again = told.is_none_or(|last| line.at.0 >= last.0.saturating_add(millis));
            if act.who.session == session && act.kind == kind && lacks && is_again {
                told = Some(line.at);
            }
        }
        told.is_some_and(|last| at.0 < last.0.saturating_add(millis))
    }

    /// Ends the acts whose session is over without a word: its program is gone or, where that cannot be told, nothing
    /// was heard of it for a day. How many there were.
    ///
    /// # Errors
    /// When the record cannot be read or written.
    pub fn end_abandoned(&self) -> Result<usize, NotKept> {
        self.end_abandoned_at(Time::now())
    }

    pub(crate) fn end_abandoned_at(&self, at: Time) -> Result<usize, NotKept> {
        Ok(self.end_all(at, EndedBy::Delurio, |acts, act| acts.is_left(act, at))?.len())
    }

    fn end_all(&self, at: Time, by: EndedBy, is_over: impl Fn(&Acts, &Act) -> bool) -> Result<Vec<String>, NotKept> {
        if !self.file().exists() {
            return Ok(Vec::new());
        }
        let _held = self.hold()?;
        let mut acts = Acts::default();
        acts.take(&self.bytes()?);
        let over: Vec<String> = acts.all().iter().filter(|act| is_over(&acts, act)).map(|act| act.id.clone()).collect();
        let line = |act: &String| Line::new(at, Event::End { act: act.clone(), by }).written();
        let lines: io::Result<String> = over.iter().map(line).collect();
        if !over.is_empty() {
            lines.and_then(|lines| self.append(&lines, at)).map_err(|e| self.unwritable(e))?;
        }
        Ok(over)
    }

    /// Erases what ended 90 days ago or longer, where there is a record. Each write does it too.
    ///
    /// # Errors
    /// When the record cannot be read or written.
    pub fn erase_old(&self) -> Result<(), NotKept> {
        if !self.file().exists() {
            return Ok(());
        }
        let _held = self.hold()?;
        self.erase_expired(Time::now()).map_err(|e| self.unwritable(e))
    }

    /// Erases acts for the person, with their evidence and their sessions' readings (D:eraseActs). A reading that an act
    /// left in the record rests on stays. How many acts there were.
    ///
    /// # Errors
    /// When the record cannot be read or written: nothing, or not all, was erased.
    pub fn erase(&self, which: &Erase) -> Result<usize, NotKept> {
        if !self.folder.exists() {
            return Ok(0);
        }
        let _held = self.hold()?;
        let erased = match which {
            Erase::All => self.erase_all(),
            Erase::Folder(folder) => {
                let folder = written(folder);
                self.erase_with_readings(|checkout| checkout.folder == folder)
            }
            Erase::Repository(repository) => self.erase_with_readings(|checkout| checkout.is_of(repository)),
        };
        erased.map_err(|e| self.unwritable(e))
    }

    fn erase_all(&self) -> io::Result<usize> {
        let mut acts = Acts::default();
        acts.take(&file::read(&self.file())?);
        file::erase(&self.file())?;
        self.readings().erase_all()?;
        Ok(acts.all().len())
    }

    fn erase_with_readings(&self, is_erased: impl Fn(&Checkout) -> bool) -> io::Result<usize> {
        let (gone, left) = self.rewrite(Time::now(), |line, _| line.checkout().is_some_and(|c| is_erased(&c)))?;
        let sessions: HashSet<String> = gone.iter().map(|act| act.who.session.clone()).collect();
        let rested_on = |act: &Act| {
            let session = act.who.session.clone();
            act.evidence.iter().filter_map(|e| e.read_id.clone()).map(|id| (session.clone(), id)).collect::<Vec<_>>()
        };
        self.readings().erase_of(&sessions, &left.iter().flat_map(rested_on).collect())?;
        Ok(gone.len())
    }

    /// evidence as it is kept, held to what its act can rest on (D:graph-edit-rests-outside-the-graph)
    fn evidence(&self, act: &Act, new: NewEvidence, by: GivenBy, at: Time) -> Result<Evidence, NotKept> {
        let is_right = match &new.rests {
            Rests::Clause { clause, .. } => act.kind != Kind::EditsGraph || clause.kind == "need",
            Rests::Word { .. } | Rests::App { .. } => act.kind == Kind::EditsGraph,
        };
        if !is_right {
            return Err(NotKept::WrongSide(act.kind));
        }
        let read = |clause: &Clause, digest: &str| {
            self.readings().before(&act.who.session, clause, digest, act.started_at).map(|r| r.id)
        };
        let read_id = match &new.rests {
            Rests::Clause { clause, clause_digest, .. } => read(clause, clause_digest),
            Rests::Word { word } => whole("word", &word.text, WORD).map(|()| None)?,
            Rests::App { app } => whole("account of the app", app, APP).map(|()| None)?,
        };
        let id = format!("{}.{}", act.id, act.evidence.len() + 1);
        Ok(Evidence { id, rests: new.rests, link: new.link, given_by: by, read_id, given_at: at, judgement: None })
    }

    /// Writes the line of the event that `event` finds right, with the record held.
    fn write(&self, at: Time, event: impl FnOnce() -> Result<Event, NotKept>) -> Result<(), NotKept> {
        let _held = self.hold()?;
        let line = Line::new(at, event()?);
        line.written().and_then(|line| self.append(&line, at)).map_err(|e| self.unwritable(e))
    }

    fn hold(&self) -> Result<File, NotKept> {
        let held = file::make_folder(&self.folder).and_then(|()| file::lock(&self.folder.join(LOCK)));
        held.map_err(|e| self.unwritable(e))
    }

    fn bytes(&self) -> Result<Vec<u8>, NotKept> {
        file::read(&self.file()).map_err(|e| self.unwritable(e))
    }

    /// One act, put together from the lines that hold its id: the others are not parsed.
    fn find(&self, id: &str) -> Result<Option<Act>, NotKept> {
        let bytes = self.bytes()?;
        let mut acts = Acts::default();
        let holds = |line: &&[u8]| !id.is_empty() && line.windows(id.len()).any(|w| w == id.as_bytes());
        for line in bytes.split(|b| *b == b'\n').filter(holds) {
            acts.take(line);
        }
        Ok(acts.get(id).cloned())
    }

    /// the act, where it is this session's and goes on
    fn its_own(&self, id: &str, session: &str) -> Result<Act, NotKept> {
        let act = self.find(id)?.ok_or_else(|| NotKept::NoSuchAct(id.to_string()))?;
        if act.who.session != session {
            return Err(NotKept::NotItsAct(id.to_string()));
        }
        if act.ended.is_some() {
            return Err(NotKept::HasEnded(id.to_string()));
        }
        Ok(act)
    }

    fn unwritable(&self, source: io::Error) -> NotKept {
        NotKept::Unwritable { path: self.file(), source }
    }

    fn append(&self, lines: &str, now: Time) -> io::Result<()> {
        // what could not be erased now is erased by a later write: it is no reason to lose this one
        let _ = self.erase_expired(now);
        let is_new = std::fs::metadata(self.file()).map_or(true, |file| file.len() == 0);
        let first = if is_new { first_line(now, now.kept_until())? } else { String::new() };
        file::append(&self.file(), &(first + lines))
    }

    /// The first line says until when nothing is to be erased, so most writes read no further.
    fn erase_expired(&self, now: Time) -> io::Result<()> {
        let mut first = Vec::new();
        match File::open(self.file()) {
            Ok(file) => BufReader::new(file).read_until(b'\n', &mut first)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        match serde_json::from_slice(&first) {
            Ok(Line { event: Event::Record { due, .. }, .. }) if now < due => Ok(()),
            _ if first.is_empty() => Ok(()),
            _ => {
                self.rewrite(now, |_, act| act.is_some_and(|act| expires(act).is_some_and(|at| at <= now))).map(|_| ())
            }
        }
    }

    /// Writes the record anew without the acts that `is_erased` names by their first line, and without broken lines,
    /// which nothing tells when to erase. The other lines stay as they are, a newer delurio's too. The acts that went,
    /// and those that stay.
    fn rewrite(
        &self,
        now: Time,
        is_erased: impl Fn(&Envelope, Option<&Act>) -> bool,
    ) -> io::Result<(Vec<Act>, Vec<Act>)> {
        let bytes = file::read(&self.file())?;
        let mut acts = Acts::default();
        acts.take(&bytes);
        let lines: Vec<(&[u8], Envelope)> =
            bytes.split(|b| *b == b'\n').filter_map(|line| Some((line, Envelope::of(line)?))).collect();
        let first_of = |line: &Envelope| {
            let id = line.act.as_deref().filter(|_| line.event == "act")?;
            is_erased(line, acts.get(id)).then(|| id.to_string())
        };
        let erased: HashSet<String> = lines.iter().filter_map(|(_, line)| first_of(line)).collect();
        let (gone, left): (Vec<Act>, Vec<Act>) = acts.all().iter().cloned().partition(|act| erased.contains(&act.id));
        // an act that goes on ends now at the soonest
        let due = left.iter().filter_map(expires).min().unwrap_or(now.kept_until()).min(now.kept_until());
        let mut content = first_line(now, due)?.into_bytes();
        for (text, line) in &lines {
            if line.event != "record" && !line.act.as_ref().is_some_and(|act| erased.contains(act)) {
                content.extend_from_slice(text);
                content.push(b'\n');
            }
        }
        file::replace(&self.file(), &content)?;
        Ok((gone, left))
    }
}

/// when an act is erased; `None` while it goes on
fn expires(act: &Act) -> Option<Time> {
    act.ended.map(|ended| ended.at.kept_until())
}

fn first_line(now: Time, due: Time) -> io::Result<String> {
    Line::new(now, Event::Record { id: format!("{:016x}", chance()), due }).written()
}

/// 64 bits by chance: the keys std's maps are made with come from the system
fn chance() -> u64 {
    RandomState::new().hash_one(Time::now())
}

/// a text of the agent's own, in a line and no longer than is kept
fn cut(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most {
        return line;
    }
    line.chars().take(most - 1).chain(['…']).collect()
}

fn whole(what: &'static str, text: &str, most: usize) -> Result<(), NotKept> {
    if text.chars().count() > most { Err(NotKept::TooLong { what, most }) } else { Ok(()) }
}

#[cfg(test)]
mod tests;
