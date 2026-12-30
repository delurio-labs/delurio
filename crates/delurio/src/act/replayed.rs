//! `delurio replay` keeps its own act where an agent runs it (D:recordAct): a test, with the steps the scenarios walked,
//! each held to its state in the graph, and what the replay found there as its own judgement. A person's replay, or a
//! CI's, is no agent's work and is kept nowhere.

use std::cell::OnceCell;
use std::path::Path;

use delurio_core::cite::{Space, spelled};
use delurio_record::{Found, How, Kind, Link, NewAct, Record, Touch, session};
use delurio_replay::{Keeps, Step};

use super::{Asked, Refused, Stop, record, say, who, worktree};
use crate::steps::{Worktree, walked};

/// the act of the replay that runs, once an engine walks
struct Begun {
    record: Record,
    act: String,
    session: String,
    tree: Worktree,
}

#[derive(Default)]
pub(crate) struct TestActs(OnceCell<Begun>);

fn begun(root: &Path, flows: &[&str]) -> Result<Begun, Stop> {
    let asked = Asked::default();
    let who = who(&asked)?;
    let (checkout, tree) = worktree(&asked, root)?;
    // which steps is not known before they are walked
    let unknown = |flow: &&str| Touch { flow: flow.to_string(), step: None, how: How::Affected };
    let touches = flows.iter().map(unknown).collect();
    let (record, session) = (record()?, who.session.clone());
    let new = NewAct { who, kind: Kind::Tests, checkout, places: Vec::new(), touches, citations: Vec::new() };
    let act = record.act(new)?.id;
    Ok(Begun { record, act, session, tree })
}

fn not_kept(why: &str) {
    say(&format!("delurio replay: what it walked is not kept as the agent's act: {why}"));
}

impl Keeps for TestActs {
    fn begins(&self, root: &Path, flows: &[&str]) {
        if session(None).is_none() {
            return;
        }
        match begun(root, flows) {
            Ok(begun) => drop(self.0.set(begun)),
            Err(Stop::Usage(why) | Stop::Cannot(why) | Stop::Refused(Refused { said: why, .. })) => not_kept(&why),
        }
    }

    fn walked(&self, flow: &str, steps: &[Step]) {
        let Some(begun) = self.0.get().filter(|_| !steps.is_empty()) else { return };
        let mut found = Vec::new();
        for (state, agrees) in steps.iter().filter_map(|s| Some((&s.state, s.agrees?))) {
            let clause = spelled(Space::Flow, Some(flow), Some(&format!("states/{state}")));
            // a state that this checkout does not have is told as a step, and rests on nothing here
            if let Ok((evidence, _)) = begun.tree.evidence(&clause, Link::TestedAgainst) {
                found.push((evidence, if agrees { Found::Agrees } else { Found::Differs }));
            }
        }
        let touches = walked(flow, steps.iter().map(|s| s.state.as_str()));
        if let Err(why) = begun.record.tested(&begun.act, &begun.session, touches, found) {
            not_kept(&why.to_string());
        }
    }

    fn ends(&self) {
        if let Some(begun) = self.0.get()
            && let Err(why) = begun.record.end(&begun.act, &begun.session)
        {
            not_kept(&why.to_string());
        }
    }
}
