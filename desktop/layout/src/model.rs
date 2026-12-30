use lsp_types::Location;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The version of the model this app draws. A server says its own as it starts, and in each answer.
pub const MODEL_VERSION: u32 = 1;

/// A flow as a server answers `delurio/model`. What a later server adds to it is not read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flow {
    /// Its `id`.
    pub id: Option<String>,
    /// Its `title`.
    pub title: Option<String>,
    /// The state it begins in, as it is written: it may name none.
    pub initial: Option<String>,
    /// In the order flow.yaml gives them.
    pub states: Vec<State>,
    /// Each state's, in the order of its `on` and then its `always`.
    pub transitions: Vec<Transition>,
    /// The state at the caret.
    pub at: Option<String>,
}

/// One of its states.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// Its key.
    pub id: String,
    /// Its `title`, else its id in words.
    pub title: String,
    /// Who does it; nobody when it runs by itself.
    pub by: Option<String>,
    /// What happens in it.
    pub description: Option<String>,
    /// The flow ends here.
    pub ends: bool,
    /// It is what the flow is for.
    pub goal: bool,
    /// What it invokes: `action <name>` or `flow <id>`.
    pub invokes: Option<String>,
    /// Its key in flow.yaml.
    pub place: Option<Location>,
}

/// One way from a state to another. An event with several alternatives has one for each.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transition {
    /// The state it leaves.
    pub from: String,
    /// None for one of `always`.
    pub event: Option<String>,
    /// The state it goes to, as it is written: it may name none.
    pub target: Option<String>,
    /// When it is taken.
    pub guard: Option<String>,
    /// What it does.
    pub effects: Vec<String>,
    /// What happens, in words.
    pub say: Option<String>,
    /// Its event's key; for one of `always`, the state's.
    pub place: Option<Location>,
}

/// Why an answer is not drawn.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum NotRead {
    /// The server speaks another version of the model than this app draws.
    #[error("the server gives version {0} of the model, and this app draws version {MODEL_VERSION}")]
    OtherVersion(u64),
    /// It is no answer to `delurio/model`.
    #[error("the server's answer is not a flow's model")]
    NoModel(#[from] serde_json::Error),
}

impl Flow {
    /// Reads a server's answer to `delurio/model`.
    ///
    /// # Errors
    ///
    /// When the answer is of another version of the model, or is none.
    pub fn read(answer: Value) -> Result<Self, NotRead> {
        match answer.get("version").and_then(Value::as_u64) {
            Some(version) if version != u64::from(MODEL_VERSION) => Err(NotRead::OtherVersion(version)),
            _ => Ok(serde_json::from_value(answer)?),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_answer_is_read_with_its_places_and_what_is_new_in_it_is_passed_over() {
        let range = json!({ "start": { "line": 9, "character": 2 }, "end": { "line": 9, "character": 6 } });
        let place = json!({ "uri": "file:///shop/flow.yaml", "range": range });
        let mut answer = json!({
            "version": 1, "id": "shop.pay", "title": null, "file": "/shop/flow.yaml", "initial": "cart", "at": "cart",
            "states": [{ "id": "cart", "title": "Sepet", "by": "human", "description": null, "ends": false,
                "goal": false, "invokes": null, "place": place, "colour": "new" }],
            "transitions": [{ "from": "cart", "event": "PAY", "target": "paid", "guard": null, "effects": ["pay"],
                "say": null, "place": null }],
        });
        let flow = Flow::read(answer.clone()).expect("it is a model");
        assert_eq!((flow.states[0].title.as_str(), flow.at.as_deref()), ("Sepet", Some("cart")));
        assert_eq!(flow.states[0].place.as_ref().map(|place| place.range.start.line), Some(9));

        answer["version"] = json!(2);
        assert!(matches!(Flow::read(answer), Err(NotRead::OtherVersion(2))));
        assert!(matches!(Flow::read(json!(null)), Err(NotRead::NoModel(_))));
    }
}
