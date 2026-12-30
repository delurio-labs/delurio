//! What a replay walked, for who keeps it: delurio's own record of what agents did is the command line's to write.

use std::path::Path;

use serde_json::Value;

use crate::home::FlowResult;

/// Is told of a replay as it goes.
pub trait Keeps {
    /// An engine walks these flows of the checkout at `root`.
    fn begins(&self, root: &Path, flows: &[&str]);
    /// One binding of a flow was walked.
    fn walked(&self, flow: &str, steps: &[Step]);
    /// The replay is over, however it ended.
    fn ends(&self);
}

/// A state that a walk came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub state: String,
    /// whether the app was as the graph says there, in every walk; None where nothing was compared
    pub agrees: Option<bool>,
}

/// The states that a binding's walks came to, in their order, from the engine's report (`delurio-replay/0`); none where
/// it has none that can be read. A state that a walk did not reach, or that the binding could not drive, is left out.
pub(crate) fn steps_of(result: &FlowResult) -> Vec<Step> {
    let report = result.reports.get("replay.json").and_then(|text| serde_json::from_str::<Value>(text).ok());
    let walks = report.as_ref().and_then(|r| r["walks"].as_array()).into_iter().flatten();
    let mut out: Vec<Step> = Vec::new();
    for step in walks.filter_map(|w| w["steps"].as_array()).flatten() {
        let agrees = match step["status"].as_str() {
            Some("pass") => Some(true),
            Some("mismatch" | "not found") => Some(false),
            Some("passes through") => None,
            _ => continue,
        };
        let Some(state) = step["state"].as_str() else { continue };
        match out.iter_mut().find(|s| s.state == state) {
            Some(seen) if seen.agrees == Some(false) => {}
            Some(seen) => seen.agrees = agrees.or(seen.agrees),
            None => out.push(Step { state: state.to_string(), agrees }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_state_is_as_its_worst_walk_found_it() {
        let of = |steps: &[(&str, &str)]| json!({ "steps": steps.iter().map(|(state, status)| json!({ "state": state, "status": status })).collect::<Vec<_>>() });
        let walks = [
            of(&[("cart", "pass"), ("paying", "passes through"), ("done", "pass")]),
            of(&[("cart", "mismatch"), ("done", "not reached"), ("left", "not reached")]),
            of(&[("cart", "pass"), ("help", "not bound")]),
        ];
        let result = |report: &str| -> FlowResult {
            let reports = json!({ "replay.json": report });
            serde_json::from_value(json!({ "binding": "b", "outcome": "mismatch", "reports": reports })).unwrap()
        };
        let step = |state: &str, agrees| Step { state: state.into(), agrees };
        assert_eq!(
            steps_of(&result(&json!({ "walks": walks }).to_string())),
            [step("cart", Some(false)), step("paying", None), step("done", Some(true))]
        );
        assert_eq!(steps_of(&result("{")), []);
    }
}
