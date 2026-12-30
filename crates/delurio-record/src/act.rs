//! What an act is made of, as the domain has it (D:AgentAct, D:ActEvidence), and as its lines hold it.

use serde::{Deserialize, Serialize};

use crate::program::Program;
use crate::repository::Checkout;
use crate::time::Time;

/// What an agent did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// It edited a graph.
    EditsGraph,
    /// It changed code; mending a defect is this too.
    ChangesCode,
    /// It compared the repository with the graphs.
    Reviews,
    /// It replayed the app.
    Tests,
}

/// Who acted, for whom and why: only what the machine was told, and proof of nothing (D:on-behalf-is-declared).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Who {
    /// The agent program, by the name it gives itself.
    pub agent: String,
    /// The session the act was done in.
    pub session: String,
    /// The session that started this one, for a subagent given an id of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_session: Option<String>,
    /// The person it works for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_behalf_of: Option<String>,
    /// What it was asked to do, in a line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
    /// Why, in the agent's words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// The agent program's process, by which delurio finds that it is gone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<Program>,
}

/// One connected piece of a change: the act's end in the repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    /// From the worktree's folder.
    pub path: String,
    /// Its first line, from 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_line: Option<u32>,
    /// Its last line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_line: Option<u32>,
    /// The function, the table or the graph's part it is in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// How an act's step is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum How {
    /// The changed lines of a graph are in it, or in what it uses.
    EditedLines,
    /// The changed piece cites it, or what it uses.
    Citation,
    /// The clause the agent gave leads to it.
    Evidence,
    /// A review compared a clause that leads to it.
    Comparison,
    /// A scenario walked it.
    Scenario,
    /// `delurio affected` names the graph, and the step is unknown.
    Affected,
}

/// A step an act is about: its end in the graphs. A step nobody told is unknown, and never a likely one
/// (D:act-step-never-invented). `step` is always `None` when `how` is [`How::Affected`], and may be when it is
/// [`How::Citation`] or [`How::Comparison`]: the part leads to no step, or is the whole flow, and tells only that.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Touch {
    /// The flow's id.
    pub flow: String,
    /// The state.
    pub step: Option<String>,
    /// How that is known.
    pub how: How,
}

/// A part of a graph, named as a citation names it (SPEC.md §16) and never by a line.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Clause {
    /// The id of its flow, domain or navigation graph.
    pub graph: String,
    /// Its kind, in the words of `delurio cite --json`.
    pub kind: String,
    /// Its name.
    pub name: String,
}

/// What a person said, as they said it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word {
    /// Their words, never a paraphrase.
    pub text: String,
    /// Who said it.
    pub by: String,
    /// When.
    pub at: Time,
    /// Where it can be read again.
    #[serde(rename = "where", skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
}

/// What an act rests on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Rests {
    /// A graph's clause, with its text's digest (SPEC.md §16) as the act met it.
    Clause {
        /// Which.
        clause: Clause,
        /// Its digest.
        clause_digest: String,
        /// The commit that text is in; `None` when it was not committed yet.
        #[serde(skip_serializing_if = "Option::is_none")]
        graph_commit: Option<String>,
    },
    /// A person's word.
    Word {
        /// It.
        word: Word,
    },
    /// The app as it is.
    App {
        /// What it does today, and the replay or the file that shows it.
        app: String,
    },
}

/// How an act is tied to what it rests on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Link {
    /// It was done on it.
    TookFrom,
    /// It compared the repository with it.
    ComparedWith,
    /// It tested the app against it.
    TestedAgainst,
}

/// Who named the evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GivenBy {
    /// The agent.
    Agent,
    /// Nobody: delurio read it from a citation in the changed piece.
    Citation,
}

/// Whether the repository does what a clause says. While nobody told, there is no [`Judgement`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Found {
    /// It does.
    Agrees,
    /// It does not.
    Differs,
    /// The graph says nothing of it.
    GraphSilent,
}

/// Who told it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Judge {
    /// `delurio check`.
    Check,
    /// `delurio replay`.
    Replay,
    /// An agent's comparison.
    Agent,
}

/// What a check, a replay or an agent found of a piece of evidence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Judgement {
    /// What it found.
    pub result: Found,
    /// Who found it.
    pub judged_by: Judge,
    /// The session it was found in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub judged_in_session: Option<String>,
    /// When.
    #[serde(skip)]
    pub at: Time,
}

/// Evidence as it is given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewEvidence {
    /// What the act rests on.
    pub rests: Rests,
    /// How.
    pub link: Link,
}

/// What an act rests on, as the record has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    /// Its id, which starts with its act's.
    pub id: String,
    /// What the act rests on.
    #[serde(flatten)]
    pub rests: Rests,
    /// How.
    pub link: Link,
    /// Who named it.
    pub given_by: GivenBy,
    /// Its session's reading of the same text before the act ([`crate::Reading::id`]); `None` when none is known, and
    /// then it was given and not read before (D:read-before-only-when-kept).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_id: Option<String>,
    /// When it was given.
    #[serde(skip)]
    pub given_at: Time,
    /// What was found of it last.
    #[serde(skip)]
    pub judgement: Option<Judgement>,
}

/// An act as it is told to the record.
#[derive(Clone, Debug)]
pub struct NewAct {
    /// Who, for whom and why.
    pub who: Who,
    /// What was done.
    pub kind: Kind,
    /// The worktree it was done in.
    pub checkout: Checkout,
    /// Where in it; none for a test of the running app.
    pub places: Vec<Place>,
    /// The steps the work itself led to, or the graphs alone.
    pub touches: Vec<Touch>,
    /// The clauses the changed piece of code cites.
    pub citations: Vec<NewEvidence>,
}

/// Who ended an act.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EndedBy {
    /// Its own session.
    Session,
    /// delurio, which found the session over: the act's work ended earlier, and nobody knows when.
    Delurio,
}

/// That an act is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    /// When it was told or found.
    pub at: Time,
    /// Who told it.
    pub by: EndedBy,
}

/// One thing an agent did, as its lines so far tell it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Act {
    /// Its id.
    #[serde(rename = "act")]
    pub id: String,
    /// Who, for whom and why.
    #[serde(flatten)]
    pub who: Who,
    /// What was done.
    pub kind: Kind,
    /// The worktree it was done in.
    #[serde(flatten)]
    pub checkout: Checkout,
    /// Where in it.
    pub places: Vec<Place>,
    /// The steps it is about; empty when not even a graph is known.
    pub touches: Vec<Touch>,
    /// What it rests on; empty for an act without evidence.
    pub evidence: Vec<Evidence>,
    /// When it began.
    #[serde(skip)]
    pub started_at: Time,
    /// Its end; `None` while it goes on.
    #[serde(skip)]
    pub ended: Option<Ended>,
}

impl Act {
    /// Whether a step is known, and not only a graph.
    #[must_use]
    pub fn step_is_known(&self) -> bool {
        self.touches.iter().any(|t| t.step.is_some())
    }

    /// Adds steps told later. A flow's unknown step gives way to a known one; a step the act has stays
    /// (D:acts-only-added-to).
    pub(crate) fn add(&mut self, touches: Vec<Touch>) {
        for touch in touches {
            if touch.step.is_some() {
                self.touches.retain(|t| t.flow != touch.flow || t.step.is_some());
            }
            let has = |t: &Touch| t.flow == touch.flow && (t.step == touch.step || touch.step.is_none());
            if !self.touches.iter().any(has) {
                self.touches.push(touch);
            }
        }
    }
}
