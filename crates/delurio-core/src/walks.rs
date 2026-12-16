//! A scenario's `walks` (SPEC.md §7): on a flow replayed over HTTP, the walks a scenario sends, each the events it sends
//! in order from its start. Each event is one that a state of the flow takes and that the binding's `events` bind, and a
//! value a request of the walk uses that the binding keeps somewhere (`keep`) is kept by a step of the walk before it,
//! or given by a var. The same holds of a scenario's setup, in its order, whether or not it lists its walks.

use std::collections::BTreeSet;

use crate::graph::Flow;
use crate::js::{Object, Value};

/// what a scenario's `walks` or `setup` says that its flow or its binding does not have: where in the scenario (its
/// `walks`, the walk, the event; or its `setup` and the step), and the words that say it
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkProblem {
    pub path: Vec<String>,
    pub message: String,
}

/// A binding as the walks read it: the file itself first, then each binding it extends, nearest first. `complete` is
/// false where a binding it extends could not be read: what that one binds and gives is then not known, and nothing
/// that it could give is reported missing.
pub struct Chain<'a> {
    pub docs: Vec<&'a Value>,
    pub complete: bool,
}

impl<'a> Chain<'a> {
    // the map `key` of every binding of the chain, the nearest first: a name the nearest gives is its own
    fn maps(&self, key: &str) -> Vec<&'a Object> {
        self.docs.iter().filter_map(|d| d.get(key).and_then(Value::as_object)).collect()
    }
    fn names(&self, key: &str) -> BTreeSet<String> {
        self.maps(key).into_iter().flat_map(|m| m.keys().cloned()).collect()
    }
    fn event(&self, event: &str) -> Option<&'a Vec<Value>> {
        self.maps("events").into_iter().find_map(|m| m.get(event)).and_then(Value::as_array)
    }
}

/// The names of the `{placeholders}` in every text of `v`, each up to its first dot: `{pkce.challenge}` is `pkce`.
fn placeholders(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::String(s) => {
            let mut rest = s.as_str();
            while let Some(open) = rest.find('{') {
                let after = &rest[open + 1..];
                let Some(close) = after.find(['{', '}']) else { break };
                if after.as_bytes()[close] == b'}' {
                    let inner = &after[..close];
                    let name = inner.split('.').next().unwrap_or(inner);
                    if !name.is_empty() {
                        out.insert(name.to_string());
                    }
                }
                rest = &after[close..];
            }
        }
        Value::Array(items) => items.iter().for_each(|x| placeholders(x, out)),
        Value::Object(o) => o.values().for_each(|x| placeholders(x, out)),
        _ => {}
    }
}

/// The names an action keeps (`keep`, beside its `request` or its `run`).
fn kept_by(action: &Value) -> Vec<String> {
    action.get("keep").and_then(Value::as_object).map(|k| k.keys().cloned().collect()).unwrap_or_default()
}

/// The request an event's action sends on a walk of a scenario whose `request` is `over`: `query`, `form`, `headers` and
/// `json` merged key by key, any other key in the event's place, a key set to null left out (SPEC.md §7).
pub fn merged_request(request: &Value, over: Option<&Value>) -> Value {
    let (Value::Object(base), Some(Value::Object(over))) = (request, over) else { return request.clone() };
    let mut out = base.clone();
    for (k, v) in over.iter() {
        let by_key = matches!(k.as_str(), "query" | "form" | "headers" | "json");
        match (by_key, out.get(k), v) {
            (true, Some(Value::Object(old)), Value::Object(new)) => {
                let mut m = old.clone();
                for (kk, vv) in new.iter() {
                    if vv.is_null() {
                        m.remove(kk);
                    } else {
                        m.insert(kk.clone(), vv.clone());
                    }
                }
                out.insert(k.clone(), Value::Object(m));
            }
            (_, _, Value::Null) => {
                out.remove(k);
            }
            _ => out.insert(k.clone(), v.clone()),
        }
    }
    Value::Object(out)
}

/// The names an action uses: those of its request (merged with the scenario's `request` where `over` is given), of its
/// command and of its `repeat`; not those of its `keep`, which names where a value is read.
fn used_by(action: &Value, over: Option<&Value>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let Some(o) = action.as_object() else { return out };
    for (k, v) in o.iter() {
        match k.as_str() {
            "keep" => {}
            "request" => placeholders(&merged_request(v, over), &mut out),
            _ => placeholders(v, &mut out),
        }
    }
    out
}

/// What a scenario's `walks` and `setup` say that the flow or the binding does not have, in their order.
pub fn walk_problems(flow: Flow<'_>, chain: &Chain<'_>, scenario: &Value) -> Vec<WalkProblem> {
    let mut out = Vec::new();
    let id = flow.id_text();
    // every value the binding keeps somewhere, by name: of the events, the states' before, the effects, the signIn and
    // the scenarios' setups and teardowns
    let mut kept_somewhere = BTreeSet::new();
    let mut collect = |list: Option<&Value>| {
        for a in list.and_then(Value::as_array).into_iter().flatten() {
            kept_somewhere.extend(kept_by(a));
        }
    };
    for doc in &chain.docs {
        for key in ["events", "effects"] {
            for list in doc.get(key).and_then(Value::as_object).into_iter().flat_map(|m| m.values()) {
                collect(Some(list));
            }
        }
        for st in doc.get("states").and_then(Value::as_object).into_iter().flat_map(|m| m.values()) {
            collect(st.get("before"));
        }
        collect(doc.get("signIn"));
        for sc in doc.get("scenarios").and_then(Value::as_object).into_iter().flat_map(|m| m.values()) {
            collect(sc.get("setup"));
            collect(sc.get("teardown"));
        }
    }
    // the vars that give a value: the scenario's, and every binding's of the chain
    let mut given = chain.names("vars");
    if let Some(v) = scenario.get("vars").and_then(Value::as_object) {
        given.extend(v.keys().cloned());
    }
    // a name kept somewhere, used where no step before has kept it and no var gives it; nothing of that is known where a
    // binding the chain extends was not read, as it may give the var
    let unkept = |uses: &BTreeSet<String>, have: &BTreeSet<String>| -> Vec<String> {
        if !chain.complete {
            return Vec::new();
        }
        uses.iter()
            .filter(|n| kept_somewhere.contains(*n) && !have.contains(*n) && !given.contains(*n))
            .cloned()
            .collect()
    };
    let braces = |names: &[String]| names.iter().map(|n| format!("{{{n}}}")).collect::<Vec<_>>().join(", ");

    let mut have = BTreeSet::new();
    for (k, step) in scenario.get("setup").and_then(Value::as_array).into_iter().flatten().enumerate() {
        let missing = unkept(&used_by(step, None), &have);
        if !missing.is_empty() {
            out.push(WalkProblem {
                path: vec!["setup".to_string(), k.to_string()],
                message: format!(
                    "step {} of its setup uses {} before a step of the setup keeps it, and no var gives it",
                    k + 1,
                    braces(&missing)
                ),
            });
        }
        have.extend(kept_by(step));
    }

    let Some(walks) = scenario.get("walks").and_then(Value::as_array) else { return out };
    let takes: BTreeSet<&str> = flow.states().flat_map(|(_, st)| st.on().into_iter().map(|(e, _)| e)).collect();
    let over = scenario.get("request");
    for (i, walk) in walks.iter().enumerate() {
        let mut have = have.clone();
        for (j, event) in walk.as_array().into_iter().flatten().enumerate() {
            let Some(event) = event.as_str() else { continue };
            let path = vec!["walks".to_string(), i.to_string(), j.to_string()];
            if !takes.contains(event) {
                out.push(WalkProblem {
                    path,
                    message: format!("walk {} sends {event}, which no state of {id} takes", i + 1),
                });
                break;
            }
            let Some(actions) = chain.event(event) else {
                if chain.complete {
                    out.push(WalkProblem {
                        path,
                        message: format!("walk {} sends {event}, which the binding's events do not bind", i + 1),
                    });
                }
                break;
            };
            for a in actions {
                let missing = unkept(&used_by(a, over), &have);
                if !missing.is_empty() {
                    out.push(WalkProblem {
                        path: path.clone(),
                        message: format!(
                            "walk {} sends {event}, whose request uses {} before a step of the walk keeps it; give it in \
                             the scenario's vars, or send the step that keeps it first",
                            i + 1,
                            braces(&missing)
                        ),
                    });
                }
                have.extend(kept_by(a));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::js::Value;

    fn yaml(s: &str) -> Value {
        crate::yaml::read_yaml(s).unwrap()
    }

    #[test]
    fn a_scenario_s_request_is_merged_key_by_key_and_null_leaves_a_key_out() {
        let req = yaml("{ method: POST, url: /a, form: { a: '{x}', b: '{y}' }, headers: { Cookie: c } }");
        let over = yaml("{ form: { b: z }, headers: { Cookie: null }, url: /b }");
        let got = merged_request(&req, Some(&over));
        assert_eq!(got, yaml("{ method: POST, url: /b, form: { a: '{x}', b: z }, headers: {} }"));
        let mut names = BTreeSet::new();
        placeholders(&got, &mut names);
        assert_eq!(names.into_iter().collect::<Vec<_>>(), ["x"]);
    }

    #[test]
    fn placeholders_are_named_up_to_their_first_dot() {
        let mut names = BTreeSet::new();
        placeholders(&yaml("['{pkce.challenge} and {a}', { b: 'x{c}{d.e}' }, '{}', '{{f}']"), &mut names);
        assert_eq!(names.into_iter().collect::<Vec<_>>(), ["a", "c", "d", "f", "pkce"]);
    }
}
