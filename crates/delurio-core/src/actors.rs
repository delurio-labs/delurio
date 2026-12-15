//! Who takes a step (SPEC.md §2, §5, Actors): a state's or a transition's `by` names one of the four kinds (`human`,
//! `ai`, `agent`, `ci`) or an actor of the domain its flow names, and a step by an actor calls only the actions that a
//! policy for the actor lists in `do`. A domain gives its actors under `actors`, each with its `kind` (one of the four,
//! or `system`: another program) and a `title`; the page draws a step by an actor in its kind, with its title. A name
//! that is neither a kind nor an actor is `actor-unknown`, and a step by an actor that calls an action with a route or a
//! server function no policy for it lists is `actor-not-allowed`, both errors that fail --strict (decided on 15 Dec
//! 2026, d-1215-36).

use indexmap::IndexMap;
use serde::Serialize;

use crate::changes::Domain;
use crate::graph::{Graph, Transition, alternatives};
use crate::js::{self, Value};

/// the four kinds a `by` gives without a domain, and the word the page says each in
pub const KINDS: [&str; 4] = ["human", "ai", "agent", "ci"];

/// an actor of a domain, as `actors.<name>` gives it
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Actor {
    pub name: String,
    /// one of the four kinds, or `system`; an actor whose kind is none of these is drawn as a `system`
    pub kind: String,
    /// the actor in words; its name where it gives none
    pub title: String,
}

/// the actors a flow's domain gives, by name, in the order it gives them
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Actors(pub IndexMap<String, Actor>);

impl Actors {
    /// `domain.actors`, when it is a map; none for no domain
    pub fn of(domain: Option<&Domain>) -> Actors {
        Actors::of_object(domain.map(|d| &d.0))
    }
    /// the actors of a domain's document as a value (the revision diff's sides)
    pub fn of_doc(doc: Option<&Value>) -> Actors {
        Actors::of_object(doc.and_then(Value::as_object))
    }
    fn of_object(doc: Option<&crate::js::Object>) -> Actors {
        let Some(map) = doc.and_then(|d| d.get("actors")).and_then(Value::as_object) else {
            return Actors::default();
        };
        Actors(
            map.iter()
                .map(|(name, a)| {
                    let kind = a.get_str("kind").filter(|k| KINDS.contains(k) || *k == "system").unwrap_or("system");
                    let title = a.get_str("title").unwrap_or(name);
                    (name.clone(), Actor { name: name.clone(), kind: kind.to_string(), title: title.to_string() })
                })
                .collect(),
        )
    }
    pub fn get(&self, name: &str) -> Option<&Actor> {
        self.0.get(name)
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// the actor's title for a `by` that names one
    pub fn title(&self, by: &str) -> Option<&str> {
        self.get(by).map(|a| a.title.as_str())
    }
    /// the kind a step `by` this name is drawn in: the kind itself, or the actor's; None for a name that is neither
    pub fn kind_of<'a>(&'a self, by: &'a str) -> Option<&'a str> {
        if KINDS.contains(&by) { Some(by) } else { self.get(by).map(|a| a.kind.as_str()) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ActorRule {
    ActorUnknown,
    ActorNotAllowed,
}

impl ActorRule {
    pub fn as_str(&self) -> &'static str {
        match self {
            ActorRule::ActorUnknown => "actor-unknown",
            ActorRule::ActorNotAllowed => "actor-not-allowed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActorProblem {
    pub rule: ActorRule,
    pub path: Vec<String>, // where in flow.yaml: the `by`
    pub element: String,
    pub message: String,
}

/// one `by` of the flow: whose it is (a state, or a transition of it on an event), where it is, and its name
struct ByPlace<'a> {
    state: &'a str,
    /// the event of the transition that gives it, with the transition's index in a list; None for the state's own
    event: Option<(&'a str, Option<usize>)>,
    name: &'a str,
}

impl ByPlace<'_> {
    fn path(&self) -> Vec<String> {
        let mut p = vec!["states".to_string(), self.state.to_string()];
        if let Some((event, i)) = self.event {
            // an `always` rule is under `always`, by its index; an event's transition under `on`
            if event.is_empty() {
                p.push("always".into());
            } else {
                p.extend(["on".to_string(), event.to_string()]);
            }
            if let Some(i) = i {
                p.push(i.to_string());
            }
        }
        p.push("by".into());
        p
    }
    fn element(&self) -> String {
        self.path()[..self.path().len() - 1].join("/")
    }
    fn whose(&self) -> String {
        match self.event {
            None => format!("state {}", self.state),
            Some(("", _)) => format!("a rule of state {}'s always", self.state),
            Some((event, _)) => format!("{event} from {}", self.state),
        }
    }
}

/// `DONE` and the failures are the outcome of a call, which nobody sends (SPEC.md §2, Events)
fn is_outcome(event: &str) -> bool {
    event == "DONE" || event == "FAIL" || event.starts_with("FAIL.")
}

fn by_of(v: &Value) -> Option<&str> {
    v.get("by").and_then(Value::as_str)
}

/// every `by` the flow gives, the states' first and then their transitions', in the order flow.yaml gives them
fn bys(g: &Graph) -> Vec<ByPlace<'_>> {
    let mut out = Vec::new();
    for (state, st) in g.flow().states() {
        if let Some(name) = by_of(st.0) {
            out.push(ByPlace { state, event: None, name });
        }
        for (event, spec) in st.on() {
            let list = spec.is_array();
            for (i, t) in alternatives(spec).iter().enumerate() {
                if let Transition::Full(v) = t
                    && let Some(name) = by_of(v)
                {
                    out.push(ByPlace { state, event: Some((event, list.then_some(i))), name });
                }
            }
        }
        if let Some(rules) = st.0.get_array("always") {
            for (i, v) in rules.iter().enumerate() {
                if let Some(name) = by_of(v) {
                    out.push(ByPlace { state, event: Some(("", Some(i))), name });
                }
            }
        }
    }
    out
}

/// an action with a route or a server function: a request someone outside the service sends (SPEC.md §5)
fn is_called_from_outside(domain: &Domain, action: &str) -> bool {
    domain.action(action).is_some_and(|a| a.route().is_some() || a.server_fn().is_some())
}

fn allowed(domain: &Domain, actor: &str, action: &str) -> bool {
    domain.policies().iter().any(|p| {
        p.get_str("actor") == Some(actor)
            && p.get("do").and_then(Value::as_array).is_some_and(|d| d.iter().any(|a| a.as_str() == Some(action)))
    })
}

/// `domain_of` finds the flow's domain, as for `check_invokes`; it is looked up only when a `by` names no kind
pub fn check_actors(g: &Graph, domain_of: impl FnOnce() -> Option<Domain>) -> Vec<ActorProblem> {
    let places = bys(g);
    if places.iter().all(|p| KINDS.contains(&p.name)) {
        return Vec::new();
    }
    let named = g.flow.get("domain").map(js::to_js_string);
    let domain = if named.is_some() { domain_of() } else { None };
    let actors = Actors::of(domain.as_ref());
    let mut out = Vec::new();
    for p in &places {
        if actors.kind_of(p.name).is_some() {
            continue;
        }
        let tail = match (&named, &domain) {
            (None, _) => "and the flow names no domain whose actor it could be".to_string(),
            (Some(d), None) => format!(
                "and the flow names the domain {d}, which no domain beside it is (under the nearest folder called graphs)"
            ),
            (Some(d), Some(_)) => format!("nor an actor of the domain {d}"),
        };
        out.push(ActorProblem {
            rule: ActorRule::ActorUnknown,
            path: p.path(),
            element: p.element(),
            message: format!(
                "{} is by {}, which is neither human, ai, agent nor ci, {tail} (SPEC.md §2, §5)",
                p.whose(),
                p.name
            ),
        });
    }
    let (Some(domain), Some(d)) = (&domain, &named) else { return out };
    if actors.is_empty() {
        return out;
    }
    // a step by an actor calls what it invokes, and what each state an event it sends leads to invokes: the actions
    // with a route or a server function among them are requests the actor sends, which a policy for it lists
    let flow = g.flow();
    let invoked = |state: &str| flow.state(state).and_then(|s| s.invoke()).and_then(|i| i.get_str("action"));
    let mut seen: Vec<(Vec<String>, String)> = Vec::new();
    let mut hold = |out: &mut Vec<ActorProblem>, at: &ByPlace<'_>, actor: &str, how: String, action: &str| {
        if actors.get(actor).is_none() || !is_called_from_outside(domain, action) || allowed(domain, actor, action) {
            return;
        }
        let path = at.path();
        if seen.iter().any(|(p, a)| *p == path && a == action) {
            return;
        }
        seen.push((path.clone(), action.to_string()));
        out.push(ActorProblem {
            rule: ActorRule::ActorNotAllowed,
            element: at.element(),
            path,
            message: format!(
                "{} is by {actor}, and {how} {action}; no policy for {actor} in the domain {d} lists {action} in do (SPEC.md §5, Actors)",
                at.whose()
            ),
        });
    };
    for (state, st) in flow.states() {
        let own = by_of(st.0).map(|name| ByPlace { state, event: None, name });
        if let (Some(at), Some(action)) = (&own, invoked(state)) {
            hold(&mut out, at, at.name, "it calls".into(), action);
        }
        for (event, spec) in st.on() {
            if is_outcome(event) {
                continue;
            }
            let list = spec.is_array();
            for (i, t) in alternatives(spec).iter().enumerate() {
                let given = match t {
                    Transition::Full(v) => by_of(v),
                    Transition::Target(_) => None,
                };
                let at = match given {
                    Some(name) => ByPlace { state, event: Some((event, list.then_some(i))), name },
                    None => match &own {
                        Some(o) => ByPlace { state, event: None, name: o.name },
                        None => continue,
                    },
                };
                let Some(target) = t.target() else { continue };
                if target == state {
                    continue;
                }
                let Some(action) = invoked(target) else { continue };
                let how = if given.is_some() {
                    format!("it leads to {target}, which calls")
                } else {
                    format!("its event {event} leads to {target}, which calls")
                };
                hold(&mut out, &at, at.name, how, action);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::js::{Object, json_parse};

    fn graph(flow: &str) -> Graph {
        Graph {
            dir: "f".into(),
            flow: json_parse(flow).expect("JSON"),
            ui: Value::Object(Object::new()),
            catalog: Value::Object(Object::new()),
            locale: None,
        }
    }

    fn domain() -> Domain {
        let Ok(Value::Object(o)) = json_parse(
            r#"{"id":"bridge","actors":{"merchantBackend":{"kind":"system","title":"the merchant's backend"},"wallet":{"kind":"system","title":"the person's wallet app"},"clerk":{"kind":"human","title":"the shop's clerk"}},
                "policies":[{"actor":"merchantBackend","do":["createRequest"]},{"actor":"wallet","do":["postPresentation"]}],
                "actions":{"createRequest":{"route":"POST /requests"},"postPresentation":{"route":"POST /responses/{id}"},"cancelRequest":{"route":"DELETE /requests/{id}"},"verify":{},"notify":{"serverFn":"POST"}}}"#,
        ) else {
            panic!("JSON")
        };
        Domain(o)
    }

    fn said(found: &[ActorProblem]) -> Vec<(&str, String, &str)> {
        found.iter().map(|p| (p.rule.as_str(), p.path.join("."), p.message.as_str())).collect()
    }

    #[test]
    fn the_four_kinds_need_no_domain() {
        let g = graph(
            r#"{"domain":"gone","initial":"a","states":{"a":{"by":"human","on":{"GO":{"target":"b","by":"ci"}}},"b":{"type":"final"}}}"#,
        );
        assert_eq!(check_actors(&g, || panic!("no by names an actor, so the domain is not looked up")), []);
    }

    #[test]
    fn a_by_that_is_neither_a_kind_nor_an_actor() {
        let g = graph(
            r#"{"domain":"bridge","initial":"a","states":{"a":{"by":"walet","on":{"GO":[{"target":"b","by":"merchantBackend"},{"target":"b","by":"bank"}]},"always":[]},"b":{"type":"final"}}}"#,
        );
        assert_eq!(
            said(&check_actors(&g, || Some(domain()))),
            [
                (
                    "actor-unknown",
                    "states.a.by".to_string(),
                    "state a is by walet, which is neither human, ai, agent nor ci, nor an actor of the domain bridge (SPEC.md §2, §5)"
                ),
                (
                    "actor-unknown",
                    "states.a.on.GO.1.by".to_string(),
                    "GO from a is by bank, which is neither human, ai, agent nor ci, nor an actor of the domain bridge (SPEC.md §2, §5)"
                ),
            ]
        );
        let none = graph(r#"{"initial":"a","states":{"a":{"by":"wallet","on":{"GO":"b"}},"b":{"type":"final"}}}"#);
        assert_eq!(
            said(&check_actors(&none, || panic!("the flow names no domain"))),
            [(
                "actor-unknown",
                "states.a.by".to_string(),
                "state a is by wallet, which is neither human, ai, agent nor ci, and the flow names no domain whose actor it could be (SPEC.md §2, §5)"
            )]
        );
        let lost = graph(
            r#"{"domain":"bridge","initial":"a","states":{"a":{"by":"wallet","on":{"GO":"b"}},"b":{"type":"final"}}}"#,
        );
        assert_eq!(
            said(&check_actors(&lost, || None)),
            [(
                "actor-unknown",
                "states.a.by".to_string(),
                "state a is by wallet, which is neither human, ai, agent nor ci, and the flow names the domain bridge, which no domain beside it is (under the nearest folder called graphs) (SPEC.md §2, §5)"
            )]
        );
    }

    #[test]
    fn a_step_by_an_actor_calls_only_what_a_policy_for_it_lists() {
        // the wallet posts its answer (allowed), and the backend's CANCEL calls cancelRequest, which its policy does not
        // list; the server's own EXPIRED leads to a step inside the service, verify, which nobody outside calls
        let g = graph(
            r#"{"domain":"bridge","initial":"idle","states":{
                "idle":{"by":"merchantBackend","on":{"CREATE":"creating"}},
                "creating":{"invoke":{"action":"createRequest"},"on":{"DONE":"waiting","FAIL":"failed"}},
                "waiting":{"by":"wallet","on":{"POSTED":"posting","CANCEL":{"target":"cancelling","by":"merchantBackend"},"WRONG":"cancelling","EXPIRED":"verifying"}},
                "posting":{"invoke":{"action":"postPresentation"},"on":{"DONE":"verifying","FAIL":"failed"}},
                "cancelling":{"invoke":{"action":"cancelRequest"},"on":{"DONE":"failed","FAIL":"failed"}},
                "verifying":{"invoke":{"action":"verify"},"on":{"DONE":"telling","FAIL":"failed"}},
                "telling":{"by":"clerk","invoke":{"action":"notify"},"on":{"DONE":"done","FAIL":"failed"}},
                "done":{"type":"final"},"failed":{"type":"final"}}}"#,
        );
        assert_eq!(
            said(&check_actors(&g, || Some(domain()))),
            [
                (
                    "actor-not-allowed",
                    "states.waiting.on.CANCEL.by".to_string(),
                    "CANCEL from waiting is by merchantBackend, and it leads to cancelling, which calls cancelRequest; no policy for merchantBackend in the domain bridge lists cancelRequest in do (SPEC.md §5, Actors)"
                ),
                (
                    "actor-not-allowed",
                    "states.waiting.by".to_string(),
                    "state waiting is by wallet, and its event WRONG leads to cancelling, which calls cancelRequest; no policy for wallet in the domain bridge lists cancelRequest in do (SPEC.md §5, Actors)"
                ),
                (
                    "actor-not-allowed",
                    "states.telling.by".to_string(),
                    "state telling is by clerk, and it calls notify; no policy for clerk in the domain bridge lists notify in do (SPEC.md §5, Actors)"
                ),
            ]
        );
    }

    #[test]
    fn the_kind_a_step_is_drawn_in() {
        let d = domain();
        let actors = Actors::of(Some(&d));
        assert_eq!(actors.kind_of("ci"), Some("ci"));
        assert_eq!(actors.kind_of("wallet"), Some("system"));
        assert_eq!(actors.kind_of("clerk"), Some("human"));
        assert_eq!(actors.kind_of("bank"), None);
        assert_eq!(actors.get("wallet").map(|a| a.title.as_str()), Some("the person's wallet app"));
        assert!(Actors::of(None).is_empty());
    }
}
