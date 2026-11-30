//! A scenario's `then` (SPEC.md §7): how a step that leaves a variable to chance comes out on a binding's walks, by
//! the effect whose `havoc` leaves it there. Each effect takes one of two forms: a list, read in order, one entry each
//! time a walked transition applies the effect, after which the variables are left to chance again; or one entry, a map
//! in place of the list, that holds every time the effect is applied, however often. An entry gives one of its values to
//! some of the variables the effect's `havoc` lists.

use crate::graph::Flow;
use crate::js::{self, Object, Value};
use crate::model::Scalar;

/// The entry of a scenario's `then` for the time a walk applies `effect` after it has applied it `before` times: the
/// list's next entry, none once the list has run out, or the one entry that holds every time. None where `then` names
/// no such effect, or gives it neither form.
pub fn then_entry<'a>(then: Option<&'a Value>, effect: &str, before: usize) -> Option<&'a Object> {
    match then?.get(effect)? {
        Value::Array(items) => items.get(before).and_then(Value::as_object),
        Value::Object(entry) => Some(entry),
        _ => None,
    }
}

/// Every entry a scenario's `then` gives an effect, in order: the list's, or the one that holds every time.
pub fn then_entries<'a>(then: Option<&'a Value>, effect: &str) -> Vec<&'a Object> {
    match then.and_then(|t| t.get(effect)) {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_object).collect(),
        Some(Value::Object(entry)) => vec![entry],
        _ => Vec::new(),
    }
}

/// what a scenario's `then` says that its flow does not have: where in the scenario's `then` (its effect, the entry's
/// place in a list, the variable), and the words that say it
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThenProblem {
    pub path: Vec<String>,
    pub message: String,
}

/// What a scenario's `then` names that its flow does not have, in its order: an effect that is not one of the flow's, a
/// variable the effect's `havoc` does not list, a value that is not one of the variable's. A `then` that is not a map,
/// an effect given neither a list nor an entry, and an entry that is not a map are its schema's to say, and passed over.
pub fn then_problems(flow: Flow<'_>, then: &Value) -> Vec<ThenProblem> {
    let mut out = Vec::new();
    let Value::Object(by_effect) = then else { return out };
    let id = flow.id_text();
    for (effect, form) in by_effect.iter() {
        let Some(e) = flow.effect(effect) else {
            out.push(ThenProblem {
                path: vec![effect.to_string()],
                message: format!("then names {effect}, which is not an effect of {id}"),
            });
            continue;
        };
        let havoc = e.havoc();
        let mut entry = |at: Vec<String>, said: String, values: &Object| {
            for (v, value) in values.iter() {
                let mut path = at.clone();
                path.push(v.to_string());
                if !havoc.contains(&v.as_str()) {
                    let listed = if havoc.is_empty() { "none".to_string() } else { havoc.join(", ") };
                    out.push(ThenProblem {
                        path,
                        message: format!(
                            "{said} gives {v} a value, and {v} is not a variable {effect}'s havoc lists ({listed}): then says how what a step leaves to chance comes out"
                        ),
                    });
                    continue;
                }
                let allowed = flow.context_var(v).map(|c| c.values()).unwrap_or_default();
                if !allowed.iter().any(|x| Scalar::of(value).same_value_zero(x)) {
                    let listed: Vec<String> = allowed.iter().map(|x| js::to_js_string(x)).collect();
                    out.push(ThenProblem {
                        path,
                        message: format!(
                            "{said} gives {v} {}, which is not one of its values ({})",
                            js::to_js_string(value),
                            listed.join(", ")
                        ),
                    });
                }
            }
        };
        match form {
            Value::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    if let Value::Object(values) = item {
                        let said = format!("then.{effect}'s entry {}", i + 1);
                        entry(vec![effect.to_string(), i.to_string()], said, values);
                    }
                }
            }
            Value::Object(values) => {
                let said = format!("then.{effect}, which holds each time {effect} is applied,");
                entry(vec![effect.to_string()], said, values);
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yaml::read_yaml;

    const FLOW: &str = "schema: delurio-graph/0
kind: flow
id: source.pick
context:
  movingOff: { values: [false, true], initial: false }
  saved: { values: [false, true], initial: false }
  kept: { values: [a, b], initial: any }
effects:
  dialogOpens: { havoc: [movingOff, saved] }
  closes: { set: { movingOff: false } }
initial: page
states:
  page: { on: { OPEN: { target: page, effect: [dialogOpens] } } }
";

    fn flow() -> Value {
        read_yaml(FLOW).expect("the flow reads")
    }

    fn then(text: &str) -> Value {
        read_yaml(text).expect("then reads")
    }

    #[test]
    fn a_list_is_read_in_order_and_an_entry_holds_every_time() {
        let list = then("{ dialogOpens: [ { movingOff: false }, { movingOff: true, saved: true } ] }");
        let at = |t: &Value, n: usize| {
            then_entry(Some(t), "dialogOpens", n).map(|o| js::stringify(&Value::Object(o.clone())))
        };
        assert_eq!(at(&list, 0).as_deref(), Some(r#"{"movingOff":false}"#));
        assert_eq!(at(&list, 1).as_deref(), Some(r#"{"movingOff":true,"saved":true}"#));
        assert_eq!(at(&list, 2), None);
        let every = then("{ dialogOpens: { movingOff: false, saved: false } }");
        for n in [0, 1, 7] {
            assert_eq!(at(&every, n).as_deref(), Some(r#"{"movingOff":false,"saved":false}"#));
        }
        assert_eq!(then_entry(Some(&every), "closes", 0), None);
        assert_eq!(then_entry(None, "dialogOpens", 0), None);
        assert_eq!(then_entries(Some(&list), "dialogOpens").len(), 2);
        assert_eq!(then_entries(Some(&every), "dialogOpens").len(), 1);
    }

    #[test]
    fn what_the_flow_does_not_have_is_said_where_it_is() {
        let f = flow();
        let problems = |t: &str| -> Vec<(String, String)> {
            then_problems(Flow(&f), &then(t)).into_iter().map(|p| (p.path.join("/"), p.message)).collect()
        };
        assert_eq!(problems("{ dialogOpens: { movingOff: false, saved: false } }"), Vec::new());
        assert_eq!(problems("{ dialogOpens: [ { movingOff: true } ] }"), Vec::new());
        assert_eq!(
            problems("{ opens: { movingOff: false }, dialogOpens: { kept: a, saved: maybe } }"),
            [
                ("opens".to_string(), "then names opens, which is not an effect of source.pick".to_string()),
                (
                    "dialogOpens/kept".to_string(),
                    "then.dialogOpens, which holds each time dialogOpens is applied, gives kept a value, and kept is not a variable dialogOpens's havoc lists (movingOff, saved): then says how what a step leaves to chance comes out".to_string()
                ),
                (
                    "dialogOpens/saved".to_string(),
                    "then.dialogOpens, which holds each time dialogOpens is applied, gives saved maybe, which is not one of its values (false, true)".to_string()
                ),
            ]
        );
        assert_eq!(
            problems("{ closes: [ { movingOff: false } ] }"),
            [(
                "closes/0/movingOff".to_string(),
                "then.closes's entry 1 gives movingOff a value, and movingOff is not a variable closes's havoc lists (none): then says how what a step leaves to chance comes out".to_string()
            )]
        );
        // its shape is the schema's to say
        assert_eq!(problems("[1]"), Vec::new());
        assert_eq!(problems("{ dialogOpens: 3 }"), Vec::new());
    }
}
